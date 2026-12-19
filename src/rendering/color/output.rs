use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ContextId, Offscreen, Renderer,
            damage::OutputDamageTracker,
            element::{
                Kind, RenderElement, RenderElementStates,
                texture::{TextureRenderBuffer, TextureRenderElement},
            },
            gles::{GlesError, GlesRenderer, GlesTexture},
        },
    },
    utils::{Buffer, Physical, Rectangle, Size, Transform},
};

use super::{
    cursor::{HdrCursorElement, HdrCursors},
    element::HdrEncodeElement,
    program::HdrProgram,
};
use crate::rendering::{
    SceneRenderElement,
    animation_snapshot::{SnapshotRenderError, SnapshotResultContext},
};

/// The physical output an HDR composition renders for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HdrOutputSpace {
    pub(crate) mode_size: Size<i32, Physical>,
    pub(crate) scale: f64,
    pub(crate) transform: Transform,
}

impl HdrOutputSpace {
    /// scene is rendered untransformed; the final pass applies the output transform once
    pub(crate) fn scene_size(self) -> Size<i32, Physical> {
        self.transform.invert().transform_size(self.mode_size)
    }
}

/// retained FP16 scene encoded to PQ by one opaque element
///
/// The texture keeps its contents between frames, so it renders at age 1 and
/// keeps one element `Id`; a fresh `Id` would make every frame full damage
pub(crate) struct HdrComposition {
    buffer: TextureRenderBuffer<GlesTexture>,
    damage: OutputDamageTracker,
    space: HdrOutputSpace,
    context: ContextId<GlesTexture>,
    program: HdrProgram,
    initialized: bool,
    sdr_white: Option<u16>,
    cursors: HdrCursors,
}

pub(crate) struct HdrFrame {
    pub(crate) element: HdrEncodeElement,
    /// cursor elements taken out of the scene, drawn above "element"
    pub(crate) cursors: Vec<HdrCursorElement>,
    /// scene element states, which drive presentation and surface feedback
    pub(crate) states: RenderElementStates,
}

impl HdrFrame {
    /// the final pass, front to back, and the scene states that drive feedback
    pub(crate) fn into_scanout(self) -> (Vec<SceneRenderElement>, RenderElementStates) {
        let mut elements: Vec<SceneRenderElement> =
            self.cursors.into_iter().map(Into::into).collect();
        elements.push(self.element.into());
        (elements, self.states)
    }
}

impl HdrComposition {
    pub(crate) fn new(
        renderer: &mut GlesRenderer,
        space: HdrOutputSpace,
    ) -> Result<Self, SnapshotRenderError> {
        let program = HdrProgram::get(renderer)?;
        let size = space.scene_size();
        let texture = renderer
            .create_buffer(Fourcc::Abgr16161616f, (size.w, size.h).into())
            .snapshot_context("allocating the HDR FP16 scene")?;
        Ok(Self {
            buffer: TextureRenderBuffer::from_texture(
                renderer,
                texture,
                1,
                Transform::Normal,
                Some(vec![Rectangle::from_size((size.w, size.h).into())]),
            ),
            damage: OutputDamageTracker::new(size, space.scale, Transform::Normal),
            space,
            context: renderer.context_id(),
            program,
            initialized: false,
            sdr_white: None,
            cursors: HdrCursors::default(),
        })
    }

    /// renders "elements" into the retained scene and returns the element that encodes it,
    /// with the leading cursor elements encoded apart when they can be (D9)
    pub(crate) fn render<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        space: HdrOutputSpace,
        elements: &[E],
        mut clear: [f32; 4],
        sdr_white: u16,
        output: &str,
    ) -> Result<HdrFrame, SnapshotRenderError> {
        if self.context != renderer.context_id() || self.space.scene_size() != space.scene_size() {
            *self = Self::new(renderer, space)?;
        } else if self.space != space {
            self.space = space;
            self.invalidate();
        }
        // the encoder treats the scene as opaque
        clear[3] = 1.0;
        let age = usize::from(self.initialized);
        let reencode = self.sdr_white != Some(sdr_white);
        let size = space.scene_size();
        let cursors = self
            .cursors
            .take(renderer, elements, space.scale, sdr_white, output);
        let Some(elements) = elements.get(cursors.len()..) else {
            unreachable!("cursors are taken from the front of the scene, one per element");
        };
        let mut scene = None;
        let rendered = self.buffer.render().draw(|texture| {
            let mut target = renderer
                .bind(texture)
                .snapshot_context("binding the HDR FP16 scene")?;
            let (states, damage) = crate::rendering::render_with_blur_fallback(
                renderer,
                crate::rendering::BlurPass::Display,
                |renderer, repaint| {
                    let result = self.damage.render_output(
                        renderer,
                        &mut target,
                        if repaint { 0 } else { age },
                        elements,
                        clear,
                    )?;
                    // A new reference white changes every encoded pixel.
                    let damage: Vec<Rectangle<i32, Buffer>> = if reencode {
                        vec![Rectangle::from_size((size.w, size.h).into())]
                    } else {
                        result
                            .damage
                            .into_iter()
                            .flatten()
                            .map(|rect| {
                                Rectangle::new(
                                    (rect.loc.x, rect.loc.y).into(),
                                    (rect.size.w, rect.size.h).into(),
                                )
                            })
                            .collect()
                    };
                    Ok::<_, smithay::backend::renderer::damage::Error<GlesError>>((
                        result.states,
                        damage,
                    ))
                },
            )
            .snapshot_context("rendering the HDR FP16 scene")?;
            // the encode pass runs on the same context, so GL order covers the scene fence
            scene = Some(states);
            Ok(damage)
        });
        if let Err(error) = rendered {
            self.invalidate();
            return Err(error);
        }
        let Some(states) = scene else {
            unreachable!("a successful draw stores the scene result");
        };
        self.initialized = true;
        self.sdr_white = Some(sdr_white);
        Ok(HdrFrame {
            element: HdrEncodeElement {
                inner: TextureRenderElement::from_texture_render_buffer(
                    (0.0, 0.0),
                    &self.buffer,
                    None,
                    None,
                    None,
                    Kind::Unspecified,
                ),
                program: self.program.clone(),
                sdr_white,
            },
            cursors,
            states,
        })
    }

    /// drops the retained contents and damage history so the next render starts at age 0
    fn invalidate(&mut self) {
        self.initialized = false;
        self.damage =
            OutputDamageTracker::new(self.space.scene_size(), self.space.scale, Transform::Normal);
    }
}
