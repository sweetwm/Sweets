use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle, Size},
};

use crate::shell::{
    SceneProtocolBlur, SceneRounding, SceneSurface, SceneViewImage, ShellState,
    SurfaceDamagePolicy, appearance::PresentedAppearance, view::View,
};
use crate::{desktop::ViewId, layout::LayoutRect};

/// geometry shared by every consumer of one ready managed-window presentation
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WindowVisualGeometry {
    outer: LayoutRect,
    content: LayoutRect,
    surface_location: Point<i32, Logical>,
}

impl WindowVisualGeometry {
    pub(crate) const fn new(
        outer: LayoutRect,
        content: LayoutRect,
        surface_location: Point<i32, Logical>,
    ) -> Self {
        Self {
            outer,
            content,
            surface_location,
        }
    }

    pub(crate) const fn outer(self) -> LayoutRect {
        self.outer
    }

    pub(crate) const fn content(self) -> LayoutRect {
        self.content
    }

    pub(crate) const fn surface_location(self) -> Point<i32, Logical> {
        self.surface_location
    }

    pub(crate) fn translated(self, offset: Point<i32, Logical>) -> Self {
        Self {
            outer: translate_rect(self.outer, offset),
            content: translate_rect(self.content, offset),
            surface_location: self.surface_location + offset,
        }
    }

    pub(crate) fn outer_rectangle(self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.outer.location.into(), self.outer.size.into())
    }

    pub(crate) fn content_rectangle(self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.content.location.into(), self.content.size.into())
    }

    pub(crate) fn capture_projection(self) -> WindowCaptureProjection {
        let origin = Point::<i32, Logical>::from(self.content.location);
        WindowCaptureProjection {
            logical_size: Size::from(self.content.size),
            surface_location: self.surface_location - origin,
            cursor_offset: Point::from((-f64::from(origin.x), -f64::from(origin.y))),
        }
    }

    pub(crate) fn popup_projection(
        self,
        offset: Point<i32, Logical>,
        popup_geometry: Rectangle<i32, Logical>,
    ) -> PopupVisualProjection {
        let anchor = Point::<i32, Logical>::from(self.content.location) + offset;
        PopupVisualProjection {
            surface_location: anchor - popup_geometry.loc,
            visibility: Rectangle::new(anchor, popup_geometry.size),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PopupVisualProjection {
    pub(crate) surface_location: Point<i32, Logical>,
    pub(crate) visibility: Rectangle<i32, Logical>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowCaptureProjection {
    pub(crate) logical_size: Size<i32, Logical>,
    pub(crate) surface_location: Point<i32, Logical>,
    pub(crate) cursor_offset: Point<f64, Logical>,
}

/// one immutable identity sample of a ready managed window
///
/// this object owns no policy and applies no transform. Scene generation,
/// hit-testing, isolated capture, and the dormant animation snapshot lab all
/// consume this same ready geometry
#[derive(Clone, Copy)]
pub(crate) struct WindowVisualFrame<'a> {
    root: &'a WlSurface,
    geometry: WindowVisualGeometry,
    output_name: &'a str,
    output_clip: Option<Rectangle<i32, Logical>>,
    slide_clip: Option<Rectangle<i32, Logical>>,
    appearance: PresentedAppearance,
    damage_policy: SurfaceDamagePolicy,
    image: SceneViewImage,
    special: bool,
}

impl WindowVisualFrame<'_> {
    pub(crate) fn root(&self) -> &WlSurface {
        self.root
    }

    pub(crate) const fn geometry(&self) -> WindowVisualGeometry {
        self.geometry
    }

    pub(crate) fn output_name(&self) -> &str {
        self.output_name
    }

    pub(crate) const fn output_clip(&self) -> Option<Rectangle<i32, Logical>> {
        self.output_clip
    }

    pub(crate) const fn slide_clip(&self) -> Option<Rectangle<i32, Logical>> {
        self.slide_clip
    }

    pub(in crate::shell) const fn appearance(&self) -> PresentedAppearance {
        self.appearance
    }

    pub(crate) const fn special(&self) -> bool {
        self.special
    }

    pub(crate) const fn snapshot_owner(&self) -> Option<crate::shell::ImageId> {
        self.image.refreshed()
    }

    pub(crate) fn has_root_buffer(&self) -> bool {
        with_renderer_surface_state(self.root, |state| state.buffer().is_some()).unwrap_or(false)
    }

    /// the root surface this frame contributes to the scene
    pub(crate) fn root_scene_surface(
        &self,
        protocol_blur: Option<SceneProtocolBlur>,
    ) -> SceneSurface {
        let content = self.geometry.content_rectangle();
        let clip = self.output_clip.map_or(Some(content), |output| {
            content
                .intersection(output)
                .or_else(|| Some(Rectangle::new(output.loc, (0, 0).into())))
        });
        SceneSurface {
            snapshot_opacity: None,
            surface: self.root.clone(),
            location: self.geometry.surface_location(),
            clip,
            visibility: None,
            output_name: self.output_name.to_owned(),
            image: self.image,
            damage_policy: self.damage_policy,
            rounding: (!self.appearance.corner_radius().is_zero()).then_some(SceneRounding {
                geometry: content,
                radius: self.appearance.corner_radius(),
            }),
            border_ring: None,
            opacity: self.appearance.opacity(),
            protocol_blur,
            optimized_blur_source: false,
            exclusive_output: self.output_clip.is_some(),
            special: self.special,
        }
    }
}

impl ShellState {
    pub(crate) fn window_visual_frame(&self, id: ViewId) -> Option<WindowVisualFrame<'_>> {
        self.window_visual_frame_with_projection(id, false)
    }

    /// isolated capture can use committed content after its display projection is retired
    pub(in crate::shell) fn committed_window_capture_frame(
        &self,
        id: ViewId,
    ) -> Option<WindowVisualFrame<'_>> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        let content = LayoutRect::new((0, 0), view.committed_size()?);
        let output_name = self
            .desktop
            .pacing_output_name_for_view(id)
            .or_else(|| self.desktop.selected_output_name())?;
        Some(WindowVisualFrame {
            root: view.root_surface(),
            geometry: WindowVisualGeometry::new(content, content, view.surface_location(content)),
            output_name,
            output_clip: None,
            slide_clip: None,
            appearance: self.presented_appearance(view),
            damage_policy: if view.is_x11() {
                SurfaceDamagePolicy::FullOnFractionalScale
            } else {
                SurfaceDamagePolicy::Tracked
            },
            image: SceneViewImage::Unrelated,
            special: false,
        })
    }

    pub(in crate::shell) fn window_visual_frame_for_scene(
        &self,
        id: ViewId,
    ) -> Option<WindowVisualFrame<'_>> {
        self.window_visual_frame_with_projection(id, true)
    }

    fn window_visual_frame_with_projection(
        &self,
        id: ViewId,
        scene: bool,
    ) -> Option<WindowVisualFrame<'_>> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        let workspace = self.workspace_visual_geometry(id, scene);
        let (outer, content, output_name, workspace_output_clip) =
            if let Some((outer, content, output_name, output_bounds)) = workspace {
                (
                    outer,
                    content,
                    output_name,
                    Some(Rectangle::new(
                        output_bounds.location.into(),
                        output_bounds.size.into(),
                    )),
                )
            } else if let Some((outer, content)) = self.retained_background_geometry(id) {
                // a view the round retains is drawn where it was, which the
                // round that retained it knows and the presented sample no
                // longer does; see `RetainedBackground`.
                (outer, content, self.presented_output_name(id)?, None)
            } else {
                let (outer, content) = self.presented_target(id)?;
                (outer, content, self.presented_output_name(id)?, None)
            };
        // the Overview drag projection clips the complete window at its destination
        let confined = self.overview_ghost_projection(id).is_none()
            && self.view_presentation_is_output_confined(id);
        let clips = managed_output_clips(
            workspace_output_clip,
            confined,
            self.desktop.output_bounds(output_name),
        );
        let appearance = self.presented_appearance(view);
        let presented_content = content;
        let (outer, content) = self.covered_by_commit(view, outer, content);
        let geometry = WindowVisualGeometry::new(outer, content, view.surface_location(content));
        let geometry = if workspace.is_some() {
            geometry
        } else {
            geometry.translated(self.movement_offset(id, outer, scene))
        };
        let motion_snapshots_enabled = self.animations.enabled()
            && self.animations.window_move().enabled()
            && !self.animations.window_move().duration().is_zero();
        let close_snapshots_enabled = self.animations.enabled()
            && self.animations.window_close().enabled()
            && !self.animations.window_close().duration().is_zero();
        let minimize_snapshots_enabled = self.animations.enabled()
            && self.animations.window_minimize().enabled()
            && !self.animations.window_minimize().duration().is_zero();
        let refreshes_image = !self.has_vacated_slot_presentation(id)
            && (!self.desktop.is_floating(id)
                || self.desktop.is_covering(id)
                || motion_snapshots_enabled
                || close_snapshots_enabled
                || minimize_snapshots_enabled)
            // the renderer caches the natural content clip, before the output
            // boundary. A settled floating window may still straddle that boundary
            && self.desktop.output_meets(output_name, geometry.outer());
        let image = if self.holds_resize_source(id) || content != presented_content {
            // a transparent root can hide an already resized child from the coverage check
            SceneViewImage::Retain(crate::shell::ImageId::View(id))
        } else if refreshes_image {
            SceneViewImage::Refresh(crate::shell::ImageId::View(id))
        } else if motion_snapshots_enabled
            && (view.motion.is_some()
                || self.desktop.move_overlay() == Some(id)
                || self.dropped_view_awaiting_relayout() == Some(id))
        {
            // retargeted move may still straddle outputs while its logical
            // destination changes. Keep its last complete pixels for a resize
            SceneViewImage::Retain(crate::shell::ImageId::View(id))
        } else {
            SceneViewImage::Unrelated
        };
        Some(WindowVisualFrame {
            root: view.root_surface(),
            geometry,
            output_name,
            output_clip: clips.presentation,
            slide_clip: workspace_output_clip,
            appearance,
            damage_policy: if view.is_x11() {
                SurfaceDamagePolicy::FullOnFractionalScale
            } else {
                SurfaceDamagePolicy::Tracked
            },
            image,
            special: self.presented_is_special(id),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ManagedOutputClips {
    presentation: Option<Rectangle<i32, Logical>>,
    snapshot: Option<Rectangle<i32, Logical>>,
}

impl crate::shell::ShellState {
    fn covered_by_commit(
        &self,
        view: &View,
        outer: LayoutRect,
        content: LayoutRect,
    ) -> (LayoutRect, LayoutRect) {
        if view.motion.is_some() || view.open.is_some() {
            return (outer, content);
        }
        let Some(committed) = view.committed_size() else {
            return (outer, content);
        };
        if super::super::audit::covers(content.size, Some(committed)) {
            return (outer, content);
        }
        let size = (
            content.size.0.min(committed.0).max(0),
            content.size.1.min(committed.1).max(0),
        );
        let border = self.desktop.border_width(view.id());
        let content = LayoutRect::new(content.location, size);
        let outer = LayoutRect::new(
            outer.location,
            (
                size.0.saturating_add(border.saturating_mul(2)),
                size.1.saturating_add(border.saturating_mul(2)),
            ),
        );
        (outer, content)
    }
}

fn managed_output_clips(
    workspace_clip: Option<Rectangle<i32, Logical>>,
    movement_owned: bool,
    owner_bounds: Option<LayoutRect>,
) -> ManagedOutputClips {
    let presentation = workspace_clip.or_else(|| {
        if !movement_owned {
            return None;
        }
        let bounds = owner_bounds?;
        Some(Rectangle::new(bounds.location.into(), bounds.size.into()))
    });
    ManagedOutputClips {
        presentation,
        snapshot: workspace_clip,
    }
}

fn translate_rect(rect: LayoutRect, offset: Point<i32, Logical>) -> LayoutRect {
    LayoutRect::new(
        (
            rect.location.0.saturating_add(offset.x),
            rect.location.1.saturating_add(offset.y),
        ),
        rect.size,
    )
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Point, Rectangle};

    use super::{ManagedOutputClips, WindowVisualGeometry, managed_output_clips};
    use crate::layout::LayoutRect;

    #[test]
    fn one_geometry_applies_csd_offset_once_for_scene_hit_capture_and_snapshot() {
        let outer = LayoutRect::new((96, 92), (328, 246));
        let content = LayoutRect::new((110, 120), (300, 200));
        // the committed XDG geometry begins 10 by 20 logical pixels inside the
        // root surface, so the root is submitted at 100,100
        let geometry = WindowVisualGeometry::new(outer, content, Point::from((100, 100)));

        assert_eq!(
            geometry.outer_rectangle(),
            Rectangle::<i32, Logical>::new((96, 92).into(), (328, 246).into())
        );
        assert_eq!(
            geometry.content_rectangle(),
            Rectangle::<i32, Logical>::new((110, 120).into(), (300, 200).into())
        );
        assert_eq!(
            geometry.popup_projection(
                Point::from((35, 40)),
                Rectangle::new((5, 7).into(), (80, 60).into())
            ),
            super::PopupVisualProjection {
                surface_location: Point::from((140, 153)),
                visibility: Rectangle::new((145, 160).into(), (80, 60).into()),
            }
        );

        let capture = geometry.capture_projection();
        assert_eq!(capture.logical_size, (300, 200).into());
        assert_eq!(capture.surface_location, Point::from((-10, -20)));
        assert_eq!(capture.cursor_offset, Point::from((-110.0, -120.0)));

        // re-applying the committed geometry offset would incorrectly place
        // the content at 120,140; every consumer instead sees 110,120
        let committed_origin = Point::<i32, Logical>::from((10, 20));
        assert_eq!(
            geometry.surface_location() + committed_origin,
            content.location.into()
        );
    }

    #[test]
    fn translation_moves_content_border_root_and_popup_anchor_once() {
        let geometry = WindowVisualGeometry::new(
            LayoutRect::new((96, 92), (328, 246)),
            LayoutRect::new((110, 120), (300, 200)),
            Point::from((100, 100)),
        )
        .translated(Point::from((75, -25)));

        assert_eq!(geometry.outer().location, (171, 67));
        assert_eq!(geometry.content().location, (185, 95));
        assert_eq!(geometry.surface_location(), Point::from((175, 75)));
        assert_eq!(
            geometry
                .popup_projection(
                    Point::from((35, 40)),
                    Rectangle::new((5, 7).into(), (80, 60).into())
                )
                .surface_location,
            Point::from((215, 128))
        );
    }

    #[test]
    fn movement_clip_is_display_only_while_workspace_clip_owns_both_paths() {
        let owner = LayoutRect::new((1920, 0), (2560, 1440));
        assert_eq!(
            managed_output_clips(None, false, Some(owner)),
            ManagedOutputClips {
                presentation: None,
                snapshot: None,
            }
        );
        assert_eq!(
            managed_output_clips(None, true, Some(owner)),
            ManagedOutputClips {
                presentation: Some(Rectangle::new(owner.location.into(), owner.size.into())),
                snapshot: None,
            }
        );
        let transition_clip = Rectangle::new((0, 0).into(), (1920, 1080).into());
        assert_eq!(
            managed_output_clips(Some(transition_clip), true, None),
            ManagedOutputClips {
                presentation: Some(transition_clip),
                snapshot: Some(transition_clip),
            }
        );
    }
}
