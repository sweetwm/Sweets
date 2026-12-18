use smithay::{
    backend::renderer::{
        element::{
            Id, Kind,
            memory::MemoryRenderBufferRenderElement,
            render_elements,
            solid::SolidColorRenderElement,
            surface::WaylandSurfaceRenderElement,
            texture::TextureRenderElement,
            utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement},
        },
        gles::{GlesRenderer, GlesTexture},
    },
    utils::{Physical, Point, Rectangle},
};

use super::{
    CursorSnapshot, FillRenderElement, OutputSceneRenderer, RenderTarget, SceneOutput,
    ScenePreparation, SceneRenderElement, ViewImageCache, color,
    cursor_scale::ScaledXwaylandCursor,
    damage::FullCommitDamage,
    rounding::{
        ExtraDamage, RoundedBorderRenderElement, RoundedColorRenderElement,
        RoundedSurfaceRenderElement, RoundedTextureRenderElement,
    },
    shadow::ShadowRenderElement,
    snapshot::SnapshotRefresh,
};
use crate::shell::SceneElement;

render_elements! {
    pub(super) ProjectedSource<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    ClippedSurface=CropRenderElement<color::ColorSurfaceElement>,
    FullDamageClippedSurface=FullCommitDamage<CropRenderElement<color::ColorSurfaceElement>>,
    RoundedSurface=RoundedSurfaceRenderElement,
    FullDamageRoundedSurface=FullCommitDamage<RoundedSurfaceRenderElement>,
    RoundedSnapshotTexture=RoundedTextureRenderElement,
    RoundedColor=RoundedColorRenderElement,
    RoundedBorder=RoundedBorderRenderElement,
    Shadow=ShadowRenderElement,
    Damage=ExtraDamage,
    RescaledCursor=ScaledXwaylandCursor,
    SnapshotTexture=CropRenderElement<TextureRenderElement<GlesTexture>>,
    ClippedFrozenTexture=CropRenderElement<RescaleRenderElement<TextureRenderElement<GlesTexture>>>,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    ClippedMemory=CropRenderElement<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Solid=SolidColorRenderElement,
    ClippedFill=CropRenderElement<FillRenderElement>,
    ClippedRoundedSurface=CropRenderElement<RoundedSurfaceRenderElement>,
    FullDamageClippedRoundedSurface=FullCommitDamage<CropRenderElement<RoundedSurfaceRenderElement>>,
    ClippedRoundedSnapshotTexture=CropRenderElement<RoundedTextureRenderElement>,
    AnimationShader=CropRenderElement<smithay::backend::renderer::gles::element::TextureShaderElement>,
}

pub(super) type ProjectedRenderElement =
    CropRenderElement<RelocateRenderElement<RescaleRenderElement<ProjectedSource>>>;

impl<'a> SceneOutput<'a> {
    pub(super) fn project(
        self,
        run: &'a crate::shell::SceneProjectedRun,
    ) -> Option<(Self, Rectangle<i32, Physical>)> {
        let clip = if run.role.is_overview_drag() {
            Rectangle::from_size(self.geometry.size).to_physical_precise_round(self.scale)
        } else {
            run.projection
                .viewport
                .map(|clip| {
                    Rectangle::new(clip.loc - self.geometry.loc, clip.size)
                        .to_physical_precise_round(self.scale)
                })
                .unwrap_or(run.projection.tile)
                .intersection(run.projection.tile)?
        };
        let source = run.projection.source;
        let projected = Self {
            geometry: Rectangle::new(source.location.into(), source.size.into()),
            name: &run.output_name,
            target: RenderTarget::Projection {
                display: self.target == RenderTarget::Display,
            },
            ..self
        };
        Some((projected, clip))
    }
}

impl OutputSceneRenderer {
    pub(super) fn prepare_scene_openings(
        &self,
        renderer: &mut GlesRenderer,
        scene: &[SceneElement],
        output: SceneOutput<'_>,
        preparation: &mut ScenePreparation,
    ) {
        let projected = scene.iter().filter_map(|element| {
            let SceneElement::Projected(run) = element else {
                return None;
            };
            if run.role.is_preview() || !element.visible_on_output(output.name, output.geometry) {
                return None;
            }
            let (mut derived, _) = output.project(run)?;
            // only the parent publishes the natural-size sample used to interrupt an opening
            if output.target == RenderTarget::Display && run.output_name == output.name {
                derived.target = output.target;
            }
            Some(run.elements.iter().map(move |element| (element, derived)))
        });
        for (element, source) in scene
            .iter()
            .map(|element| (element, output))
            .chain(projected.flatten())
        {
            if let SceneElement::OpenFade(open) = element
                && element.visible_on_output(source.name, source.geometry)
            {
                let rendered = self.opening.borrow_mut().render(
                    renderer,
                    &mut self.animation_snapshots.borrow_mut(),
                    &self.fill_pixel,
                    open,
                    source,
                    output.name,
                );
                preparation
                    .openings
                    .push((open.view_id, open.generation, Some(rendered)));
            }
        }
    }

    // parent display prepares natural-size textures before projected readers borrow them
    pub(super) fn prepare_projected_resizes(
        &self,
        renderer: &mut GlesRenderer,
        views: &ViewImageCache,
        scene: &[crate::shell::SceneElement],
        output: SceneOutput<'_>,
    ) {
        for element in scene {
            let crate::shell::SceneElement::Projected(run) = element else {
                continue;
            };
            if run.output_name != output.name
                || !element.visible_on_output(output.name, output.geometry)
            {
                continue;
            }
            let source = run.projection.source;
            let derived = SceneOutput {
                geometry: Rectangle::new(source.location.into(), source.size.into()),
                ..output
            };
            for element in &run.elements {
                if let crate::shell::SceneElement::Resize(resize) = element
                    && element.visible_on_output(derived.name, derived.geometry)
                {
                    self.resize.borrow_mut().render(
                        renderer,
                        &mut self.animation_snapshots.borrow_mut(),
                        views,
                        resize,
                        derived,
                    );
                }
            }
        }
    }

    pub(super) fn projected_elements(
        &self,
        renderer: &mut GlesRenderer,
        views: &ViewImageCache,
        run: &crate::shell::SceneProjectedRun,
        cursor: &CursorSnapshot,
        output: SceneOutput<'_>,
        preparation: &mut ScenePreparation,
    ) -> Vec<SceneRenderElement> {
        let Some((derived, clip)) = output.project(run) else {
            return Vec::new();
        };
        let offset = (run.projection.origin - output.geometry.loc.to_f64())
            .to_physical_precise_round(output.scale);
        let profile = self.profile_animations.then(|| {
            (
                std::time::Instant::now(),
                self.optimized_blur_stats(),
                self.animation_snapshot_stats(views),
            )
        });
        let backdrop = match &run.role {
            crate::shell::ProjectionRole::Preview {
                purpose,
                background,
                blocked,
            } => {
                let backdrop = preview_backdrop(background, clip, *purpose);
                if *blocked {
                    return vec![backdrop];
                }
                Some(backdrop)
            }
            crate::shell::ProjectionRole::Workspace
            | crate::shell::ProjectionRole::OverviewDrag { .. } => None,
        };
        // neighbouring output reads the carried window without publishing its snapshot
        let owner_refresh = (run.output_name != output.name)
            .then(|| std::mem::replace(&mut preparation.refresh, SnapshotRefresh::new(false)));
        let prepared = self.prepare_scene_elements(
            renderer,
            views,
            &run.elements,
            cursor,
            derived,
            preparation,
        );
        if let Some(refresh) = owner_refresh {
            preparation.refresh = refresh;
        }
        if run.role.is_preview() && prepared.is_empty() {
            return Vec::new();
        }
        let elements = prepared
            .into_iter()
            .filter_map(|element| {
                let element = match element {
                    SceneRenderElement::Background(_) => return None,
                    SceneRenderElement::Surface(element) => ProjectedSource::Surface(element),
                    SceneRenderElement::ClippedSurface(element) => {
                        ProjectedSource::ClippedSurface(element)
                    }
                    SceneRenderElement::FullDamageClippedSurface(element) => {
                        ProjectedSource::FullDamageClippedSurface(element)
                    }
                    SceneRenderElement::RoundedSurface(element) => {
                        ProjectedSource::RoundedSurface(element)
                    }
                    SceneRenderElement::FullDamageRoundedSurface(element) => {
                        ProjectedSource::FullDamageRoundedSurface(element)
                    }
                    SceneRenderElement::RoundedSnapshotTexture(element) => {
                        ProjectedSource::RoundedSnapshotTexture(element)
                    }
                    SceneRenderElement::RoundedColor(element) => {
                        ProjectedSource::RoundedColor(element)
                    }
                    SceneRenderElement::RoundedBorder(element) => {
                        ProjectedSource::RoundedBorder(element)
                    }
                    SceneRenderElement::Shadow(element) => ProjectedSource::Shadow(element),
                    SceneRenderElement::Damage(element) => ProjectedSource::Damage(element),
                    SceneRenderElement::RescaledCursor(element) => {
                        ProjectedSource::RescaledCursor(element)
                    }
                    SceneRenderElement::SnapshotTexture(element) => {
                        ProjectedSource::SnapshotTexture(element)
                    }
                    SceneRenderElement::ClippedFrozenTexture(element) => {
                        ProjectedSource::ClippedFrozenTexture(element)
                    }
                    SceneRenderElement::Memory(element) => ProjectedSource::Memory(element),
                    SceneRenderElement::ClippedMemory(element) => {
                        ProjectedSource::ClippedMemory(element)
                    }
                    SceneRenderElement::Solid(element) => ProjectedSource::Solid(element),
                    SceneRenderElement::ClippedFill(element) => {
                        ProjectedSource::ClippedFill(element)
                    }
                    SceneRenderElement::ClippedRoundedSurface(element) => {
                        ProjectedSource::ClippedRoundedSurface(element)
                    }
                    SceneRenderElement::FullDamageClippedRoundedSurface(element) => {
                        ProjectedSource::FullDamageClippedRoundedSurface(element)
                    }
                    SceneRenderElement::ClippedRoundedSnapshotTexture(element) => {
                        ProjectedSource::ClippedRoundedSnapshotTexture(element)
                    }
                    SceneRenderElement::AnimationShader(element) => {
                        ProjectedSource::AnimationShader(element)
                    }
                    _ => return None,
                };
                let element = RescaleRenderElement::from_element(
                    element,
                    Point::default(),
                    run.projection.scale,
                );
                let element =
                    RelocateRenderElement::from_element(element, offset, Relocate::Relative);
                CropRenderElement::from_element(element, output.scale, clip)
            })
            .collect::<Vec<_>>();
        let mut elements = if let crate::shell::ProjectionRole::Preview { purpose, .. } = &run.role
        {
            elements
                .into_iter()
                .map(|element| super::representation::preview(element, *purpose).into())
                .collect::<Vec<_>>()
        } else {
            elements
                .into_iter()
                .map(SceneRenderElement::from)
                .collect::<Vec<_>>()
        };
        elements.extend(backdrop);
        if let Some((started, blur, snapshots)) = profile {
            tracing::debug!(
                output = output.name,
                preparation_us = started.elapsed().as_micros(),
                elements = elements.len(),
                reader_cache_unchanged = blur == self.optimized_blur_stats()
                    && snapshots == self.animation_snapshot_stats(views),
                "prepared projected scene run"
            );
        }
        elements
    }
}

fn preview_backdrop(
    id: &Id,
    geometry: Rectangle<i32, smithay::utils::Physical>,
    purpose: crate::capture::ScenePurpose,
) -> SceneRenderElement {
    SolidColorRenderElement::new(
        id.namespaced(super::representation::namespace(purpose)),
        geometry,
        smithay::backend::renderer::utils::CommitCounter::default(),
        smithay::backend::renderer::Color32F::BLACK,
        Kind::Unspecified,
    )
    .into()
}
