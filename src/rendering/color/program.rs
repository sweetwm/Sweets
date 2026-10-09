use glam::Mat3;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, Frame, Offscreen, Renderer,
            gles::{
                GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
                UniformValue,
            },
        },
    },
    utils::{Rectangle, Transform},
};

use super::error::{Context, Error};
use crate::color::{Primaries, SDR_WHITE, pq};

#[derive(Clone, Debug)]
pub(super) struct HdrProgram {
    pub(super) shader: GlesTexProgram,
    matrix: Mat3,
}

impl HdrProgram {
    pub(super) fn get(renderer: &mut GlesRenderer) -> Result<Self, Error> {
        if let Some(program) = renderer.egl_context().user_data().get::<Self>() {
            return Ok(program.clone());
        }
        let matrix = Primaries::BT709
            .conversion(Primaries::BT2020)
            .ok_or_else(|| Error::new("output primaries are singular"))?
            .as_mat3();
        let shader = renderer
            .compile_custom_texture_shader(
                include_str!("encode.frag"),
                &[
                    UniformName::new("sdr_white", UniformType::_1f),
                    UniformName::new("to_bt2020", UniformType::Matrix3x3),
                    UniformName::new("pq_m1_m2_c1", UniformType::_3f),
                    UniformName::new("pq_c2_c3", UniformType::_2f),
                ],
            )
            .hdr_context("compiling the PQ encoder")?;
        let program = Self { shader, matrix };
        program.probe(renderer)?;
        renderer
            .egl_context()
            .user_data()
            .insert_if_missing(|| program.clone());
        Ok(program)
    }

    pub(super) fn uniforms(&self, sdr_white: u16) -> Vec<Uniform<'static>> {
        vec![
            Uniform::new("sdr_white", f32::from(sdr_white)),
            Uniform::new(
                "to_bt2020",
                UniformValue::Matrix3x3 {
                    matrices: vec![self.matrix.to_cols_array()],
                    transpose: false,
                },
            ),
            Uniform::new("pq_m1_m2_c1", (pq::M1 as f32, pq::M2 as f32, pq::C1 as f32)),
            Uniform::new("pq_c2_c3", (pq::C2 as f32, pq::C3 as f32)),
        ]
    }

    fn probe(&self, renderer: &mut GlesRenderer) -> Result<(), Error> {
        let mut texture: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr16161616f, (4, 4).into())
            .hdr_context("preflight FP16 allocation")?;
        let full = Rectangle::from_size((4, 4).into());
        {
            let mut target = renderer
                .bind(&mut texture)
                .hdr_context("preflight FP16 binding")?;
            let mut frame = renderer
                .render(&mut target, (4, 4).into(), Transform::Normal)
                .hdr_context("preflight FP16 rendering")?;
            frame
                .clear(Color32F::new(0.4, 0.4, 0.4, 1.0), &[full])
                .hdr_context("preflight FP16 clear")?;
            frame
                .draw_solid(full, &[full], Color32F::new(2.0, -0.5, 0.25, 0.5))
                .hdr_context("preflight FP16 blending")?;
            // these inputs are compositor-owned textures, same-context GL ordering covers the sampling pass
            drop(frame.finish().hdr_context("preflight FP16 finish")?);
        }
        let mut packed: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr2101010, (4, 4).into())
            .hdr_context("preflight 10-bit allocation")?;
        let mut target = renderer
            .bind(&mut packed)
            .hdr_context("preflight 10-bit binding")?;
        let mut frame = renderer
            .render(&mut target, (4, 4).into(), Transform::Normal)
            .hdr_context("preflight 10-bit rendering")?;
        frame.override_default_tex_program(self.shader.clone(), self.uniforms(SDR_WHITE));
        let drawn = frame.render_texture_at(
            &texture,
            (0, 0).into(),
            1,
            1.0,
            Transform::Normal,
            &[full],
            &[full],
            1.0,
        );
        frame.clear_tex_program_override();
        drawn.hdr_context("preflight FP16 sampling and encoding")?;
        drop(frame.finish().hdr_context("preflight encode finish")?);
        Ok(())
    }
}
