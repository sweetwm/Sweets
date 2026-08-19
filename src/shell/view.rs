use smithay::{
    backend::renderer::Color32F,
    backend::renderer::utils::with_renderer_surface_state,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
    wayland::shell::xdg::ToplevelSurface,
    xwayland::X11Surface,
};

use crate::{
    desktop::{SizeHintFloatingReason, ViewId},
    layout::LayoutRect,
    shell::hit_test::{SceneBorder, SceneDamage},
};

use super::{
    OpeningDecision,
    appearance::{AppearanceDecision, PresentedAppearance},
    visual::{ViewBlurParameters, ViewVisual},
};

mod backend;
mod fence;
mod geometry;
mod x11;
mod xdg;

use backend::ViewBackend;
pub(crate) use backend::ViewKind;
pub(in crate::shell) use backend::{ViewConfiguration, ViewMetadata};
pub(in crate::shell) use fence::{
    CommitEvidence, ConfigureEmission, ConfigureFence, content_covers,
};
pub(in crate::shell) use geometry::committed_surface_geometry;
use x11::X11View;
pub(in crate::shell) use x11::configure_x11_surface;
use xdg::XdgView;

pub(super) struct View {
    id: ViewId,
    root_surface: WlSurface,
    backend: ViewBackend,
    committed_geometry: Option<Rectangle<i32, Logical>>,
    presented_target: Option<(LayoutRect, LayoutRect)>,
    presented_output_name: Option<String>,
    presented_output_exclusive: bool,
    presented_appearance: Option<PresentedAppearance>,
    pub(super) pointer_position: Option<super::pointer::NormalizedPointerPosition>,
    mapped_once: bool,
    pub(super) pending_open_fade: bool,
    pub(super) pending_restore_fade: bool,
    pub(super) pending_restore_barrier: Option<smithay::wayland::compositor::Barrier>,
    opening: Option<OpeningDecision>,
    appearance: AppearanceDecision,
    size_hint_floating_reason: Option<SizeHintFloatingReason>,
    visual: ViewVisual,
    pub(super) movement: Option<super::movement::WindowMovement>,
    pub(super) resize: Option<super::resize::WindowResize>,
    pub(super) open_fade: Option<super::open_fade::WindowOpenFade>,
    content_revision: u64,
}

impl View {
    pub(super) fn new_xdg(id: ViewId, surface: ToplevelSurface) -> Self {
        let root_surface = surface.wl_surface().clone();
        Self {
            id,
            root_surface,
            backend: ViewBackend::Xdg(XdgView::new(surface)),
            committed_geometry: None,
            presented_target: None,
            presented_output_name: None,
            presented_output_exclusive: false,
            presented_appearance: None,
            pointer_position: None,
            mapped_once: false,
            pending_open_fade: false,
            pending_restore_fade: false,
            pending_restore_barrier: None,
            opening: None,
            appearance: AppearanceDecision::default(),
            size_hint_floating_reason: None,
            visual: ViewVisual::new(),
            movement: None,
            resize: None,
            open_fade: None,
            content_revision: 0,
        }
    }

    pub(super) fn new_x11(
        id: ViewId,
        surface: X11Surface,
        root_surface: WlSurface,
        coordinates: super::x11::X11CoordinateSpace,
        opening: OpeningDecision,
        appearance: AppearanceDecision,
    ) -> Self {
        Self {
            id,
            root_surface,
            backend: ViewBackend::X11(Box::new(X11View::new(surface, coordinates))),
            committed_geometry: None,
            presented_target: None,
            presented_output_name: None,
            presented_output_exclusive: false,
            presented_appearance: None,
            pointer_position: None,
            mapped_once: false,
            pending_open_fade: false,
            pending_restore_fade: false,
            pending_restore_barrier: None,
            opening: Some(opening),
            appearance,
            size_hint_floating_reason: None,
            visual: ViewVisual::new(),
            movement: None,
            resize: None,
            open_fade: None,
            content_revision: 0,
        }
    }

    pub(super) fn set_x11_coordinates(&mut self, coordinates: super::x11::X11CoordinateSpace) {
        self.backend.set_x11_coordinates(coordinates);
    }

    pub(super) fn xdg_parent_surface(surface: &ToplevelSurface) -> Option<WlSurface> {
        XdgView::parent_for_surface(surface)
    }

    pub(super) fn id(&self) -> ViewId {
        self.id
    }

    pub(super) fn kind(&self) -> ViewKind {
        self.backend.kind()
    }

    pub(super) fn x11_window_id(&self) -> Option<u32> {
        self.backend.x11_window_id()
    }

    pub(super) fn x11_surface(&self) -> Option<X11Surface> {
        self.backend.x11_surface()
    }

    pub(super) fn is_x11(&self) -> bool {
        self.kind() == ViewKind::X11
    }

    pub(super) fn root_surface(&self) -> &WlSurface {
        &self.root_surface
    }

    pub(super) fn parent_surface(&self) -> Option<WlSurface> {
        self.backend.parent_surface()
    }

    pub(super) fn opening_identity(&self) -> Option<sweets_config::ViewIdentity> {
        self.backend.opening_identity()
    }

    pub(super) fn opening_size_hints(&self) -> crate::desktop::WindowSizeHints {
        self.backend.opening_size_hints()
    }

    pub(super) fn opening_decision(&self) -> Option<&OpeningDecision> {
        self.opening.as_ref()
    }

    pub(super) fn set_opening_decision(&mut self, opening: OpeningDecision) {
        if self.opening.is_none() {
            self.opening = Some(opening);
        }
    }

    pub(super) fn set_appearance_decision(&mut self, appearance: AppearanceDecision) {
        self.appearance = appearance;
        if let Some(presented) = &mut self.presented_appearance {
            presented.replace_decision(appearance);
        }
    }

    pub(super) fn appearance_decision(&self) -> AppearanceDecision {
        self.appearance
    }

    pub(super) fn set_size_hint_floating_reason(&mut self, reason: SizeHintFloatingReason) {
        self.size_hint_floating_reason.get_or_insert(reason);
    }

    pub(super) fn is_dialog_like_for_pointer_focus(&self) -> bool {
        self.size_hint_floating_reason.is_some()
            || self.opening.as_ref().is_some_and(|opening| {
                opening.identity().is_dialog() || opening.identity().is_transient()
            })
    }

    pub(super) fn opening_app_id(&self) -> Option<&str> {
        self.opening
            .as_ref()
            .and_then(|opening| opening.identity().app_id())
    }

    pub(super) fn state_label(&self, mapped: bool) -> &'static str {
        if mapped { "mapped" } else { "unmapped" }
    }

    pub(super) fn record_map(&mut self) -> super::ToplevelMapKind {
        if self.mapped_once {
            super::ToplevelMapKind::Remap
        } else {
            self.mapped_once = true;
            super::ToplevelMapKind::Initial
        }
    }

    pub(super) fn commit(
        &mut self,
        initial_target: Option<LayoutRect>,
        active: bool,
        maximized: bool,
        fullscreen: bool,
    ) -> bool {
        self.backend.ensure_initial_configure(ViewConfiguration {
            target: initial_target,
            active,
            maximized,
            fullscreen,
            resizing: false,
            minimized: false,
            stacking: crate::desktop::StackingClass::Normal,
            urgent: false,
        });

        let mapped =
            with_renderer_surface_state(self.root_surface(), |state| state.buffer().is_some())
                .unwrap_or(false);
        if mapped {
            self.backend.committed();
            self.content_revision = self.content_revision.saturating_add(1);
        }
        self.committed_geometry =
            mapped.then(|| self.backend.committed_window_geometry(&self.root_surface));
        mapped
    }

    pub(super) fn sync_configure(
        &mut self,
        configuration: ViewConfiguration,
        x11_protocol_target: Option<LayoutRect>,
    ) -> Option<ConfigureEmission> {
        self.backend
            .sync_configure(configuration, x11_protocol_target)
    }

    pub(super) fn flush_deferred_x11_configure(&mut self) -> Option<ConfigureEmission> {
        self.backend.flush_deferred_x11_configure()
    }

    pub(super) fn surface_location(&self, target: LayoutRect) -> Point<i32, Logical> {
        let geometry_location = self
            .committed_geometry
            .map(|geometry| geometry.loc)
            .unwrap_or_default();
        Point::from(target.location) - geometry_location
    }

    pub(super) fn committed_logical_rect(&self, target: LayoutRect) -> Option<LayoutRect> {
        let committed = self.committed_geometry?;
        Some(LayoutRect::new(
            target.location,
            (
                committed.size.w.max(0).min(target.size.0.max(0)),
                committed.size.h.max(0).min(target.size.1.max(0)),
            ),
        ))
    }

    pub(super) fn committed_outer_rect(
        &self,
        outer: LayoutRect,
        content: LayoutRect,
    ) -> Option<LayoutRect> {
        let committed = self.committed_logical_rect(content)?;
        let horizontal = content.location.0.saturating_sub(outer.location.0);
        let vertical = content.location.1.saturating_sub(outer.location.1);
        Some(LayoutRect::new(
            outer.location,
            (
                committed
                    .size
                    .0
                    .saturating_add(horizontal.saturating_mul(2))
                    .min(outer.size.0),
                committed
                    .size
                    .1
                    .saturating_add(vertical.saturating_mul(2))
                    .min(outer.size.1),
            ),
        ))
    }

    pub(super) fn committed_size(&self) -> Option<(i32, i32)> {
        self.committed_geometry
            .map(|geometry| (geometry.size.w, geometry.size.h))
    }

    /// Size carried by the last configure this view actually sent, which the
    /// held presentation deliberately does not track.
    pub(super) fn configured_content_size(&self) -> Option<(i32, i32)> {
        self.backend.configured_content_size()
    }

    pub(super) const fn content_revision(&self) -> u64 {
        self.content_revision
    }

    /// Evidence from the commit Smithay has already applied. Unlike
    /// [`Self::pending_commit_evidence`] this cannot be invalidated by another
    /// blocker holding the same commit, so it is the only proof that the
    /// renderer may sample the client's new content.
    pub(super) fn applied_commit_evidence(&self) -> Option<CommitEvidence> {
        self.backend.applied_commit_evidence(self.committed_size())
    }

    pub(super) fn pending_commit_evidence(&self) -> Option<CommitEvidence> {
        self.backend.pending_commit_evidence(
            self.backend
                .pending_window_size(&self.root_surface)
                .or_else(|| self.committed_size()),
        )
    }

    pub(super) fn presented_target(&self) -> Option<(LayoutRect, LayoutRect)> {
        self.presented_target
    }

    pub(super) fn presented_output_name(&self) -> Option<&str> {
        self.presented_output_name.as_deref()
    }

    pub(super) const fn presented_output_exclusive(&self) -> bool {
        self.presented_output_exclusive
    }

    pub(super) fn set_presented_target(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        output_name: String,
        output_exclusive: bool,
        appearance: PresentedAppearance,
    ) {
        self.presented_target = Some((outer, content));
        self.presented_output_name = Some(output_name);
        self.presented_output_exclusive = output_exclusive;
        self.presented_appearance = Some(appearance);
    }

    pub(super) fn presented_appearance(&self) -> Option<PresentedAppearance> {
        self.presented_appearance
    }

    pub(super) fn replace_presented_blur(
        &mut self,
        blur: sweets_config::BlurConfig,
        blur_epoch: u64,
    ) {
        if let Some(presented) = &mut self.presented_appearance {
            presented.replace_blur(blur, blur_epoch);
        }
    }

    pub(super) fn clear_presented_target(&mut self) {
        self.presented_target = None;
        self.presented_output_name = None;
        self.presented_output_exclusive = false;
        self.presented_appearance = None;
    }

    pub(super) fn send_close(&self) {
        self.backend.send_close();
    }

    pub(super) fn send_configure(&self) {
        self.backend.send_configure();
    }

    pub(super) fn resend_configure(&self) -> Option<ConfigureEmission> {
        self.backend.resend_configure()
    }

    pub(super) fn set_server_side_decoration(&self, configure: bool) {
        self.backend.set_server_side_decoration(configure);
    }

    pub(super) fn border_elements(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        color: Color32F,
        output_name: &str,
        radius: sweets_config::CornerRadius,
    ) -> Vec<SceneBorder> {
        self.visual
            .elements(outer, content, color, output_name, radius)
    }

    pub(super) fn rounding_damage(
        &mut self,
        radius: sweets_config::CornerRadius,
        geometry: LayoutRect,
        output_name: &str,
        special: bool,
    ) -> Option<SceneDamage> {
        self.visual
            .rounding_damage(radius, geometry, output_name, special)
    }

    pub(super) fn blur_element(
        &mut self,
        geometry: LayoutRect,
        parameters: ViewBlurParameters,
        output_name: &str,
        special: bool,
    ) -> crate::shell::SceneBlur {
        self.visual
            .blur_element(geometry, parameters, output_name, special)
    }

    pub(super) fn disable_blur(&mut self) {
        self.visual.disable_blur();
    }

    pub(super) fn metadata(&self) -> ViewMetadata {
        self.backend.metadata()
    }
}
