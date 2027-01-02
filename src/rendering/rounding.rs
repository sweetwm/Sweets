use glam::{Mat3, Vec2};
use smithay::{
    backend::renderer::{
        Texture, buffer_y_inverted,
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{
            GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType,
            UniformValue,
        },
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{
        Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap,
    },
};

use smithay::backend::renderer::element::{
    memory::MemoryRenderBufferRenderElement,
    surface::{WaylandSurfaceRenderElement, WaylandSurfaceTexture},
    texture::TextureRenderElement,
};

use crate::shell::BorderFill;

use super::{
    geometry::physical_rect_from_precise_rounded_edges,
    gradient::{fill_uniform_names, fill_uniforms},
    shadow::ShadowEdge,
};

/// texture-to-window mapping retained by the close-snapshot cache.
#[derive(Clone, Copy, Debug)]
pub(super) struct TextureRoundingMapping {
    source_uv: Rectangle<f64, Buffer>,
    transform: Transform,
    y_inverted: bool,
}

#[derive(Debug)]
pub(super) struct RoundedRenderElement<E> {
    inner: E,
    program: GlesTexProgram,
    /// a described surface converts inside the rounded program
    conversion: Option<crate::color::description::Conversion>,
    shape: Rectangle<f64, Logical>,
    radius: [f32; 4],
    scale: f64,
    input_to_shape: Mat3,
    foreground_border_alpha: f32,
    shadow_edge: Option<ShadowEdge>,
}

pub(super) type RoundedSurfaceRenderElement =
    RoundedRenderElement<super::color::ColorSurfaceElement>;
pub(super) type RoundedTextureRenderElement =
    RoundedRenderElement<TextureRenderElement<smithay::backend::renderer::gles::GlesTexture>>;

#[derive(Debug)]
pub(super) struct RoundedColorRenderElement {
    inner: MemoryRenderBufferRenderElement<GlesRenderer>,
    id: Id,
    commit: CommitCounter,
    fill: BorderFill,
    geometry: Rectangle<i32, Physical>,
    shape: Rectangle<f64, Logical>,
    radius: [f32; 4],
    scale: f64,
    program: GlesTexProgram,
    behind_opaque_border: bool,
}

#[derive(Debug)]
pub(super) struct RoundedBorderRenderElement {
    inner: MemoryRenderBufferRenderElement<GlesRenderer>,
    id: Id,
    commit: CommitCounter,
    fill: BorderFill,
    geometry: Rectangle<i32, Physical>,
    outer_shape: Rectangle<f64, Logical>,
    inner_shape: Rectangle<f64, Logical>,
    outer_radius: [f32; 4],
    inner_radius: [f32; 4],
    scale: f64,
    program: GlesTexProgram,
}

#[derive(Clone, Debug)]
pub(super) struct ExtraDamage {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
}

#[derive(Clone)]
struct RoundingShaders {
    surface: Option<GlesTexProgram>,
    color: Option<GlesTexProgram>,
    border: Option<GlesTexProgram>,
    shadow: Option<GlesTexProgram>,
}

impl TextureRoundingMapping {
    pub(super) fn full(y_inverted: bool) -> Self {
        Self {
            source_uv: Rectangle::from_size((1.0, 1.0).into()),
            transform: Transform::Normal,
            y_inverted,
        }
    }

    pub(super) fn from_surface(element: &WaylandSurfaceRenderElement<GlesRenderer>) -> Self {
        let y_inverted = buffer_y_inverted(element.buffer()).unwrap_or(false);
        let WaylandSurfaceTexture::Texture(texture) = element.texture() else {
            return Self::full(y_inverted);
        };
        let size = texture.size().to_f64();
        Self {
            source_uv: element.src().downscale((size.w, size.h)),
            transform: element.transform(),
            y_inverted,
        }
    }
}

impl RoundedSurfaceRenderElement {
    pub(super) fn with_shadow_edge(mut self, shadow_edge: Option<ShadowEdge>) -> Self {
        self.shadow_edge = shadow_edge;
        self
    }

    /// "converted" is the conversion variant of "program", used when the surface has a description
    pub(super) fn from_surface(
        mut inner: super::color::ColorSurfaceElement,
        scale: f64,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        program: GlesTexProgram,
        converted: Option<GlesTexProgram>,
    ) -> Self {
        let mapping = TextureRoundingMapping::from_surface(inner.inner());
        let conversion = converted.as_ref().and_then(|_| inner.take_conversion());
        let program = match (conversion, converted) {
            (Some(_), Some(converted)) => converted,
            _ => program,
        };
        let mut element = Self::new(inner, scale, shape, radius, mapping, program);
        element.conversion = conversion;
        element
    }
}

impl RoundedTextureRenderElement {
    pub(super) fn from_snapshot(
        inner: TextureRenderElement<smithay::backend::renderer::gles::GlesTexture>,
        scale: f64,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        mapping: TextureRoundingMapping,
        program: GlesTexProgram,
    ) -> Self {
        Self::new(inner, scale, shape, radius, mapping, program)
    }

    pub(super) fn pair_with_border(
        &mut self,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        alpha: f32,
    ) -> bool {
        if self.shape != shape || self.radius != radius {
            return false;
        }
        self.foreground_border_alpha = alpha;
        true
    }
}

impl<E: Element> RoundedRenderElement<E> {
    fn new(
        inner: E,
        scale: f64,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        mapping: TextureRoundingMapping,
        program: GlesTexProgram,
    ) -> Self {
        let input_to_shape = input_to_shape(&inner, scale, shape, mapping);
        Self {
            inner,
            program,
            conversion: None,
            shape,
            radius,
            scale,
            input_to_shape,
            foreground_border_alpha: 0.0,
            shadow_edge: None,
        }
    }

    pub(super) fn behind_opaque_border(mut self, enabled: bool) -> Self {
        self.foreground_border_alpha = f32::from(u8::from(enabled));
        self
    }
}

impl RoundedColorRenderElement {
    #[expect(
        clippy::too_many_arguments,
        reason = "a rounded fill needs its buffer, its identity, its paint and its shape"
    )]
    pub(super) fn new(
        inner: MemoryRenderBufferRenderElement<GlesRenderer>,
        id: Id,
        commit: CommitCounter,
        fill: BorderFill,
        geometry: Rectangle<i32, Physical>,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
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
            scale,
            program,
            behind_opaque_border: false,
        }
    }

    pub(super) fn behind_opaque_border(mut self, enabled: bool) -> Self {
        self.behind_opaque_border = enabled;
        self
    }
}

impl RoundedBorderRenderElement {
    #[expect(
        clippy::too_many_arguments,
        reason = "a border ring is two rectangles and two radii beside its buffer and its paint"
    )]
    pub(super) fn new(
        inner: MemoryRenderBufferRenderElement<GlesRenderer>,
        id: Id,
        commit: CommitCounter,
        fill: BorderFill,
        geometry: Rectangle<i32, Physical>,
        outer_shape: Rectangle<f64, Logical>,
        inner_shape: Rectangle<f64, Logical>,
        outer_radius: [f32; 4],
        inner_radius: [f32; 4],
        scale: f64,
        program: GlesTexProgram,
    ) -> Self {
        Self {
            inner,
            id,
            commit,
            fill,
            geometry,
            outer_shape,
            inner_shape,
            outer_radius,
            inner_radius,
            scale,
            program,
        }
    }

    fn hole(&self) -> Rectangle<i32, Physical> {
        untouched_hole(
            self.inner_shape,
            self.inner_radius,
            self.scale,
            self.geometry.loc,
        )
    }
}

impl<E: Element> Element for RoundedRenderElement<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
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
        let mut shape = physical_rect_from_precise_rounded_edges(self.shape, scale);
        shape.loc -= self.geometry(scale).loc;
        self.inner
            .damage_since(scale, commit)
            .into_iter()
            .filter_map(|rect| rect.intersection(shape))
            .collect()
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let element_location = self.geometry(scale).loc;
        let mut shape = physical_rect_from_precise_rounded_edges(self.shape, scale);
        shape.loc -= element_location;
        let regions = self
            .inner
            .opaque_regions(scale)
            .into_iter()
            .filter_map(|rect| rect.intersection(shape));
        let corners = rounded_corner_bounds(self.shape, self.radius)
            .into_iter()
            .map(|rect| {
                let mut rect = rect.to_physical_precise_up(scale);
                rect.loc -= element_location;
                rect
            });
        OpaqueRegions::from_slice(&Rectangle::subtract_rects_many(regions, corners))
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<E> RenderElement<GlesRenderer> for RoundedRenderElement<E>
where
    E: RenderElement<GlesRenderer>,
{
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let (scale, size, radius) =
            if self.foreground_border_alpha > 0.0 || self.shadow_edge.is_some() {
                let physical = physical_rect_from_precise_rounded_edges(self.shape, self.scale);
                (
                    1.0,
                    (physical.size.w as f32, physical.size.h as f32),
                    self.radius.map(|radius| radius * self.scale as f32),
                )
            } else {
                (
                    self.scale as f32,
                    (self.shape.size.w as f32, self.shape.size.h as f32),
                    self.radius,
                )
            };
        let mut uniforms = vec![
            Uniform::new("sweets_scale", scale),
            Uniform::new("foreground_border_alpha", self.foreground_border_alpha),
            Uniform::new("shape_size", size),
            Uniform::new("corner_radius", radius),
            matrix_uniform("input_to_shape", self.input_to_shape),
        ];
        if let Some(edge) = &self.shadow_edge {
            uniforms.extend(edge.uniforms());
        } else {
            uniforms.push(Uniform::new("shadow_color", [0.0_f32; 4]));
        }
        if let Some(conversion) = &self.conversion {
            uniforms.extend(super::color::conversion_uniforms(conversion));
        }
        frame.override_default_tex_program(self.program.clone(), uniforms);
        let result = self
            .inner
            .draw(frame, src, dst, damage, opaque_regions, cache);
        frame.clear_tex_program_override();
        result
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

impl Element for RoundedColorRenderElement {
    fn id(&self) -> &Id {
        &self.id
    }
    fn current_commit(&self) -> CommitCounter {
        self.commit
    }
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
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
            DamageSet::from_slice(&[Rectangle::from_size(self.geometry(scale).size)])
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

impl Element for RoundedBorderRenderElement {
    fn id(&self) -> &Id {
        &self.id
    }
    fn current_commit(&self) -> CommitCounter {
        self.commit
    }
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        // the backing buffer's physical origin plus logical size would lose the
        // original fractional-scale phase and can move the far edge by a pixel.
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
            outside_hole(&[full], self.hole()).into_iter().collect()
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

impl RenderElement<GlesRenderer> for RoundedColorRenderElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let shape = physical_rect_from_precise_rounded_edges(self.shape, self.scale);
        let element = self.geometry(self.scale.into());
        let offset = element.loc - shape.loc;
        frame.override_default_tex_program(
            self.program.clone(),
            vec![
                Uniform::new("sweets_scale", 1.0_f32),
                Uniform::new(
                    "behind_opaque_border",
                    f32::from(u8::from(self.behind_opaque_border)),
                ),
                Uniform::new(
                    "element_size",
                    (element.size.w as f32, element.size.h as f32),
                ),
                Uniform::new("shape_offset", (offset.x as f32, offset.y as f32)),
                Uniform::new("shape_size", (shape.size.w as f32, shape.size.h as f32)),
                Uniform::new(
                    "corner_radius",
                    self.radius.map(|radius| radius * self.scale as f32),
                ),
            ]
            .into_iter()
            .chain(fill_uniforms(self.fill, shape, self.scale))
            .collect(),
        );
        let result = self
            .inner
            .draw(frame, src, dst, damage, opaque_regions, cache);
        frame.clear_tex_program_override();
        result
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

impl RenderElement<GlesRenderer> for RoundedBorderRenderElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let outer = physical_rect_from_precise_rounded_edges(self.outer_shape, self.scale);
        let inner = physical_rect_from_precise_rounded_edges(self.inner_shape, self.scale);
        let element = self.geometry;
        let offset = element.loc - outer.loc;
        let inner_offset = inner.loc - outer.loc;
        frame.override_default_tex_program(
            self.program.clone(),
            vec![
                Uniform::new("sweets_scale", 1.0_f32),
                Uniform::new(
                    "element_size",
                    (element.size.w as f32, element.size.h as f32),
                ),
                Uniform::new("shape_offset", (offset.x as f32, offset.y as f32)),
                Uniform::new("shape_size", (outer.size.w as f32, outer.size.h as f32)),
                Uniform::new(
                    "inner_shape_offset",
                    (inner_offset.x as f32, inner_offset.y as f32),
                ),
                Uniform::new(
                    "inner_shape_size",
                    (inner.size.w as f32, inner.size.h as f32),
                ),
                Uniform::new(
                    "outer_radius",
                    self.outer_radius.map(|radius| radius * self.scale as f32),
                ),
                Uniform::new(
                    "inner_radius",
                    self.inner_radius.map(|radius| radius * self.scale as f32),
                ),
            ]
            .into_iter()
            .chain(fill_uniforms(self.fill, outer, self.scale))
            .collect(),
        );
        let damage = drawn_outside_hole(damage, self.hole(), dst, element);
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

impl ExtraDamage {
    pub(super) fn new(id: Id, commit: CommitCounter, geometry: Rectangle<i32, Physical>) -> Self {
        Self {
            id,
            commit,
            geometry,
        }
    }
}

impl Element for ExtraDamage {
    fn id(&self) -> &Id {
        &self.id
    }
    fn current_commit(&self) -> CommitCounter {
        self.commit
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((1.0, 1.0).into())
    }
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }
}

impl RenderElement<GlesRenderer> for ExtraDamage {
    fn draw(
        &self,
        _frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        Ok(())
    }
}

/// the rounded surface program's own uniforms
pub(super) fn surface_uniform_names() -> impl Iterator<Item = UniformName<'static>> {
    [
        UniformName::new("sweets_scale", UniformType::_1f),
        UniformName::new("foreground_border_alpha", UniformType::_1f),
        UniformName::new("shape_size", UniformType::_2f),
        UniformName::new("corner_radius", UniformType::_4f),
        UniformName::new("input_to_shape", UniformType::Matrix3x3),
    ]
    .into_iter()
    .chain(ShadowEdge::uniform_names())
}

pub(super) fn shaders(
    renderer: &mut GlesRenderer,
) -> (
    Option<GlesTexProgram>,
    Option<GlesTexProgram>,
    Option<GlesTexProgram>,
) {
    if let Some(shaders) = renderer.egl_context().user_data().get::<RoundingShaders>() {
        return (
            shaders.surface.clone(),
            shaders.color.clone(),
            shaders.border.clone(),
        );
    }
    let surface = renderer
        .compile_custom_texture_shader(
            concat!(
                include_str!("rounded_surface.frag"),
                include_str!("rounding_alpha.frag"),
                include_str!("shadow_distance.frag")
            ),
            &surface_uniform_names().collect::<Vec<_>>(),
        )
        .map_err(
            |error| tracing::warn!(%error, "failed to compile the rounded-window surface shader"),
        )
        .ok();
    let color = renderer
        .compile_custom_texture_shader(
            concat!(
                include_str!("rounded_color.frag"),
                include_str!("rounding_alpha.frag"),
                include_str!("border_fill.frag")
            ),
            &[
                UniformName::new("sweets_scale", UniformType::_1f),
                UniformName::new("behind_opaque_border", UniformType::_1f),
                UniformName::new("element_size", UniformType::_2f),
                UniformName::new("shape_offset", UniformType::_2f),
                UniformName::new("shape_size", UniformType::_2f),
                UniformName::new("corner_radius", UniformType::_4f),
            ]
            .into_iter()
            .chain(fill_uniform_names())
            .collect::<Vec<_>>(),
        )
        .map_err(
            |error| tracing::warn!(%error, "failed to compile the rounded-window color shader"),
        )
        .ok();
    let border = renderer
        .compile_custom_texture_shader(
            concat!(
                include_str!("rounded_border.frag"),
                include_str!("rounding_alpha.frag"),
                include_str!("border_fill.frag")
            ),
            &[
                UniformName::new("sweets_scale", UniformType::_1f),
                UniformName::new("element_size", UniformType::_2f),
                UniformName::new("shape_offset", UniformType::_2f),
                UniformName::new("shape_size", UniformType::_2f),
                UniformName::new("inner_shape_offset", UniformType::_2f),
                UniformName::new("inner_shape_size", UniformType::_2f),
                UniformName::new("outer_radius", UniformType::_4f),
                UniformName::new("inner_radius", UniformType::_4f),
            ]
            .into_iter()
            .chain(fill_uniform_names())
            .collect::<Vec<_>>(),
        )
        .map_err(
            |error| tracing::warn!(%error, "failed to compile the rounded-window border shader"),
        )
        .ok();
    let shadow = renderer
        .compile_custom_texture_shader(
            concat!(
                include_str!("shadow.frag"),
                include_str!("shadow_distance.frag"),
                include_str!("rounding_alpha.frag"),
                include_str!("border_fill.frag")
            ),
            &[
                UniformName::new("sweets_scale", UniformType::_1f),
                UniformName::new("element_size", UniformType::_2f),
                UniformName::new("shape_offset", UniformType::_2f),
                UniformName::new("shape_size", UniformType::_2f),
                UniformName::new("corner_radius", UniformType::_4f),
                UniformName::new("hole_offset", UniformType::_2f),
                UniformName::new("hole_size", UniformType::_2f),
                UniformName::new("hole_radius", UniformType::_4f),
                UniformName::new("reach", UniformType::_1f),
                UniformName::new("power", UniformType::_1f),
            ]
            .into_iter()
            .chain(fill_uniform_names())
            .collect::<Vec<_>>(),
        )
        .map_err(|error| tracing::warn!(%error, "failed to compile the window shadow shader"))
        .ok();
    let data = renderer.egl_context().user_data();
    data.insert_if_missing(|| RoundingShaders {
        surface,
        color,
        border,
        shadow,
    });
    data.get::<RoundingShaders>()
        .map(|shaders| {
            (
                shaders.surface.clone(),
                shaders.color.clone(),
                shaders.border.clone(),
            )
        })
        .unwrap_or_default()
}

/// the shadow falloff program, compiled with the rest of the shaped fills
pub(super) fn shadow_shader(renderer: &mut GlesRenderer) -> Option<GlesTexProgram> {
    let _ = shaders(renderer);
    renderer
        .egl_context()
        .user_data()
        .get::<RoundingShaders>()
        .and_then(|shaders| shaders.shadow.clone())
}

pub(super) fn fitted_radius(
    radius: sweets_config::CornerRadius,
    size: Size<f64, Logical>,
) -> [f32; 4] {
    fit_radius(
        radius.corners().map(f32::from),
        size.w as f32,
        size.h as f32,
    )
}

pub(super) fn expanded_radius(radius: [f32; 4], width: f32, size: Size<f64, Logical>) -> [f32; 4] {
    let expanded = radius.map(|radius| if radius > 0.0 { radius + width } else { 0.0 });
    fit_radius(expanded, size.w as f32, size.h as f32)
}

pub(super) fn will_clip<E: Element>(
    element: &E,
    scale: f64,
    shape: Rectangle<f64, Logical>,
    radius: [f32; 4],
) -> bool {
    let element = element.geometry(scale.into());
    let shape_rect = physical_rect_from_precise_rounded_edges(shape, scale);
    let corners = rounded_corner_bounds(shape, radius)
        .into_iter()
        .map(|rect| rect.to_physical_precise_up(scale));
    let visible = Rectangle::subtract_rects_many([shape_rect], corners);
    !Rectangle::subtract_rects_many([element], visible).is_empty()
}

fn input_to_shape<E: Element>(
    element: &E,
    scale: f64,
    shape: Rectangle<f64, Logical>,
    mapping: TextureRoundingMapping,
) -> Mat3 {
    // adapted from niri's Smithay buffer-to-window mapping (GPL-3.0-or-later).
    let element_geometry = element.geometry(scale.into());
    let element_location = Vec2::new(element_geometry.loc.x as f32, element_geometry.loc.y as f32);
    let element_size = Vec2::new(
        element_geometry.size.w as f32,
        element_geometry.size.h as f32,
    );
    let shape = physical_rect_from_precise_rounded_edges(shape, scale);
    let shape_location = Vec2::new(shape.loc.x as f32, shape.loc.y as f32);
    let shape_size = Vec2::new(shape.size.w as f32, shape.size.h as f32);
    let source = mapping.source_uv;
    let source_location = Vec2::new(source.loc.x as f32, source.loc.y as f32);
    let source_size = Vec2::new(source.size.w as f32, source.size.h as f32);
    let transform = match mapping.transform {
        Transform::_90 => Transform::_270,
        Transform::_270 => Transform::_90,
        other => other,
    };
    let transform = Mat3::from_translation(Vec2::splat(0.5))
        * Mat3::from(transform.matrix())
        * Mat3::from_translation(Vec2::splat(-0.5));
    let y_invert = if mapping.y_inverted {
        Mat3::from_translation(Vec2::new(0.0, 1.0)) * Mat3::from_scale(Vec2::new(1.0, -1.0))
    } else {
        Mat3::IDENTITY
    };
    // Undo buffer sampling before mapping into the untransformed window shape.
    Mat3::from_scale(element_size / shape_size)
        * Mat3::from_translation((element_location - shape_location) / element_size)
        * transform
        * Mat3::from_scale(source_size.recip())
        * Mat3::from_translation(-source_location)
        * y_invert
}

fn fit_radius(radius: [f32; 4], width: f32, height: f32) -> [f32; 4] {
    let ratios = [
        width / (radius[0] + radius[1]),
        width / (radius[3] + radius[2]),
        height / (radius[0] + radius[3]),
        height / (radius[1] + radius[2]),
    ];
    let reduction = ratios.into_iter().fold(1.0_f32, f32::min).min(1.0);
    radius.map(|radius| radius * reduction)
}

/// the part of a fill's hole that it never paints, relative to `origin`
pub(super) fn untouched_hole(
    hole: Rectangle<f64, Logical>,
    radius: [f32; 4],
    scale: f64,
    origin: Point<i32, Physical>,
) -> Rectangle<i32, Physical> {
    let hole = physical_rect_from_precise_rounded_edges(hole, scale);
    let radius = f64::from(radius.into_iter().fold(0.0, f32::max)) * scale;
    // covers the smoothed edge, and half a pixel of rounding when a projection draws this at a tenth
    let inset = radius.ceil() as i32 + 8;
    Rectangle::new(
        hole.loc - origin + Point::from((inset, inset)),
        (
            (hole.size.w - 2 * inset).max(0),
            (hole.size.h - 2 * inset).max(0),
        )
            .into(),
    )
}

pub(super) fn outside_hole(
    rects: &[Rectangle<i32, Physical>],
    hole: Rectangle<i32, Physical>,
) -> Vec<Rectangle<i32, Physical>> {
    Rectangle::subtract_rects_many(rects.iter().copied(), [hole])
}

/// the damage worth shading
///
/// A cropped or scaled element keeps all of it, because its damage no longer starts at `element`
pub(super) fn drawn_outside_hole(
    damage: &[Rectangle<i32, Physical>],
    hole: Rectangle<i32, Physical>,
    dst: Rectangle<i32, Physical>,
    element: Rectangle<i32, Physical>,
) -> Vec<Rectangle<i32, Physical>> {
    if dst.size == element.size {
        outside_hole(damage, hole)
    } else {
        damage.to_vec()
    }
}

fn rounded_corner_bounds(
    shape: Rectangle<f64, Logical>,
    radius: [f32; 4],
) -> [Rectangle<f64, Logical>; 4] {
    let [top_left, top_right, bottom_right, bottom_left] = radius.map(f64::from);
    [
        Rectangle::new(shape.loc, (top_left, top_left).into()),
        Rectangle::new(
            (shape.loc.x + shape.size.w - top_right, shape.loc.y).into(),
            (top_right, top_right).into(),
        ),
        Rectangle::new(
            (
                shape.loc.x + shape.size.w - bottom_right,
                shape.loc.y + shape.size.h - bottom_right,
            )
                .into(),
            (bottom_right, bottom_right).into(),
        ),
        Rectangle::new(
            (shape.loc.x, shape.loc.y + shape.size.h - bottom_left).into(),
            (bottom_left, bottom_left).into(),
        ),
    ]
}

fn matrix_uniform(name: &'static str, matrix: Mat3) -> Uniform<'static> {
    Uniform::new(
        name,
        UniformValue::Matrix3x3 {
            matrices: vec![matrix.to_cols_array()],
            transpose: false,
        },
    )
}

#[cfg(test)]
mod tests {
    use glam::Vec2;
    use smithay::{
        backend::renderer::{element::Id, utils::CommitCounter},
        utils::{Logical, Rectangle, Size, Transform},
    };

    use super::{
        ExtraDamage, TextureRoundingMapping, expanded_radius, fit_radius, fitted_radius,
        input_to_shape, physical_rect_from_precise_rounded_edges, untouched_hole,
    };

    #[test]
    fn untouched_hole_stays_clear_of_every_painted_pixel() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for radius in [[0.0; 4], [12.0; 4], [3.0, 40.0, 0.0, 17.5]] {
                let shape = Rectangle::new((13.0, 7.0).into(), (301.0, 203.0).into());
                let hole = untouched_hole(shape, radius, scale, (0, 0).into());
                let shape = physical_rect_from_precise_rounded_edges(shape, scale);
                assert!(!hole.is_empty());
                let corners = [
                    (hole.loc.x - shape.loc.x, hole.loc.y - shape.loc.y),
                    (
                        shape.loc.x + shape.size.w - hole.loc.x - hole.size.w,
                        shape.loc.y + shape.size.h - hole.loc.y - hole.size.h,
                    ),
                ];
                let reach = radius.into_iter().fold(0.0, f32::max) * scale as f32;
                for (x, y) in corners {
                    // clear of the corner squares, and of half a pixel at a tenth of the size
                    assert!(x.min(y) as f32 >= reach + 6.0, "{radius:?} at {scale}");
                }
            }
        }
        let small = Rectangle::from_size((20.0, 20.0).into());
        assert!(untouched_hole(small, [12.0; 4], 1.0, (0, 0).into()).is_empty());
    }

    #[test]
    fn oversized_radius_fits_without_corner_overlap() {
        assert_eq!(fit_radius([80.0; 4], 100.0, 40.0), [20.0; 4]);
        assert_eq!(
            fitted_radius(
                sweets_config::CornerRadius::uniform(80),
                Size::from((100.0, 40.0))
            ),
            [20.0; 4]
        );
    }

    #[test]
    fn asymmetric_radius_fits_without_reordering_corners() {
        let fitted = fitted_radius(
            sweets_config::CornerRadius::from_corners([80, 20, 10, 20]),
            Size::from((100.0, 60.0)),
        );
        for (actual, expected) in fitted.into_iter().zip([48.0, 12.0, 6.0, 12.0]) {
            assert!((actual - expected).abs() < 0.001);
        }
    }

    #[test]
    fn border_expansion_preserves_square_corners() {
        assert_eq!(
            expanded_radius([0.0, 8.0, 0.0, 8.0], 4.0, Size::from((100.0, 100.0))),
            [0.0, 12.0, 0.0, 12.0]
        );
    }

    #[test]
    fn rounded_surface_mask_rejects_the_fractional_far_edge_overhang() {
        let shape = Rectangle::<f64, Logical>::new((1001.0, 12.0).into(), (1547.0, 1420.0).into());
        // smithay derives this surface width from an already rounded physical
        // origin, so the element can be one pixel wider than the shared clip.
        let element = ExtraDamage::new(
            Id::new(),
            CommitCounter::default(),
            Rectangle::new((1502, 18).into(), (2321, 2130).into()),
        );
        let mapping = TextureRoundingMapping::full(false);

        let transform = input_to_shape(&element, 1.5, shape, mapping);
        let exact_right = transform.transform_point2(Vec2::new(2320.0 / 2321.0, 0.5));
        let overhang = transform.transform_point2(Vec2::new(1.0, 0.5));

        assert!((exact_right.x - 1.0).abs() < 0.000_01);
        assert!(overhang.x > 1.0);
    }

    #[test]
    fn transformed_texture_masks_keep_the_physical_shape() {
        let element = ExtraDamage::new(
            Id::new(),
            CommitCounter::default(),
            Rectangle::new((30, 20).into(), (96, 72).into()),
        );
        let shape =
            Rectangle::<f64, Logical>::new((22.0, 22.0 / 1.5).into(), (60.0, 68.0 / 1.5).into());
        let view_src = Rectangle::new((4.0, 6.0).into(), (32.0, 24.0).into());
        for transform in [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ] {
            let buffer_size = transform.transform_size((64.0, 48.0).into());
            let source = view_src.to_buffer(1.0, transform.invert(), &buffer_size);
            let source_uv = source.downscale((64.0, 48.0));
            for y_inverted in [false, true] {
                let mapping = TextureRoundingMapping {
                    source_uv,
                    transform,
                    y_inverted,
                };
                let matrix = input_to_shape(&element, 1.5, shape, mapping);
                for (x, y) in [(0.0, 0.0), (0.25, 0.75), (1.0, 1.0)] {
                    let sample = transform.matrix().transform_vector2(Vec2::new(x, y) - 0.5) + 0.5;
                    let mut uv = Vec2::new(
                        (source.loc.x + f64::from(sample.x) * source.size.w) as f32 / 64.0,
                        (source.loc.y + f64::from(sample.y) * source.size.h) as f32 / 48.0,
                    );
                    if y_inverted {
                        uv.y = 1.0 - uv.y;
                    }
                    let actual = matrix.transform_point2(uv);
                    let expected = Vec2::new((x * 96.0 - 3.0) / 90.0, (y * 72.0 - 2.0) / 68.0);
                    assert!(
                        actual.abs_diff_eq(expected, 0.000_01),
                        "{transform:?}, inverted={y_inverted}: {actual:?} != {expected:?}"
                    );
                }
            }
        }
    }
}
