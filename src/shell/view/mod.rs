use std::time::{Duration, Instant};

use smithay::{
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
    appearance::AppearanceDecision,
    appearance::border::{BorderFade, BorderFill},
    appearance::opacity::OpacityFade,
    appearance::visual::{ViewBlurParameters, ViewVisual},
};

mod backend;
mod fence;
mod geometry;
mod icon;
mod x11;
mod xdg;

use backend::ViewBackend;
pub(crate) use backend::ViewKind;
pub(in crate::shell) use backend::{ViewConfiguration, ViewMetadata};
pub(in crate::shell) use fence::{
    CommitEvidence, ConfigureEmission, ConfigureFence, content_covers,
};
pub(in crate::shell) use geometry::committed_surface_geometry;
pub(crate) use icon::{IconAdmission, IconBudget, ViewIcon, ViewIconBuffer, ViewIconPixels};
use x11::X11View;
pub(in crate::shell) use x11::configure_x11_surface;
use xdg::XdgView;

pub(super) struct View {
    id: ViewId,
    root_surface: WlSurface,
    backend: ViewBackend,
    committed_geometry: Option<Rectangle<i32, Logical>>,
    pub(super) pointer_position: Option<super::pointer::NormalizedPointerPosition>,
    mapped_once: bool,
    // Late pre-map configures use the ordinary transaction fence at first map.
    opening_configure: Option<ConfigureFence>,
    pub(super) pending_launch: Option<super::LaunchContribution>,
    pub(super) x11_opening_activation: Option<super::X11OpeningActivation>,
    close_protected_until: Option<Instant>,
    pub(super) pending_open_fade: bool,
    pub(super) pending_restore_fade: bool,
    pub(super) pending_restore_barrier: Option<smithay::wayland::compositor::Barrier>,
    opening: Option<OpeningDecision>,
    appearance_identity: Option<sweets_config::ViewIdentity>,
    appearance: AppearanceDecision,
    size_hint_floating_reason: Option<SizeHintFloatingReason>,
    visual: ViewVisual,
    pub(super) border_fade: BorderFade,
    pub(super) shadow_fade: BorderFade,
    pub(super) opacity_fade: OpacityFade,
    pub(super) opacity_override: bool,
    pub(super) motion: Option<super::transition::motion::GeometryMotion>,
    pub(super) open: Option<super::transition::open::OpeningPresentation>,
    content_revision: u64,
    pub(super) unresponsive: bool,
    pub(super) keep_awake: bool,
    pub(super) spawn_origin: Option<crate::desktop::WorkspaceRef>,
}

impl View {
    pub(super) fn new_xdg(id: ViewId, surface: ToplevelSurface) -> Self {
        let root_surface = surface.wl_surface().clone();
        Self {
            id,
            root_surface,
            backend: ViewBackend::Xdg(Box::new(XdgView::new(surface))),
            committed_geometry: None,
            pointer_position: None,
            mapped_once: false,
            opening_configure: None,
            pending_launch: None,
            x11_opening_activation: None,
            close_protected_until: None,
            pending_open_fade: false,
            pending_restore_fade: false,
            pending_restore_barrier: None,
            opening: None,
            appearance_identity: None,
            appearance: AppearanceDecision::default(),
            size_hint_floating_reason: None,
            visual: ViewVisual::new(),
            border_fade: BorderFade::default(),
            shadow_fade: BorderFade::default(),
            opacity_fade: OpacityFade::default(),
            opacity_override: false,
            motion: None,
            open: None,
            content_revision: 0,
            unresponsive: false,
            keep_awake: false,
            spawn_origin: None,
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
            pointer_position: None,
            mapped_once: false,
            opening_configure: None,
            pending_launch: None,
            x11_opening_activation: None,
            close_protected_until: None,
            pending_open_fade: false,
            pending_restore_fade: false,
            pending_restore_barrier: None,
            appearance_identity: Some(opening.identity().clone()),
            opening: Some(opening),
            appearance,
            size_hint_floating_reason: None,
            visual: ViewVisual::new(),
            border_fade: BorderFade::default(),
            shadow_fade: BorderFade::default(),
            opacity_fade: OpacityFade::default(),
            opacity_override: false,
            motion: None,
            open: None,
            content_revision: 0,
            unresponsive: false,
            keep_awake: false,
            spawn_origin: None,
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

    pub(super) fn set_x11_icon(&mut self, icon: Option<icon::ViewIcon>) {
        self.backend.set_x11_icon(icon);
    }

    pub(super) fn x11_surface(&self) -> Option<X11Surface> {
        self.backend.x11_surface()
    }

    pub(super) fn xdg_toplevel(&self) -> Option<&ToplevelSurface> {
        self.backend.xdg_toplevel()
    }

    pub(super) fn set_xdg_suspended(&mut self, suspended: bool) {
        if let ViewBackend::Xdg(view) = &mut self.backend {
            view.set_suspended(suspended);
        }
    }

    pub(super) fn is_x11(&self) -> bool {
        self.kind() == ViewKind::X11
    }

    /// this view is told it is fullscreen while the desktop leaves it in
    /// its slot. Only the state sent to the client changes
    pub(super) fn windowed_fullscreen(&self) -> bool {
        self.backend.windowed_fullscreen()
    }

    pub(super) fn set_windowed_fullscreen(&mut self, windowed: bool) -> bool {
        self.backend.set_windowed_fullscreen(windowed)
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

    /// where this view has ever been mapped, which a remap does not undo
    pub(super) fn has_mapped(&self) -> bool {
        self.mapped_once
    }

    pub(super) fn opening_decision(&self) -> Option<&OpeningDecision> {
        self.opening.as_ref()
    }

    pub(super) fn opening_decision_mut(&mut self) -> Option<&mut OpeningDecision> {
        self.opening.as_mut()
    }

    pub(super) fn set_opening_decision(&mut self, opening: OpeningDecision) {
        if self.opening.is_none() {
            self.backend.apply_opening_decoration(
                opening
                    .policy()
                    .decorations()
                    .unwrap_or(sweets_config::DecorationPreference::Server),
            );
            self.opening = Some(opening);
        }
    }

    pub(super) fn set_appearance_decision(&mut self, appearance: AppearanceDecision) {
        self.appearance = appearance;
    }

    pub(super) fn appearance_identity(&self) -> Option<&sweets_config::ViewIdentity> {
        self.appearance_identity.as_ref()
    }

    /// accept metadata sent after the empty configure handshake, until the
    /// first buffer maps. Reloads and remaps continue using that same identity
    pub(super) fn tearing_rule(&self, rules: &[sweets_config::WindowRule]) -> Option<bool> {
        self.appearance_identity()
            .and_then(|identity| sweets_config::resolve_tearing(rules, identity))
    }

    pub(super) fn refresh_initial_appearance_identity(
        &mut self,
    ) -> Option<&sweets_config::ViewIdentity> {
        if self.has_mapped() || self.is_x11() {
            return None;
        }
        let opening = self.opening.as_ref()?.identity();
        let metadata = self.metadata();
        self.appearance_identity = Some(
            sweets_config::ViewIdentity::xdg(
                metadata.app_id,
                metadata.title,
                opening.is_dialog(),
                opening.is_transient(),
            )
            .with_at_startup(opening.is_at_startup())
            .with_sandbox(opening.sandbox().clone()),
        );
        self.appearance_identity.as_ref()
    }

    pub(super) fn appearance_decision(&self) -> AppearanceDecision {
        self.appearance
    }

    pub(super) fn set_size_hint_floating_reason(&mut self, reason: SizeHintFloatingReason) {
        self.size_hint_floating_reason.get_or_insert(reason);
    }

    pub(super) fn take_size_hint_floating_reason(&mut self) -> Option<SizeHintFloatingReason> {
        self.size_hint_floating_reason.take()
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
            self.close_protected_until = self
                .opening
                .as_ref()
                .and_then(|decision| decision.policy().close_protection_ms())
                .filter(|millis| *millis > 0)
                .and_then(|millis| {
                    Instant::now().checked_add(Duration::from_millis(millis.into()))
                });
            super::ToplevelMapKind::Initial
        }
    }

    pub(super) fn close_protection_remaining(&self, now: Instant) -> Option<Duration> {
        self.close_protected_until
            .and_then(|deadline| deadline.checked_duration_since(now))
            .filter(|remaining| !remaining.is_zero())
    }

    pub(super) fn commit(
        &mut self,
        was_mapped: bool,
        initial_target: Option<LayoutRect>,
        active: bool,
        maximized: bool,
        fullscreen: bool,
    ) -> bool {
        let mapped =
            with_renderer_surface_state(self.root_surface(), |state| state.buffer().is_some())
                .unwrap_or(false);
        if self.is_x11() || (!was_mapped && !mapped) {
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
        }

        self.backend.refresh_icon();
        if mapped {
            self.backend.committed();
            self.mark_content_changed();
        }
        self.committed_geometry =
            mapped.then(|| self.backend.committed_window_geometry(&self.root_surface));
        if (!mapped && self.has_mapped())
            || self.opening_configure.is_some_and(|fence| {
                self.applied_commit_evidence()
                    .is_some_and(|evidence| fence.is_ready(evidence))
            })
        {
            self.opening_configure = None;
        }
        mapped
    }

    pub(super) fn opening_configure_pending(&self) -> bool {
        self.opening_configure.is_some()
    }

    pub(super) fn take_opening_configure(&mut self) -> Option<ConfigureFence> {
        self.opening_configure.take()
    }

    pub(super) fn sync_configure(
        &mut self,
        configuration: ViewConfiguration,
        x11_protocol_target: Option<LayoutRect>,
    ) -> Option<ConfigureEmission> {
        let emission = self
            .backend
            .sync_configure(configuration, x11_protocol_target)?;
        if !self.has_mapped()
            && let Some(target) = configuration.target
        {
            self.opening_configure = Some(emission.fence(target.size));
        }
        Some(emission)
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

    /// size carried by the last configure this view actually sent, which the
    /// held presentation deliberately does not track
    pub(super) fn configured_content_size(&self) -> Option<(i32, i32)> {
        self.backend.configured_content_size()
    }

    pub(super) const fn content_revision(&self) -> u64 {
        self.content_revision
    }

    /// desynchronized children can repaint without another root commit
    pub(super) fn mark_content_changed(&mut self) {
        self.content_revision = self.content_revision.saturating_add(1);
    }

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

    pub(super) fn send_close(&self) {
        self.backend.send_close();
    }

    pub(super) fn send_configure(&self) {
        self.backend.send_configure();
    }

    pub(super) fn resend_configure(&self) -> Option<ConfigureEmission> {
        self.backend.resend_configure()
    }

    pub(super) fn set_decoration_preference(
        &self,
        configure: bool,
    ) -> sweets_config::DecorationPreference {
        let preference = self
            .opening
            .as_ref()
            .and_then(|decision| decision.policy().decorations())
            .unwrap_or(sweets_config::DecorationPreference::Server);
        self.backend
            .set_decoration_preference(preference, configure);
        preference
    }

    pub(super) fn border_elements(
        &mut self,
        outer: LayoutRect,
        content: LayoutRect,
        fill: BorderFill,
        output_name: &str,
        radius: sweets_config::CornerRadius,
    ) -> Vec<SceneBorder> {
        self.visual
            .elements(outer, content, fill, output_name, radius)
    }

    pub(super) fn dim_element(
        &mut self,
        content: LayoutRect,
        dim: super::appearance::opacity::DrawnDim,
        output_name: &str,
        radius: sweets_config::CornerRadius,
        special: bool,
    ) -> Option<SceneBorder> {
        self.visual
            .dim_element(content, dim, output_name, radius, special)
    }

    pub(super) fn shadow_element(
        &mut self,
        geometry: Option<crate::shell::appearance::shadow::ShadowGeometry>,
        power: u8,
        fill: BorderFill,
        output_name: &str,
        special: bool,
    ) -> Option<SceneBorder> {
        self.visual
            .shadow_element(geometry, power, fill, output_name, special)
    }

    /// the opaque rectangle that replaces this view in a blocked capture
    pub(super) fn block_out_element(
        &mut self,
        outer: LayoutRect,
        output_name: &str,
        exclusive_output: bool,
        special: bool,
    ) -> SceneBorder {
        self.visual
            .block_out_element(outer, output_name, exclusive_output, special)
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
