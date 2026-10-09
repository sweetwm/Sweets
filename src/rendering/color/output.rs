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
            gles::{GlesRenderer, GlesTexture},
            sync::SyncPoint,
        },
    },
    utils::{Buffer, Physical, Rectangle, Size, Transform},
};

use super::{
    element::HdrEncodeElement,
    error::{Context, Error},
    program::HdrProgram,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HdrOutputSpace {
    pub(crate) mode_size: Size<i32, Physical>,
    pub(crate) scale: f64,
    pub(crate) transform: Transform,
}

impl HdrOutputSpace {
    pub(super) fn scene_size(self) -> Size<i32, Physical> {
        self.transform.invert().transform_size(self.mode_size)
    }

    fn validate(self) -> Result<(), Error> {
        if self.mode_size.w <= 0
            || self.mode_size.h <= 0
            || !self.scale.is_finite()
            || self.scale <= 0.0
        {
            return Err(Error::new("output geometry is invalid"));
        }
        Ok(())
    }
}

pub(crate) struct HdrComposition {
    buffer: TextureRenderBuffer<GlesTexture>,
    damage: OutputDamageTracker,
    space: HdrOutputSpace,
    context: ContextId<GlesTexture>,
    program: HdrProgram,
    initialized: bool,
    sdr_white: Option<u16>,
    reads: Vec<super::read::SceneRead>,
}

pub(crate) struct HdrFrame {
    pub(crate) element: HdrEncodeElement,
    pub(crate) states: RenderElementStates,
    pub(crate) sync: SyncPoint,
}

impl HdrComposition {
    pub(crate) fn new(renderer: &mut GlesRenderer, space: HdrOutputSpace) -> Result<Self, Error> {
        space.validate()?;
        let program = HdrProgram::get(renderer)?;
        let size = space.scene_size();
        let texture = renderer
            .create_buffer(Fourcc::Abgr16161616f, (size.w, size.h).into())
            .hdr_context("allocating the FP16 intermediate")?;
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
            reads: Vec::new(),
        })
    }

    /// renders a retained scene and returns its feedback states beside a PQ element
    pub(crate) fn render<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        space: HdrOutputSpace,
        elements: &[E],
        mut clear: [f32; 4],
        sdr_white: u16,
    ) -> Result<HdrFrame, Error> {
        space.validate()?;
        if !(50..=1000).contains(&sdr_white) {
            return Err(Error::new(
                "SDR reference white must be between 50 and 1000 cd/m²",
            ));
        }
        if self.context != renderer.context_id() || self.space.scene_size() != space.scene_size() {
            *self = Self::new(renderer, space)?;
        } else if self.space != space {
            self.space = space;
            self.invalidate();
        }
        clear[3] = 1.0;
        let age = usize::from(self.initialized);
        let mut frame = None;
        let full_damage = self.sdr_white != Some(sdr_white);
        let rendered = self.buffer.render().draw(|texture| {
            let mut target = renderer
                .bind(texture)
                .hdr_context("binding the FP16 intermediate")?;
            let result = self
                .damage
                .render_output(renderer, &mut target, age, elements, clear)
                .hdr_context("rendering the FP16 scene")?;
            if age == 0 && result.damage.is_none() {
                return Err(Error::new("initial scene render skipped its clear"));
            }
            let size = space.scene_size();
            let damage: Vec<Rectangle<i32, Buffer>> = if full_damage {
                vec![Rectangle::from_size((size.w, size.h).into())]
            } else {
                result
                    .damage
                    .into_iter()
                    .flatten()
                    .map(|r| Rectangle::new((r.loc.x, r.loc.y).into(), (r.size.w, r.size.h).into()))
                    .collect()
            };
            frame = Some((result.states, result.sync));
            Ok(damage)
        });
        if let Err(error) = rendered {
            self.invalidate();
            return Err(error);
        }
        let (states, sync) = frame.ok_or_else(|| Error::new("scene render returned no state"))?;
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
            states,
            sync,
        })
    }

    pub(crate) fn render_scene(
        &mut self,
        renderer: &mut GlesRenderer,
        space: HdrOutputSpace,
        elements: Vec<crate::rendering::SceneRenderElement>,
        clear: [f32; 4],
        sdr_white: u16,
    ) -> Result<HdrFrame, Error> {
        self.release_scene_reads();
        let frame = self.render(renderer, space, &elements, clear, sdr_white)?;
        self.reads
            .push(super::read::SceneRead::new(frame.sync.clone(), elements));
        self.release_scene_reads();
        Ok(frame)
    }

    pub(crate) fn release_scene_reads(&mut self) {
        self.reads.retain(|read| !read.is_ready());
    }

    fn invalidate(&mut self) {
        self.initialized = false;
        self.damage =
            OutputDamageTracker::new(self.space.scene_size(), self.space.scale, Transform::Normal);
    }
}
