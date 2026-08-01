use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesFrame, GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{
        Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap,
    },
};

use smithay::backend::renderer::element::{
    surface::WaylandSurfaceRenderElement, utils::RescaleRenderElement,
};

#[derive(Debug)]
pub(super) struct ScaledXwaylandCursor {
    element: RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    program: Option<GlesTexProgram>,
}

impl ScaledXwaylandCursor {
    pub(super) fn new(
        element: WaylandSurfaceRenderElement<GlesRenderer>,
        origin: Point<i32, Physical>,
        scale: f64,
        program: Option<GlesTexProgram>,
    ) -> Self {
        Self {
            element: RescaleRenderElement::from_element(element, origin, scale),
            program,
        }
    }
}

impl Element for ScaledXwaylandCursor {
    fn id(&self) -> &Id {
        self.element.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.element.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.element.src()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.element.geometry(scale)
    }

    fn transform(&self) -> Transform {
        self.element.transform()
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.element.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.element.opaque_regions(scale)
    }

    fn alpha(&self) -> f32 {
        self.element.alpha()
    }

    fn kind(&self) -> Kind {
        self.element.kind()
    }
}

impl RenderElement<GlesRenderer> for ScaledXwaylandCursor {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), smithay::backend::renderer::gles::GlesError> {
        if let Some(program) = self.program.as_ref() {
            frame.override_default_tex_program(
                program.clone(),
                vec![Uniform::new(
                    "cursor_texture_size",
                    (src.size.w as f32, src.size.h as f32),
                )],
            );
        }
        let draw = self
            .element
            .draw(frame, src, dst, damage, opaque_regions, cache);
        if self.program.is_some() {
            frame.clear_tex_program_override();
        }
        draw
    }

    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        // Smithay copies a cursor to KMS only when source and destination are already 1:1.
        // Preserve that fast path; a real fractional upscale remains composited here.
        self.element.underlying_storage(renderer)
    }
}

struct CursorScaleShader(Option<GlesTexProgram>);

pub(super) fn scale_shader(renderer: &mut GlesRenderer) -> Option<GlesTexProgram> {
    if let Some(shader) = renderer
        .egl_context()
        .user_data()
        .get::<CursorScaleShader>()
    {
        return shader.0.clone();
    }
    let program = renderer
        .compile_custom_texture_shader(
            include_str!("cursor_scale.frag"),
            &[UniformName::new("cursor_texture_size", UniformType::_2f)],
        )
        .map_err(|error| {
            tracing::warn!(%error, "failed to compile the XWayland cursor scaling shader");
        })
        .ok();
    let data = renderer.egl_context().user_data();
    data.insert_if_missing(|| CursorScaleShader(program));
    data.get::<CursorScaleShader>()
        .and_then(|shader| shader.0.clone())
}

pub(super) fn scale_for_buffer(
    client_scale: f64,
    buffer_size: Size<i32, Logical>,
    native_size: Option<(u16, u16)>,
) -> f64 {
    if !client_scale.is_finite() || client_scale <= 1.0 {
        return 1.0;
    }
    let Some((native_width, native_height)) = native_size else {
        return client_scale;
    };
    let buffer_extent = buffer_size.w.max(buffer_size.h).max(0) as u32;
    let native_extent = u32::from(native_width.max(native_height));
    if buffer_extent >= native_extent {
        1.0
    } else {
        client_scale
    }
}

#[cfg(test)]
mod tests {
    use smithay::utils::Size;

    use super::scale_for_buffer;

    #[test]
    fn only_undersized_xwayland_cursor_buffers_are_counter_scaled() {
        assert_eq!(
            scale_for_buffer(1.5, Size::from((32, 32)), Some((36, 36))),
            1.5
        );
        assert_eq!(
            scale_for_buffer(1.5, Size::from((48, 48)), Some((36, 36))),
            1.0
        );
        assert_eq!(
            scale_for_buffer(1.5, Size::from((64, 32)), Some((36, 36))),
            1.0
        );
        assert_eq!(
            scale_for_buffer(1.0, Size::from((32, 32)), Some((36, 36))),
            1.0
        );
    }
}
