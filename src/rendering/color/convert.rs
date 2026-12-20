//! surfaces with an image description, converted to the scene's encoding while drawn

use smithay::{
    backend::renderer::{
        Color32F, Frame,
        element::{
            Element, Id, Kind, RenderElement, UnderlyingStorage,
            surface::{WaylandSurfaceRenderElement, WaylandSurfaceTexture},
        },
        gles::{
            GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType,
            UniformValue,
        },
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Transform, user_data::UserDataMap},
};

use crate::color::description::{ColorTarget, Conversion};

/// the plain and rounded conversion programs of one renderer context
#[derive(Clone, Debug)]
pub(crate) struct ConvertPrograms {
    pub(crate) plain: GlesTexProgram,
    pub(crate) rounded: GlesTexProgram,
}

/// a failed compile is cached too, so it is not retried every frame
#[derive(Debug)]
struct CachedPrograms(Option<ConvertPrograms>);

fn uniform_names() -> [UniformName<'static>; 6] {
    [
        UniformName::new("color_tf", UniformType::_1f),
        UniformName::new("color_power", UniformType::_1f),
        UniformName::new("color_scale", UniformType::_1f),
        UniformName::new("color_max", UniformType::_1f),
        UniformName::new("color_matrix", UniformType::Matrix3x3),
        UniformName::new("color_sdr", UniformType::_1f),
    ]
}

/// the full set: a GL program keeps the previous draw's values otherwise
pub(crate) fn uniforms(conversion: &Conversion) -> [Uniform<'static>; 6] {
    [
        Uniform::new("color_tf", conversion.tf),
        Uniform::new("color_power", conversion.power),
        Uniform::new("color_scale", conversion.scale),
        Uniform::new("color_max", conversion.max),
        Uniform::new(
            "color_matrix",
            UniformValue::Matrix3x3 {
                matrices: vec![conversion.matrix],
                transpose: false,
            },
        ),
        Uniform::new("color_sdr", if conversion.sdr { 1.0_f32 } else { 0.0 }),
    ]
}

impl ConvertPrograms {
    /// `None` when compiling failed; converted surfaces then draw unconverted
    pub(crate) fn get(renderer: &mut GlesRenderer) -> Option<Self> {
        if let Some(cached) = renderer.egl_context().user_data().get::<CachedPrograms>() {
            return cached.0.clone();
        }
        let plain = renderer.compile_custom_texture_shader(
            concat!(
                include_str!("convert_surface.frag"),
                include_str!("convert.frag")
            ),
            &uniform_names(),
        );
        let rounded_source = concat!(
            include_str!("../rounded_surface.frag"),
            include_str!("../rounding_alpha.frag"),
            include_str!("../shadow_distance.frag"),
            include_str!("convert.frag")
        )
        .replace("//_DEFINES_", "//_DEFINES_\n#define SWEETS_COLOR_CONVERT");
        let rounded = renderer.compile_custom_texture_shader(
            &rounded_source,
            &super::super::rounding::surface_uniform_names()
                .chain(uniform_names())
                .collect::<Vec<_>>(),
        );
        let programs = match (plain, rounded) {
            (Ok(plain), Ok(rounded)) => Some(Self { plain, rounded }),
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(%error, "failed to compile the colour conversion shader; described surfaces draw unconverted");
                None
            }
        };
        renderer
            .egl_context()
            .user_data()
            .insert_if_missing(|| CachedPrograms(programs.clone()));
        programs
    }
}

/// which description and target a converted element draws with; it rides
/// in the commit, so a change damages the whole surface while the element
/// keeps the surface's own `Id`, which frame callbacks and feedback look up
pub(crate) fn conversion_tag(record: u64, target: ColorTarget) -> u64 {
    let brightness = match target {
        ColorTarget::Sdr => 0,
        ColorTarget::Hdr { sdr_brightness } => u64::from(sdr_brightness) & 0x7ff,
    };
    // never 0, which is the unconverted surface
    ((record & 0xf_ffff) << 11 | brightness) + 1
}

const TAG_SHIFT: u32 = 32;
const COMMIT_MASK: usize = 0xffff_ffff;

fn commit_value(commit: CommitCounter) -> usize {
    commit.distance(Some(CommitCounter::from(0))).unwrap_or(0)
}

#[derive(Debug)]
struct Converted {
    tag: u64,
    draw: ConvertedDraw,
}

#[derive(Debug)]
enum ConvertedDraw {
    Texture {
        conversion: Conversion,
        /// `None` once a rounded program took the conversion over
        program: Option<GlesTexProgram>,
    },
    Solid(Color32F),
}

/// an element that preserves its surface identity through colour conversion
#[derive(Debug)]
pub(crate) struct ConvertedElement<E> {
    inner: E,
    converted: Option<Converted>,
}

/// a client surface, converted when it carries a non-sRGB description
pub(crate) type ColorSurfaceElement = ConvertedElement<WaylandSurfaceRenderElement<GlesRenderer>>;

impl ColorSurfaceElement {
    pub(crate) fn described(
        renderer: &mut GlesRenderer,
        inner: WaylandSurfaceRenderElement<GlesRenderer>,
        tag: u64,
        conversion: Conversion,
    ) -> Self {
        if let WaylandSurfaceTexture::SolidColor(color) = inner.texture() {
            let color = conversion.convert_rgba(color.components()).into();
            return Self {
                inner,
                converted: Some(Converted {
                    tag,
                    draw: ConvertedDraw::Solid(color),
                }),
            };
        }
        Self::converted(
            inner,
            tag,
            conversion,
            ConvertPrograms::get(renderer).map(|programs| programs.plain),
        )
    }
}

impl<E> ConvertedElement<E> {
    pub(crate) fn plain(inner: E) -> Self {
        Self {
            inner,
            converted: None,
        }
    }

    pub(crate) fn converted(
        inner: E,
        tag: u64,
        conversion: Conversion,
        program: Option<GlesTexProgram>,
    ) -> Self {
        Self {
            inner,
            converted: Some(Converted {
                tag,
                draw: ConvertedDraw::Texture {
                    conversion,
                    program,
                },
            }),
        }
    }

    pub(crate) fn inner(&self) -> &E {
        &self.inner
    }

    pub(crate) fn is_converted(&self) -> bool {
        self.converted.is_some()
    }

    pub(crate) fn has_texture_conversion(&self) -> bool {
        self.converted
            .as_ref()
            .is_some_and(|converted| matches!(converted.draw, ConvertedDraw::Texture { .. }))
    }

    pub(crate) fn converted_solid_color(&self) -> Option<Color32F> {
        match self.converted.as_ref()?.draw {
            ConvertedDraw::Solid(color) => Some(color),
            ConvertedDraw::Texture { .. } => None,
        }
    }

    /// hands the conversion to a program that converts in its own pass
    pub(crate) fn take_conversion(&mut self) -> Option<Conversion> {
        let ConvertedDraw::Texture {
            conversion,
            program,
        } = &mut self.converted.as_mut()?.draw
        else {
            return None;
        };
        *program = None;
        Some(*conversion)
    }
}

impl<E: Element> Element for ConvertedElement<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        let tag = self.converted.as_ref().map_or(0, |converted| converted.tag) as usize;
        CommitCounter::from(
            (commit_value(self.inner.current_commit()) & COMMIT_MASK) | tag << TAG_SHIFT,
        )
    }
    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }
    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        let Some(commit) = commit else {
            return self.inner.damage_since(scale, None);
        };
        let value = commit_value(commit);
        let tag = self.converted.as_ref().map_or(0, |converted| converted.tag) as usize;
        if value >> TAG_SHIFT != tag {
            return DamageSet::from_slice(&[Rectangle::from_size(self.geometry(scale).size)]);
        }
        self.inner
            .damage_since(scale, Some(CommitCounter::from(value & COMMIT_MASK)))
    }
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.inner.opaque_regions(scale)
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for ConvertedElement<E> {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let (program, conversion) = match self.converted.as_ref().map(|converted| &converted.draw) {
            Some(ConvertedDraw::Solid(color)) => {
                return Frame::draw_solid(frame, dst, damage, *color * self.inner.alpha());
            }
            Some(ConvertedDraw::Texture {
                conversion,
                program: Some(program),
            }) => (program, conversion),
            _ => {
                return RenderElement::<GlesRenderer>::draw(
                    &self.inner,
                    frame,
                    src,
                    dst,
                    damage,
                    opaque,
                    cache,
                );
            }
        };
        frame.override_default_tex_program(program.clone(), uniforms(conversion).to_vec());
        let result = RenderElement::<GlesRenderer>::draw(
            &self.inner,
            frame,
            src,
            dst,
            damage,
            opaque,
            cache,
        );
        frame.clear_tex_program_override();
        result
    }

    /// converted pixels never go to a plane as they are
    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        if self.converted.is_some() {
            return None;
        }
        self.inner.underlying_storage(renderer)
    }
}
