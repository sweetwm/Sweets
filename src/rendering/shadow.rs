//! the drop-shadow render element

use smithay::{
    backend::renderer::{
        element::{
            Element, Id, Kind, RenderElement, UnderlyingStorage,
            memory::MemoryRenderBufferRenderElement,
        },
        gles::{
            GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType,
        },
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Logical, Physical, Rectangle, Scale, Transform, user_data::UserDataMap},
};

use super::{
    geometry::physical_rect_from_precise_rounded_edges,
    gradient::fill_uniforms,
    rounding::{drawn_outside_hole, outside_hole, untouched_hole},
};
use crate::shell::BorderFill;

/// solid shadow paint already behind a partially covered owner pixel
#[derive(Debug)]
pub(super) struct ShadowEdge {
    offset: (f32, f32),
    size: (f32, f32),
    radius: [f32; 4],
    falloff: (f32, f32),
    color: [f32; 4],
}

impl ShadowEdge {
    pub(super) fn uniform_names() -> [UniformName<'static>; 5] {
        [
            UniformName::new("shadow_offset", UniformType::_2f),
            UniformName::new("shadow_size", UniformType::_2f),
            UniformName::new("shadow_radius", UniformType::_4f),
            UniformName::new("shadow_falloff", UniformType::_2f),
            UniformName::new("shadow_color", UniformType::_4f),
        ]
    }

    pub(super) fn uniforms(&self) -> [Uniform<'static>; 5] {
        [
            Uniform::new("shadow_offset", self.offset),
            Uniform::new("shadow_size", self.size),
            Uniform::new("shadow_radius", self.radius),
            Uniform::new("shadow_falloff", self.falloff),
            Uniform::new("shadow_color", self.color),
        ]
    }
}

#[derive(Debug)]
pub(super) struct ShadowRenderElement {
    inner: MemoryRenderBufferRenderElement<GlesRenderer>,
    id: Id,
    commit: CommitCounter,
    fill: BorderFill,
    geometry: Rectangle<i32, Physical>,
    shape: Rectangle<f64, Logical>,
    radius: [f32; 4],
    hole: Rectangle<f64, Logical>,
    hole_radius: [f32; 4],
    reach: f32,
    power: f32,
    scale: f32,
    program: GlesTexProgram,
}

impl ShadowRenderElement {
    fn untouched_hole(&self) -> Rectangle<i32, Physical> {
        untouched_hole(
            self.hole,
            self.hole_radius,
            f64::from(self.scale),
            self.geometry.loc,
        )
    }

    pub(super) fn solid_edge(&self) -> Option<ShadowEdge> {
        if !self.fill.is_solid() {
            return None;
        }
        let shape = physical_rect_from_precise_rounded_edges(self.shape, f64::from(self.scale));
        let hole = physical_rect_from_precise_rounded_edges(self.hole, f64::from(self.scale));
        let offset = hole.loc - shape.loc;
        Some(ShadowEdge {
            offset: (offset.x as f32, offset.y as f32),
            size: (shape.size.w as f32, shape.size.h as f32),
            radius: self.radius.map(|radius| radius * self.scale),
            falloff: (self.reach * self.scale, self.power),
            color: self.fill.solid_color().components(),
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "a shadow is a shape, the hole its owner punches in it and a falloff, beside its buffer and its paint"
    )]
    pub(super) fn new(
        inner: MemoryRenderBufferRenderElement<GlesRenderer>,
        id: Id,
        commit: CommitCounter,
        fill: BorderFill,
        geometry: Rectangle<i32, Physical>,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        hole: Rectangle<f64, Logical>,
        hole_radius: [f32; 4],
        reach: f32,
        power: f32,
        scale: f64,
        program: GlesTexProgram,
    ) -> Self {
        Self {
            inner,
            id,
            commit,
            fill,
            geometry,
            shape,
            radius,
            hole,
            hole_radius,
            reach,
            power,
            scale: scale as f32,
            program,
        }
    }
}

impl Element for ShadowRenderElement {
    fn id(&self) -> &Id {
        &self.id
    }
    fn current_commit(&self) -> CommitCounter {
        self.commit
    }
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        // the backing buffer's physical origin plus logical size would lose the
        // original fractional-scale phase and can move the far edge by a pixel
        self.geometry
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            let full = Rectangle::from_size(self.geometry(scale).size);
            outside_hole(&[full], self.untouched_hole())
                .into_iter()
                .collect()
        }
    }
    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::default()
    }
    fn alpha(&self) -> f32 {
        self.fill.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlesRenderer> for ShadowRenderElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let shape = physical_rect_from_precise_rounded_edges(self.shape, f64::from(self.scale));
        let hole = physical_rect_from_precise_rounded_edges(self.hole, f64::from(self.scale));
        let element = self.geometry;
        let offset = element.loc - shape.loc;
        let hole_offset = hole.loc - shape.loc;
        frame.override_default_tex_program(
            self.program.clone(),
            vec![
                Uniform::new("sweets_scale", 1.0_f32),
                Uniform::new(
                    "element_size",
                    (element.size.w as f32, element.size.h as f32),
                ),
                Uniform::new("shape_offset", (offset.x as f32, offset.y as f32)),
                Uniform::new("shape_size", (shape.size.w as f32, shape.size.h as f32)),
                Uniform::new(
                    "corner_radius",
                    self.radius.map(|radius| radius * self.scale),
                ),
                Uniform::new("hole_offset", (hole_offset.x as f32, hole_offset.y as f32)),
                Uniform::new("hole_size", (hole.size.w as f32, hole.size.h as f32)),
                Uniform::new(
                    "hole_radius",
                    self.hole_radius.map(|radius| radius * self.scale),
                ),
                Uniform::new("reach", self.reach * self.scale),
                Uniform::new("power", self.power),
            ]
            .into_iter()
            .chain(fill_uniforms(self.fill, shape, f64::from(self.scale)))
            .collect(),
        );
        let damage = drawn_outside_hole(damage, self.untouched_hole(), dst, element);
        let result = self
            .inner
            .draw(frame, src, dst, &damage, opaque_regions, cache);
        frame.clear_tex_program_override();
        result
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}
