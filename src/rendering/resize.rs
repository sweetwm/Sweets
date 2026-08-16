#![allow(
    unsafe_code,
    reason = "binding two compositor-owned GLES textures requires Smithay's explicit raw-GL context boundary"
)]

use std::collections::HashSet;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, Offscreen, Texture,
            damage::OutputDamageTracker,
            element::{Element, Kind, RenderElement, UnderlyingStorage, utils::CropRenderElement},
            gles::{
                GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexture, Uniform,
                UniformName, UniformType, ffi,
            },
            sync::SyncPoint,
            utils::{CommitCounter, DamageSet, OpaqueRegions},
        },
    },
    utils::{Buffer, Logical, Physical, Rectangle, Scale, Size, Transform, user_data::UserDataMap},
};
use tracing::warn;

use crate::{
    animation::TransitionGeneration,
    desktop::ViewId,
    shell::{SceneResize, SurfaceDamagePolicy},
};

use super::animation_snapshot::AnimationSnapshotError;
use super::{
    SceneOutput, SceneRenderElement,
    animation_snapshot::{
        AnimationSnapshotCache, AnimationSnapshotRole, CachedAnimationSnapshotRequest,
        SceneAnimationSnapshotRequest,
    },
    geometry::physical_rect_from_rounded_edges,
    rounding::{RoundedTextureRenderElement, TextureRoundingMapping, fitted_radius, shaders},
    snapshot::CloseSnapshotCache,
};

const MIX_SHADER: &str = r#"
precision highp float;

varying vec2 v_coords;
uniform float alpha;
uniform sampler2D source_texture;
uniform sampler2D destination_texture;
uniform float progress;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    vec2 uv = clamp(v_coords, vec2(0.0), vec2(1.0));
    vec4 source = texture2D(source_texture, uv);
    vec4 destination = texture2D(destination_texture, uv);
    vec4 color = mix(source, destination, clamp(progress, 0.0, 1.0)) * alpha;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif
    gl_FragColor = color;
}
"#;

struct ResizeShaders(Option<GlesPixelProgram>);

struct PendingResizeTexture {
    texture: GlesTexture,
    sync: SyncPoint,
    content: Rectangle<i32, Logical>,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
    opacity: f32,
    radius: sweets_config::CornerRadius,
}

struct AcceptedResizeTexture {
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    opacity: f32,
    radius: sweets_config::CornerRadius,
}

struct ResizeEntry {
    view_id: ViewId,
    generation: TransitionGeneration,
    output_name: String,
    source: GlesTexture,
    destination: GlesTexture,
    accepted: Option<AcceptedResizeTexture>,
    pending: Option<PendingResizeTexture>,
}

#[derive(Default)]
pub(super) struct ResizeRenderCache {
    entries: Vec<ResizeEntry>,
    live: HashSet<(ViewId, TransitionGeneration)>,
    failed: bool,
}

impl ResizeRenderCache {
    pub(super) fn begin_frame(&mut self) {
        self.live.clear();
        self.failed = false;
    }

    pub(super) fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &mut AnimationSnapshotCache,
        close: &CloseSnapshotCache,
        resize: &SceneResize,
        output: SceneOutput<'_>,
    ) -> Option<SceneRenderElement> {
        self.live.insert((resize.view_id, resize.generation));
        if output.target != super::RenderTarget::Display {
            return self.render_accepted(renderer, resize, output);
        }
        match self.prepare(renderer, snapshots, close, resize, output) {
            Ok(element) => Some(element),
            Err(error) => {
                self.failed = true;
                warn!(
                    view = ?resize.view_id,
                    generation = resize.generation.get(),
                    %error,
                    "window resize animation fell back to the ready presentation"
                );
                None
            }
        }
    }

    fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &mut AnimationSnapshotCache,
        close: &CloseSnapshotCache,
        resize: &SceneResize,
        output: SceneOutput<'_>,
    ) -> Result<SceneRenderElement, ResizeRenderError> {
        if resize.geometry_content.size.0 <= 0 || resize.geometry_content.size.1 <= 0 {
            return Err(ResizeRenderError::InvalidGeometry);
        }
        if !resize.radius.is_zero() && shaders(renderer).0.is_none() {
            return Err(ResizeRenderError::Shader);
        }
        let entry_index = self.entries.iter().position(|entry| {
            entry.view_id == resize.view_id && entry.generation == resize.generation
        });
        let index = if let Some(index) = entry_index {
            index
        } else {
            let source = self
                .entries
                .iter()
                .filter(|entry| entry.view_id == resize.view_id)
                .filter_map(|entry| entry.accepted.as_ref())
                .find(|accepted| {
                    accepted.content
                        == Rectangle::new(
                            resize.source_content.location.into(),
                            resize.source_content.size.into(),
                        )
                })
                .map(|accepted| accepted.texture.clone())
                .or_else(|| {
                    let elements = close.content_elements(resize.view_id, output.scale);
                    let descriptor = snapshot_descriptor(
                        resize,
                        AnimationSnapshotRole::Source,
                        resize.source_outer,
                        resize.source_content,
                        0,
                        output,
                    );
                    snapshots
                        .prepare_cached(renderer, descriptor, elements)
                        .ok()
                        .map(|snapshot| snapshot.ordered_texture().clone())
                })
                .ok_or(ResizeRenderError::SourceSnapshot)?;
            let destination = prepare_destination(renderer, snapshots, resize, output)?;
            self.entries.push(ResizeEntry {
                view_id: resize.view_id,
                generation: resize.generation,
                output_name: resize.destination.output_name.clone(),
                source,
                destination,
                accepted: None,
                pending: None,
            });
            self.entries.len() - 1
        };

        let destination = prepare_destination(renderer, snapshots, resize, output)?;
        self.entries[index].destination = destination;
        let (texture, sync) = render_mix(
            renderer,
            &self.entries[index].source,
            &self.entries[index].destination,
            resize.geometry_content.size.into(),
            output.scale,
            resize.progress,
        )?;
        let content = Rectangle::new(
            resize.geometry_content.location.into(),
            resize.geometry_content.size.into(),
        );
        self.entries[index].pending = Some(PendingResizeTexture {
            texture: texture.clone(),
            sync,
            content,
            output_geometry: output.geometry,
            output_scale: output.scale,
            opacity: resize.opacity,
            radius: resize.radius,
        });
        resize_texture_element(
            renderer,
            texture,
            content,
            resize.opacity,
            resize.radius,
            output,
        )
        .ok_or(ResizeRenderError::Shader)
    }

    fn render_accepted(
        &self,
        renderer: &mut GlesRenderer,
        resize: &SceneResize,
        output: SceneOutput<'_>,
    ) -> Option<SceneRenderElement> {
        let accepted = self
            .entries
            .iter()
            .find(|entry| entry.view_id == resize.view_id && entry.generation == resize.generation)?
            .accepted
            .as_ref()?;
        resize_texture_element(
            renderer,
            accepted.texture.clone(),
            accepted.content,
            accepted.opacity,
            accepted.radius,
            output,
        )
    }

    pub(super) fn accept_output(
        &mut self,
        renderer: &GlesRenderer,
        close: &CloseSnapshotCache,
        output_name: &str,
    ) {
        for entry in &mut self.entries {
            if entry.output_name != output_name {
                continue;
            }
            let Some(pending) = entry.pending.take() else {
                continue;
            };
            let _copy_complete = pending.sync.is_reached();
            close.replace_resize_content(
                renderer,
                entry.view_id,
                pending.texture.clone(),
                pending.content,
                pending.output_geometry,
                pending.output_scale,
            );
            entry.accepted = Some(AcceptedResizeTexture {
                texture: pending.texture,
                content: pending.content,
                opacity: pending.opacity,
                radius: pending.radius,
            });
        }
    }

    pub(super) fn finish_frame(&mut self, snapshots: &mut AnimationSnapshotCache) {
        let live = &self.live;
        self.entries.retain(|entry| {
            let retain = live.contains(&(entry.view_id, entry.generation));
            if !retain {
                snapshots.release_transition(entry.view_id, entry.generation);
            }
            retain
        });
        snapshots.maintain();
    }

    pub(super) fn take_failed(&mut self) -> bool {
        std::mem::take(&mut self.failed)
    }

    pub(super) const fn has_failed(&self) -> bool {
        self.failed
    }
}

fn prepare_destination(
    renderer: &mut GlesRenderer,
    snapshots: &mut AnimationSnapshotCache,
    resize: &SceneResize,
    output: SceneOutput<'_>,
) -> Result<GlesTexture, ResizeRenderError> {
    let mut scene = resize.destination.clone();
    scene.opacity = 1.0;
    scene.rounding = None;
    scene.protocol_blur = None;
    scene.snapshot_owner = None;
    let descriptor = snapshot_descriptor(
        resize,
        AnimationSnapshotRole::Destination,
        resize.target_outer,
        resize.target_content,
        resize.content_revision,
        output,
    );
    snapshots
        .prepare_scene(
            renderer,
            SceneAnimationSnapshotRequest { descriptor, scene },
        )
        .map(|snapshot| snapshot.ordered_texture().clone())
        .map_err(ResizeRenderError::DestinationSnapshot)
}

fn snapshot_descriptor(
    resize: &SceneResize,
    role: AnimationSnapshotRole,
    outer: crate::layout::LayoutRect,
    content: crate::layout::LayoutRect,
    content_revision: u64,
    output: SceneOutput<'_>,
) -> CachedAnimationSnapshotRequest {
    CachedAnimationSnapshotRequest {
        view_id: resize.view_id,
        transition: resize.generation,
        role,
        output_name: resize.destination.output_name.clone(),
        outer,
        content,
        content_revision,
        output_geometry: output.geometry,
        output_scale: output.scale,
        output_transform: output.transform,
        opacity_basis: 1.0,
        corner_radius: sweets_config::CornerRadius::default(),
        visual_epoch: 0,
        damage_policy: SurfaceDamagePolicy::Tracked,
    }
}

fn render_mix(
    renderer: &mut GlesRenderer,
    source: &GlesTexture,
    destination: &GlesTexture,
    logical_size: Size<i32, Logical>,
    scale: f64,
    progress: f32,
) -> Result<(GlesTexture, SyncPoint), ResizeRenderError> {
    let physical_size = logical_size.to_physical_precise_round(scale);
    if physical_size.w <= 0 || physical_size.h <= 0 {
        return Err(ResizeRenderError::InvalidGeometry);
    }
    let shader = resize_shader(renderer).ok_or(ResizeRenderError::Shader)?;
    let element = DualTextureMixElement::new(
        shader,
        source.clone(),
        destination.clone(),
        logical_size,
        progress,
    );
    let buffer_size: Size<i32, Buffer> = (physical_size.w, physical_size.h).into();
    let mut texture =
        Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Abgr8888, buffer_size)
            .map_err(|_| ResizeRenderError::Renderer)?;
    let mut framebuffer = renderer
        .bind(&mut texture)
        .map_err(|_| ResizeRenderError::Renderer)?;
    let mut tracker = OutputDamageTracker::new(physical_size, scale, Transform::Normal);
    let result = tracker
        .render_output(
            renderer,
            &mut framebuffer,
            0,
            &[element],
            Color32F::TRANSPARENT,
        )
        .map_err(|_| ResizeRenderError::Renderer)?;
    let sync = result.sync;
    drop(framebuffer);
    Ok((texture, sync))
}

fn resize_texture_element(
    renderer: &mut GlesRenderer,
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    opacity: f32,
    radius: sweets_config::CornerRadius,
    output: SceneOutput<'_>,
) -> Option<SceneRenderElement> {
    use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};

    let physical = physical_rect_from_rounded_edges(content, output.geometry, output.scale);
    let texture_size = texture.size();
    let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None);
    let element = TextureRenderElement::from_texture_buffer(
        physical.loc.to_f64(),
        &buffer,
        Some(opacity.clamp(0.0, 1.0)),
        Some(Rectangle::from_size(Size::<f64, Logical>::from((
            f64::from(texture_size.w),
            f64::from(texture_size.h),
        )))),
        Some(content.size),
        Kind::Unspecified,
    );
    if radius.is_zero() {
        return CropRenderElement::from_element(element, output.scale, physical).map(Into::into);
    }
    let (Some(shader), _, _) = shaders(renderer) else {
        return None;
    };
    let local_shape = Rectangle::new(
        (content.loc - output.geometry.loc).to_f64(),
        content.size.to_f64(),
    );
    let mapping = TextureRoundingMapping {
        buffer_size: (texture_size.w, texture_size.h).into(),
        view_src: Rectangle::from_size(Size::<f64, Logical>::from((
            f64::from(texture_size.w),
            f64::from(texture_size.h),
        ))),
        transform: Transform::Normal,
        y_inverted: false,
    };
    Some(
        RoundedTextureRenderElement::from_snapshot(
            element,
            output.scale,
            local_shape,
            fitted_radius(radius, local_shape.size),
            mapping,
            shader,
        )
        .into(),
    )
}

fn resize_shader(renderer: &mut GlesRenderer) -> Option<GlesPixelProgram> {
    if let Some(shader) = renderer.egl_context().user_data().get::<ResizeShaders>() {
        return shader.0.clone();
    }
    let shader = renderer
        .compile_custom_pixel_shader(
            MIX_SHADER,
            &[
                UniformName::new("source_texture", UniformType::_1i),
                UniformName::new("destination_texture", UniformType::_1i),
                UniformName::new("progress", UniformType::_1f),
            ],
        )
        .map_err(|error| warn!(%error, "failed to compile the window resize mix shader"))
        .ok();
    renderer
        .egl_context()
        .user_data()
        .insert_if_missing(|| ResizeShaders(shader));
    renderer
        .egl_context()
        .user_data()
        .get::<ResizeShaders>()
        .and_then(|shader| shader.0.clone())
}

struct DualTextureMixElement {
    inner: smithay::backend::renderer::gles::element::PixelShaderElement,
    source: GlesTexture,
    destination: GlesTexture,
}

impl DualTextureMixElement {
    fn new(
        shader: GlesPixelProgram,
        source: GlesTexture,
        destination: GlesTexture,
        size: Size<i32, Logical>,
        progress: f32,
    ) -> Self {
        Self {
            inner: smithay::backend::renderer::gles::element::PixelShaderElement::new(
                shader,
                Rectangle::from_size(size),
                None,
                1.0,
                vec![
                    Uniform::new("source_texture", 0_i32),
                    Uniform::new("destination_texture", 1_i32),
                    Uniform::new("progress", progress.clamp(0.0, 1.0)),
                ],
                Kind::Unspecified,
            ),
            source,
            destination,
        }
    }
}

impl Element for DualTextureMixElement {
    fn id(&self) -> &smithay::backend::renderer::element::Id {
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
        self.inner.damage_since(scale, commit)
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

impl RenderElement<GlesRenderer> for DualTextureMixElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        frame.with_context(|gl| unsafe {
            for (unit, texture) in [(0, &self.source), (1, &self.destination)] {
                gl.ActiveTexture(ffi::TEXTURE0 + unit);
                gl.BindTexture(ffi::TEXTURE_2D, texture.tex_id());
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, ffi::LINEAR as i32);
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, ffi::LINEAR as i32);
                gl.TexParameteri(
                    ffi::TEXTURE_2D,
                    ffi::TEXTURE_WRAP_S,
                    ffi::CLAMP_TO_EDGE as i32,
                );
                gl.TexParameteri(
                    ffi::TEXTURE_2D,
                    ffi::TEXTURE_WRAP_T,
                    ffi::CLAMP_TO_EDGE as i32,
                );
            }
        })?;
        let result = self
            .inner
            .draw(frame, src, dst, damage, opaque_regions, cache);
        frame.with_context(|gl| unsafe {
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
        })?;
        result
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

#[derive(Debug)]
enum ResizeRenderError {
    InvalidGeometry,
    SourceSnapshot,
    DestinationSnapshot(AnimationSnapshotError),
    Shader,
    Renderer,
}

impl std::fmt::Display for ResizeRenderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidGeometry => "invalid intermediate geometry",
            Self::SourceSnapshot => "source snapshot is unavailable",
            Self::DestinationSnapshot(error) => {
                return write!(formatter, "destination snapshot is unavailable: {error}");
            }
            Self::Shader => "resize shader is unavailable",
            Self::Renderer => "renderer could not prepare the resize texture",
        })
    }
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::{
            egl::{EGLContext, EGLDisplay, native::EGLSurfacelessDisplay},
            renderer::{
                Color32F, ExportMem, Texture,
                element::{Id, Kind, solid::SolidColorRenderElement},
                gles::{GlesRenderer, GlesTexture},
                utils::CommitCounter,
            },
        },
        utils::{Physical, Rectangle},
    };

    use super::render_mix;
    use crate::rendering::animation_snapshot::render_snapshot_elements;

    #[test]
    fn dual_texture_mix_preserves_spatial_content_and_exact_endpoints() {
        let Some(mut renderer) = surfaceless_renderer() else {
            eprintln!("EGL surfaceless rendering unavailable; resize shader lab skipped");
            return;
        };
        let clip = Rectangle::<i32, Physical>::new((0, 0).into(), (4, 2).into());
        let source = [
            SolidColorRenderElement::new(
                Id::new(),
                Rectangle::new((0, 0).into(), (2, 2).into()),
                CommitCounter::default(),
                Color32F::new(1.0, 0.0, 0.0, 1.0),
                Kind::Unspecified,
            ),
            SolidColorRenderElement::new(
                Id::new(),
                Rectangle::new((2, 0).into(), (2, 2).into()),
                CommitCounter::default(),
                Color32F::new(0.0, 1.0, 0.0, 1.0),
                Kind::Unspecified,
            ),
        ];
        let (source, source_sync) = render_snapshot_elements(&mut renderer, clip, 1.0, &source)
            .expect("source pattern renders");
        source_sync.wait().expect("source pattern completes");
        let destination = [SolidColorRenderElement::new(
            Id::new(),
            clip,
            CommitCounter::default(),
            Color32F::new(0.0, 0.0, 1.0, 1.0),
            Kind::Unspecified,
        )];
        let (destination, destination_sync) =
            render_snapshot_elements(&mut renderer, clip, 1.0, &destination)
                .expect("destination pattern renders");
        destination_sync
            .wait()
            .expect("destination pattern completes");

        let (first, first_sync) = render_mix(
            &mut renderer,
            &source,
            &destination,
            (4, 2).into(),
            1.0,
            0.0,
        )
        .expect("source endpoint mixes");
        first_sync.wait().expect("source endpoint completes");
        let first = read_texture(&mut renderer, &first);
        assert_eq!(
            first
                .chunks_exact(4)
                .filter(|pixel| *pixel == [255, 0, 0, 255])
                .count(),
            4
        );
        assert_eq!(
            first
                .chunks_exact(4)
                .filter(|pixel| *pixel == [0, 255, 0, 255])
                .count(),
            4
        );

        let (middle, middle_sync) = render_mix(
            &mut renderer,
            &source,
            &destination,
            (4, 2).into(),
            1.0,
            0.5,
        )
        .expect("midpoint mixes");
        middle_sync.wait().expect("midpoint completes");
        let middle = read_texture(&mut renderer, &middle);
        assert!(middle.chunks_exact(4).all(|pixel| {
            matches!(
                pixel,
                [127 | 128, 0, 127 | 128, 255] | [0, 127 | 128, 127 | 128, 255]
            )
        }));

        let (last, last_sync) = render_mix(
            &mut renderer,
            &source,
            &destination,
            (4, 2).into(),
            1.0,
            1.0,
        )
        .expect("destination endpoint mixes");
        last_sync.wait().expect("destination endpoint completes");
        assert!(
            read_texture(&mut renderer, &last)
                .chunks_exact(4)
                .all(|pixel| pixel == [0, 0, 255, 255])
        );

        let translucent_source = [SolidColorRenderElement::new(
            Id::new(),
            clip,
            CommitCounter::default(),
            Color32F::new(1.0, 0.0, 0.0, 0.5),
            Kind::Unspecified,
        )];
        let (translucent_source, translucent_sync) =
            render_snapshot_elements(&mut renderer, clip, 1.0, &translucent_source)
                .expect("translucent source renders");
        translucent_sync
            .wait()
            .expect("translucent source completes");
        let (alpha_middle, alpha_sync) = render_mix(
            &mut renderer,
            &translucent_source,
            &destination,
            (4, 2).into(),
            1.0,
            0.5,
        )
        .expect("translucent midpoint mixes");
        alpha_sync.wait().expect("translucent midpoint completes");
        assert!(
            read_texture(&mut renderer, &alpha_middle)
                .chunks_exact(4)
                .all(|pixel| matches!(pixel, [127 | 128, 0, 127 | 128, 191 | 192]))
        );
    }

    fn read_texture(renderer: &mut GlesRenderer, texture: &GlesTexture) -> Vec<u8> {
        let mapping = renderer
            .copy_texture(
                texture,
                Rectangle::from_size(texture.size()),
                smithay::backend::allocator::Fourcc::Abgr8888,
            )
            .expect("resize texture can be downloaded");
        renderer
            .map_texture(&mapping)
            .expect("resize texture can be mapped")
            .to_vec()
    }

    #[allow(
        unsafe_code,
        reason = "Smithay EGL construction requires an audited unsafe call"
    )]
    fn surfaceless_renderer() -> Option<GlesRenderer> {
        unsafe {
            let display = EGLDisplay::new(EGLSurfacelessDisplay).ok()?;
            let context = EGLContext::new(&display).ok()?;
            GlesRenderer::new(context).ok()
        }
    }
}
