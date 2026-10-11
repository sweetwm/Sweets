use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, Frame, Offscreen, Renderer,
            gles::{
                GlesFrame, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName,
                UniformType, UniformValue,
            },
        },
    },
    utils::{Rectangle, Transform},
};

use super::super::animation_snapshot::{SnapshotRenderError, SnapshotResultContext};
use crate::color::Primaries;

/// PQ encoder, compiled and proven once per renderer context
#[derive(Clone, Debug)]
pub(super) struct HdrProgram {
    shader: GlesTexProgram,
    to_bt2020: [f32; 9],
}

impl HdrProgram {
    pub(super) fn get(renderer: &mut GlesRenderer) -> Result<Self, SnapshotRenderError> {
        if let Some(program) = renderer.egl_context().user_data().get::<Self>() {
            return Ok(program.clone());
        }
        let Some(to_bt2020) = Primaries::BT709.conversion(Primaries::BT2020) else {
            unreachable!("the BT.709 and BT.2020 constants are valid primaries");
        };
        let shader = renderer
            .compile_custom_texture_shader(
                include_str!("encode.frag"),
                &[
                    UniformName::new("sdr_white", UniformType::_1f),
                    UniformName::new("to_bt2020", UniformType::Matrix3x3),
                ],
            )
            .snapshot_context("compiling the HDR encoder")?;
        let program = Self {
            shader,
            to_bt2020: to_bt2020.as_mat3().to_cols_array(),
        };
        program.preflight(renderer)?;
        renderer
            .egl_context()
            .user_data()
            .insert_if_missing(|| program.clone());
        Ok(program)
    }

    /// wraps "draw" with the encoder, a GL program keeps old uniform values, so every draw sets all of them
    pub(super) fn draw<T>(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        sdr_white: u16,
        draw: impl FnOnce(&mut GlesFrame<'_, '_>) -> T,
    ) -> T {
        frame.override_default_tex_program(
            self.shader.clone(),
            vec![
                Uniform::new("sdr_white", f32::from(sdr_white)),
                Uniform::new(
                    "to_bt2020",
                    UniformValue::Matrix3x3 {
                        matrices: vec![self.to_bt2020],
                        transpose: false,
                    },
                ),
            ],
        );
        let result = draw(frame);
        frame.clear_tex_program_override();
        result
    }

    /// blends signed and above-white values into FP16, then samples them into
    /// a 10-bit target; nothing waits on the GPU
    fn preflight(&self, renderer: &mut GlesRenderer) -> Result<(), SnapshotRenderError> {
        let full = Rectangle::from_size((4, 4).into());
        let size = (4, 4);
        let mut scene: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr16161616f, size.into())
            .snapshot_context("allocating the HDR preflight FP16 buffer")?;
        {
            let mut target = renderer
                .bind(&mut scene)
                .snapshot_context("binding the HDR preflight FP16 buffer")?;
            let mut frame = renderer
                .render(&mut target, size.into(), Transform::Normal)
                .snapshot_context("rendering the HDR preflight FP16 buffer")?;
            frame
                .clear(Color32F::new(0.4, 0.4, 0.4, 1.0), &[full])
                .snapshot_context("clearing the HDR preflight FP16 buffer")?;
            frame
                .draw_solid(full, &[full], Color32F::new(2.0, -0.5, 0.25, 0.5))
                .snapshot_context("blending into the HDR preflight FP16 buffer")?;
            // same-context GL ordering covers the sampling pass, so no fence wait
            drop(
                frame
                    .finish()
                    .snapshot_context("finishing the HDR preflight FP16 buffer")?,
            );
        }
        let mut packed: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr2101010, size.into())
            .snapshot_context("allocating the HDR preflight 10-bit buffer")?;
        let mut target = renderer
            .bind(&mut packed)
            .snapshot_context("binding the HDR preflight 10-bit buffer")?;
        let mut frame = renderer
            .render(&mut target, size.into(), Transform::Normal)
            .snapshot_context("rendering the HDR preflight 10-bit buffer")?;
        self.draw(
            &mut frame,
            sweets_config::SdrBrightness::default().nits(),
            |frame| {
                frame.render_texture_at(
                    &scene,
                    (0, 0).into(),
                    1,
                    1.0,
                    Transform::Normal,
                    &[full],
                    &[full],
                    1.0,
                )
            },
        )
        .snapshot_context("encoding the HDR preflight FP16 buffer")?;
        drop(
            frame
                .finish()
                .snapshot_context("finishing the HDR preflight 10-bit buffer")?,
        );
        Ok(())
    }
}
