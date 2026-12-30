use std::time::Instant;

use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Rectangle},
    wayland::compositor::Barrier,
    xwayland::X11Surface,
};
use sweets_config::{RecentWindowsFilter, RecentWindowsSelection};
use tracing::{debug, info};

use crate::{
    desktop::{
        ColumnCenter, ColumnMove, ColumnSide, ColumnSizing, CycleDirection, DesktopState,
        Direction, LayoutResetScope, OutputDescriptor, ResizeAxis, ResizeDirection, RevealIntent,
        ViewId, WorkspaceId,
    },
    layout::LayoutRect,
    tracked::Tracked,
};

pub(crate) mod appearance;
mod audit;
mod capture;
mod config;
mod configure;
mod dialog;
mod dim_around;
mod floating;
mod fullscreen;
pub(crate) mod tabs;
pub(crate) use fullscreen::WindowedFullscreen;
mod grab;
mod hit_test;
mod idle;
mod image;
mod insert_hint;
mod layer;
mod lifecycle;
mod matching;
mod opening;
mod output;
pub(crate) mod overview;
mod owner;
pub(crate) mod text;
pub(crate) use matching::WindowMatch;
mod pointer;
mod projection;
pub(crate) use projection::{ProjectionRole, SceneProjectedRun};
mod popup;
mod relayout;
pub(crate) mod remembered_geometry;
mod render_unfocused;
mod scratchpad;
mod spawn_origin;
mod stacking;
mod switcher;
mod transaction;
mod transition;
mod view;
mod x11;

pub(crate) use appearance::border::BorderFill;
pub(crate) use capture::ViewCaptureScene;
pub(crate) use config::LayoutConfigUpdate;
pub(crate) use dim_around::{DimAroundFills, DimAroundRequest, SceneDimAround};
pub(crate) use grab::{WindowGrabSource, WindowGrabStart};
pub(crate) use hit_test::{
    PointerTarget, SceneBlur, SceneBlurAlphaMask, SceneBlurAlphaSource, SceneBorder,
    SceneCloseFade, SceneElement, SceneFillKind, SceneMemory, SceneOpenFade, SceneOverlay,
    SceneProtocolBlur, SceneResize, SceneRounding, SceneSolid, SceneSurface, SceneViewImage,
    SurfaceDamagePolicy, SurfaceOutputAssignment,
};
pub(crate) use image::ImageId;
pub(crate) use transition::resize::FrozenResizeContent;

pub(crate) struct WindowGrabFinish {
    pub(crate) focus: Option<KeyboardFocusChange>,
    pub(crate) topology_changed: bool,
}

pub(crate) struct WorkspaceActionOutcome {
    pub(crate) focus: Option<KeyboardFocusChange>,
    pub(crate) switched: bool,
}

#[derive(Clone, Copy, Debug)]
enum WorkspaceMove {
    Window,
    Column,
}

pub(crate) struct DirectionalFocusOutcome {
    pub(crate) focus: Option<KeyboardFocusChange>,
    pub(crate) moved: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CloseOutcome {
    Sent(ViewId),
    Protected(ViewId),
    NoWindow,
    Locked,
}

/// whether activating a window may end another window's fullscreen or
/// maximize on its workspace
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CoverPolicy {
    /// only the user's own choice of window may do this
    Exit,
    Keep,
}

use appearance::AppearanceRuleSet;
pub(crate) use layer::{
    LayerAnimationRefusal, LayerAppearanceUpdate, LayerScene, LayerScenePart, LayerShellSnapshot,
};
pub(crate) use lifecycle::{MappedToplevel, ToplevelMapKind};
pub(crate) use opening::{ClientStateRequest, OpeningRuleSnapshot};
use opening::{OpeningDecision, OpeningRuleSet};
use popup::Popup;
pub(crate) use popup::PopupConstraint;
use relayout::LayoutRepositionPolicy;
pub(crate) use spawn_origin::LaunchContribution;
pub(crate) use transaction::{
    ResizeCommitAction, ResizeTransactionTimerUpdate, has_pending_buffer_removal,
};
use view::View;
pub(crate) use view::{
    IconAdmission, IconBudget, ViewIcon, ViewIconBuffer, ViewIconPixels, ViewKind,
};
pub(crate) use x11::{X11OpeningActivation, X11WindowId};

#[derive(Clone, Debug)]
pub(crate) struct ToplevelSnapshot {
    pub(crate) id: crate::desktop::ViewId,
    pub(crate) parent: Option<crate::desktop::ViewId>,
    pub(crate) surface: WlSurface,
    pub(crate) kind: ViewKind,
    pub(crate) title: Option<String>,
    pub(crate) app_id: Option<String>,
    pub(crate) class: Option<String>,
    pub(crate) instance: Option<String>,
    pub(crate) sandbox: sweets_config::SandboxIdentity,
    pub(crate) icon: Option<ViewIcon>,
    pub(crate) active: bool,
    pub(crate) focus_recency: Option<u64>,
    pub(crate) maximized: bool,
    pub(crate) minimized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) windowed_fullscreen: bool,
    pub(crate) floating: bool,
    pub(crate) pinned: bool,
    pub(crate) urgent: bool,
    pub(crate) unresponsive: bool,
    pub(crate) idle_inhibit: bool,
    /// the temporary user choice, independent of current visibility and other inhibitors
    pub(crate) keep_awake: bool,
    pub(crate) workspace: crate::desktop::WorkspaceRef,
    pub(crate) special_name: Option<sweets_config::SpecialName>,
    pub(crate) scratchpad_name: Option<sweets_config::ScratchpadName>,
    pub(crate) output_name: Option<String>,
    pub(crate) target: Option<LayoutRect>,
}

/// one mapped window's state kept outside the desktop
pub(crate) struct ViewDetails {
    pub(crate) id: ViewId,
    pub(crate) title: Option<String>,
    pub(crate) app_id: Option<String>,
    pub(crate) class: Option<String>,
    pub(crate) instance: Option<String>,
    pub(crate) icon: Option<ViewIcon>,
    pub(crate) windowed_fullscreen: bool,
    pub(crate) unresponsive: bool,
    pub(crate) keep_awake: bool,
}

pub(crate) struct ShellState {
    desktop: Tracked<DesktopState>,
    views: Vec<View>,
    popups: Vec<Popup>,
    delivered_focus: Option<WlSurface>,
    floating_resize: Option<FloatingResize>,
    tiled_resize: Option<crate::desktop::ViewId>,
    presentation: transaction::Presentation,
    pending_layout_reposition: LayoutRepositionPolicy,
    pending_x11: Vec<x11::PendingX11View>,
    unmanaged_x11: Vec<x11::UnmanagedX11>,
    unmanaged_focus: Vec<x11::X11WindowId>,
    x11_coordinates: x11::X11CoordinateSpace,
    border: sweets_config::BorderConfig,
    tab_visuals: tabs::TabVisuals,
    overview: sweets_config::OverviewConfig,
    overview_visuals: overview::OverviewVisuals,
    overview_numbers: overview::OverviewNumbers,
    overview_hints: overview::OverviewHints,
    overview_hint_rasters: overview::HintRasters,
    overview_scroll: overview::ScrollInput,
    overview_pointer: Option<smithay::utils::Point<f64, smithay::utils::Logical>>,
    overview_drag: Option<grab::overview::OverviewDrag>,
    overview_data_drag: bool,
    overview_edge: grab::overview::EdgeScroll,
    overview_scales: Vec<(String, f64)>,
    tab_text: tabs::text::TabTextCache,
    icon_theme: Option<String>,
    icon_theme_revision: u64,
    /// per-frame projection of live modern window capture sessions
    captured_views: Vec<crate::desktop::ViewId>,
    window: sweets_config::WindowConfig,
    blur: sweets_config::BlurConfig,
    blur_epoch: u64,
    shadow: sweets_config::ShadowConfig,
    animations: sweets_config::AnimationsConfig,
    gaming_mode: bool,
    special_dim: sweets_config::Rgba,
    special_blur: bool,
    special_blur_visual: hit_test::SpecialBlurVisual,
    dim_around: DimAroundFills,
    workspace_move_follow: bool,
    exit_cover_on_open: sweets_config::ExitCoverOnOpen,
    workspace_back_and_forth: bool,
    workspace_wrap: bool,
    workspace_skip_empty: bool,
    focus_cross_monitor: bool,
    move_cross_monitor: bool,
    drag_center_cursor: bool,
    drag_toggle_floating: bool,
    border_resize: sweets_config::BorderResize,
    insert_hint: insert_hint::InsertHint,
    opening_rules: OpeningRuleSet,
    remembered_geometry: remembered_geometry::RememberedGeometry,
    appearance_rules: AppearanceRuleSet,
    presentation_audit: audit::PresentationAudit,
    presentation_redraw: bool,
}

struct FloatingResize {
    view_id: crate::desktop::ViewId,
}

/// one presentation whose view is in the source scene and absent from the target, held from a
/// renderer-owned image until a barrier releases it
pub(super) struct OutgoingPresentation {
    overview_tile: Option<overview::OverviewDeparture>,
    view_id: crate::desktop::ViewId,
    output_name: String,
    kind: OutgoingKind,
    barrier: Option<Barrier>,
    source_rank: usize,
    special: bool,
    effects: Vec<SceneBlur>,
    tabs: Vec<SceneElement>,
    shadow: Option<SceneBorder>,
    dim_around: Option<DimAroundRequest>,
    fade: transition::visibility::WindowVisibilityFade,
    block_out: sweets_config::BlockOut,
    block_out_id: smithay::backend::renderer::element::Id,
}

/// which policy owns an outgoing presentation, and the state only it needs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OutgoingKind {
    Closing { held_focus: bool },
    Minimizing,
    VacatedSlot,
}

impl OutgoingKind {
    pub(super) const fn is_detached(self) -> bool {
        matches!(self, Self::Closing { .. } | Self::Minimizing)
    }

    pub(super) const fn is_closing(self) -> bool {
        matches!(self, Self::Closing { .. })
    }

    pub(super) const fn is_minimizing(self) -> bool {
        matches!(self, Self::Minimizing)
    }

    pub(super) const fn is_vacated_slot(self) -> bool {
        matches!(self, Self::VacatedSlot)
    }
}

impl Default for ShellState {
    fn default() -> Self {
        Self::new(&sweets_config::Config::default())
    }
}

impl ShellState {
    pub(crate) fn icon_theme(&self) -> Option<&str> {
        self.icon_theme.as_deref()
    }

    pub(crate) const fn icon_theme_revision(&self) -> u64 {
        self.icon_theme_revision
    }

    pub(crate) fn replace_icon_theme(&mut self, theme: Option<&str>) {
        self.icon_theme_revision = self.icon_theme_revision.wrapping_add(1);
        self.icon_theme = theme.map(str::to_owned);
    }

    pub(crate) fn new(config: &sweets_config::Config) -> Self {
        let border = *config.border();
        let mut desktop = DesktopState::new(
            config.layout().default_layout(),
            crate::layout::MasterRatio::new(config.layout().master_percent()),
            config.layout().master_position(),
            crate::layout::LayoutGaps::from_config(config.gaps()),
            crate::layout::LayoutBorder::from_config(&border),
            config.general().workspace_mode(),
        );
        desktop.replace_struts(crate::layout::LayoutEdges::from_config(
            config.layout().struts(),
        ));
        desktop.update_workspace_layouts(crate::desktop::WorkspaceLayoutUpdate {
            master_count: Some(crate::layout::MasterCount::from(
                config.layout().master_count(),
            )),
            scrolling: Some(config.scrolling()),
            overrides: Some(crate::desktop::WorkspaceOverrides::from_rules(
                config.workspace_rules(),
            )),
            ..Default::default()
        });
        desktop.replace_center_when_single_stack(config.layout().center_when_single_stack());
        desktop.replace_new_window(config.layout().new_window());
        desktop.replace_maximize_mode(config.layout().maximize());
        desktop.replace_reorder_ratio(config.layout().reorder_ratio());
        desktop.replace_floating_placement(config.layout().floating_placement());
        desktop.replace_floating_step(config.layout().floating_step());
        desktop.replace_gaps_step(config.layout().gaps_step());
        desktop.replace_snap(config.general().snap());
        desktop.replace_tabs(config.tabs());
        desktop.replace_focus_debounce(config.recent_windows().debounce());
        desktop
            .replace_focus_direction_only_overlap(config.general().focus_direction_only_overlap());
        desktop.replace_layout_cycle(config.layout().cycle());
        desktop.replace_layout_styles(crate::layout::LayoutStyleOverrides::from_config(
            config.layout_styles(),
        ));
        desktop.replace_workspace_count(config.general().workspace_count());
        desktop.replace_special_names(&config.special_names());
        desktop.replace_scratchpads(config.scratchpads());
        desktop.replace_special_config(config.special());
        desktop.set_workspace_rules(config.workspace_rules());
        Self {
            desktop: Tracked::new(desktop),
            views: Vec::new(),
            popups: Vec::new(),
            delivered_focus: None,
            floating_resize: None,
            tiled_resize: None,
            presentation: Default::default(),
            pending_layout_reposition: LayoutRepositionPolicy::Disabled,
            pending_x11: Vec::new(),
            unmanaged_x11: Vec::new(),
            unmanaged_focus: Vec::new(),
            x11_coordinates: Default::default(),
            border,
            overview: config.overview(),
            overview_visuals: overview::OverviewVisuals::default(),
            overview_numbers: Default::default(),
            overview_hints: Default::default(),
            overview_hint_rasters: Default::default(),
            overview_scroll: Default::default(),
            overview_pointer: None,
            overview_drag: None,
            overview_data_drag: false,
            overview_edge: Default::default(),
            overview_scales: Vec::new(),
            tab_visuals: Default::default(),
            tab_text: Default::default(),
            icon_theme: config.general().icon_theme().map(str::to_owned),
            icon_theme_revision: 0,
            captured_views: Vec::new(),
            window: config.window(),
            blur: config.blur(),
            blur_epoch: 0,
            shadow: config.shadow(),
            animations: config.animations(),
            gaming_mode: false,
            special_dim: config.special().dim(),
            special_blur: config.special().blur(),
            special_blur_visual: hit_test::SpecialBlurVisual::default(),
            dim_around: DimAroundFills::default(),
            workspace_move_follow: config.general().workspace_move_follow(),
            exit_cover_on_open: config.general().exit_cover_on_open(),
            workspace_back_and_forth: config.general().workspace_back_and_forth(),
            workspace_wrap: config.general().workspace_wrap(),
            workspace_skip_empty: config.general().workspace_skip_empty(),
            focus_cross_monitor: config.general().focus_cross_monitor(),
            move_cross_monitor: config.general().move_cross_monitor(),
            drag_center_cursor: config.general().drag_center_cursor(),
            drag_toggle_floating: config.general().drag_toggle_floating(),
            border_resize: config.general().border_resize(),
            insert_hint: insert_hint::InsertHint::new(config.general().insert_hint()),
            opening_rules: OpeningRuleSet::new(0, config.window_rules()),
            remembered_geometry: remembered_geometry::RememberedGeometry::default(),
            appearance_rules: AppearanceRuleSet::new(0, config.window(), config.window_rules()),
            presentation_audit: audit::PresentationAudit::default(),
            presentation_redraw: false,
        }
    }

    pub(crate) fn special_workspace_visible(&self) -> bool {
        self.desktop.special_workspace_visible()
    }

    pub(crate) fn special_workspace_active(&self) -> bool {
        self.desktop.special_workspace_active()
    }

    pub(crate) fn presented_special_output_name(&self) -> Option<&str> {
        self.presented_special_output().map(|(name, _)| name)
    }

    pub(crate) fn special_workspace_output_name(&self) -> Option<&str> {
        self.desktop.special_workspace_output_name()
    }

    pub(crate) fn special_workspaces(
        &self,
    ) -> Vec<(
        sweets_config::SpecialName,
        Option<&str>,
        Vec<crate::desktop::ViewId>,
    )> {
        self.desktop.special_workspaces()
    }

    /// applies the special workspace names the accepted configuration addresses
    pub(crate) fn replace_special_names(&mut self, names: &[sweets_config::SpecialName]) {
        self.desktop.replace_special_names(names);
    }

    pub(crate) fn replace_special_config(&mut self, config: sweets_config::SpecialConfig) {
        self.desktop.replace_special_config(config);
        self.special_dim = config.dim();
        self.special_blur = config.blur();
    }

    pub(crate) fn sync_output_topology(&mut self, outputs: Vec<OutputDescriptor>) {
        self.shift_presentation_with_outputs(&outputs);
        let coordinates = x11::X11CoordinateSpace::from_outputs(&outputs);
        if coordinates != self.x11_coordinates {
            self.x11_coordinates = coordinates;
            self.sync_unmanaged_x11_coordinates(coordinates);
            for view in &mut self.views {
                view.set_x11_coordinates(coordinates);
            }
        }
        self.desktop.sync_outputs(outputs);
        let desktop = &self.desktop;
        self.dim_around
            .retain_outputs(|name| desktop.output_bounds(name).is_some());
    }

    /// the accepted animation policy
    pub(crate) const fn animations(&self) -> sweets_config::AnimationsConfig {
        self.animations
    }

    /// captures the presentation an output-topology change is about to replace
    pub(crate) fn begin_output_sync(&mut self) {
        self.forget_overview_scroll();
        self.settle_overview_transition();
        self.capture_resize_presentation();
    }

    /// installs the work areas that close an output-topology change
    pub(crate) fn finish_output_sync(&mut self, work_areas: &[(String, LayoutRect)]) {
        self.desktop.set_output_work_areas(work_areas);
        self.rehome_views_from_departed_outputs();
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
    }

    /// applies the work areas the layer scene reports
    pub(crate) fn update_work_areas(&mut self, work_areas: &[(String, LayoutRect)]) -> bool {
        if !self.desktop.work_areas_change_usable_area(work_areas) {
            // the desktop still records the reported source, which is what a
            // later strut or output change re-derives its work area from
            self.desktop.set_output_work_areas(work_areas);
            return false;
        }
        self.capture_resize_presentation();
        self.desktop.set_output_work_areas(work_areas);
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn set_workspace_rules(&mut self, rules: &[sweets_config::WorkspaceRule]) {
        self.desktop.set_workspace_rules(rules);
    }

    /// applies the accepted configuration's workspace-to-output assignment
    pub(crate) fn replace_workspace_rules(
        &mut self,
        rules: &[sweets_config::WorkspaceRule],
    ) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.replace_workspace_rules(rules) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn focus_toplevel(&mut self, surface: &WlSurface) -> Option<KeyboardFocusChange> {
        self.focus_toplevel_revealing(surface, None)
    }

    /// focuses surface, scrolling its column into view when reveal asks
    pub(crate) fn focus_toplevel_revealing(
        &mut self,
        surface: &WlSurface,
        reveal: Option<RevealIntent>,
    ) -> Option<KeyboardFocusChange> {
        let view = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)?;
        if view.x11_surface().is_some_and(|surface| {
            !x11::X11FocusIntent::from_icccm(surface.input_model(), surface.window_type())
                .accepts_explicit_focus()
        }) {
            return self.deliver_keyboard_focus();
        }
        let id = view.id();
        // outgoing workspace content remains drawn during a slide, but cannot
        // receive focus. Reject it before a capture settles that slide
        if !self.desktop.is_mapped_on_visible_workspace(id) {
            return self.deliver_keyboard_focus();
        }
        if reveal == Some(RevealIntent::Policy) {
            let redirected = self.explicit_modal_focus_target(id);
            if redirected != id {
                return self
                    .activate_toplevel_by_id(redirected, CoverPolicy::Keep)
                    .1;
            }
        }
        let shared_slot = self.focus_can_change_presentation(id, reveal);
        if shared_slot {
            self.capture_resize_presentation();
        }
        self.clear_unmanaged_x11_focus();
        let focused = self.desktop.focus(id);
        let revealed = reveal.is_some_and(|intent| self.desktop.reveal_view_with(id, intent));
        if !focused && !revealed {
            if shared_slot {
                self.finish_resize_transactions();
            }
            return self.deliver_keyboard_focus();
        }

        if shared_slot {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        } else {
            self.sync_toplevel_configures();
        }
        self.deliver_keyboard_focus()
    }

    pub(crate) fn activate_toplevel_by_id(
        &mut self,
        id: ViewId,
        cover: CoverPolicy,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(surface) = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
            .map(|view| view.root_surface().clone())
        else {
            return (false, None);
        };
        self.activate_toplevel(&surface, cover)
    }

    pub(crate) fn focus_mapped_toplevel(
        &mut self,
        mapped: &MappedToplevel,
    ) -> Option<KeyboardFocusChange> {
        if mapped.keep_selection {
            self.deliver_keyboard_focus()
        } else {
            self.focus_toplevel_automatically(&mapped.surface)
        }
    }

    pub(crate) fn focus_toplevel_automatically(
        &mut self,
        surface: &WlSurface,
    ) -> Option<KeyboardFocusChange> {
        let candidate = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface);
        let focusable = candidate.is_some_and(|view| {
            self.desktop.auto_focus_on_map(view.id())
                && !self.desktop.hidden_special_contains(view.id())
                && !self.desktop.hidden_scratchpad_contains(view.id())
                && view.x11_surface().is_none_or(|surface| {
                    x11::X11FocusIntent::from_icccm(surface.input_model(), surface.window_type())
                        .accepts_automatic_focus()
                })
        });
        if focusable {
            // pointer entry scrolls only as far as `follow_min_visible` allows
            self.focus_toplevel_revealing(surface, Some(RevealIntent::PointerEntry))
        } else {
            self.deliver_keyboard_focus()
        }
    }

    pub(crate) fn activate_toplevel(
        &mut self,
        surface: &WlSurface,
        cover: CoverPolicy,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(requested) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, None);
        };
        if cover == CoverPolicy::Exit
            && self.desktop.hidden_scratchpad_contains(requested)
            && let Some(name) = self.desktop.scratchpad_name_for_view(requested)
        {
            let (outcome, _) = self.request_scratchpad(
                &name,
                sweets_config::ScratchpadAction::Show,
                Instant::now(),
                std::time::Duration::ZERO,
            );
            let target = self.explicit_modal_focus_target(requested);
            let focused = self.desktop.focus(target);
            let focus = self.deliver_keyboard_focus().or(outcome.focus);
            return (outcome.switched || focused, focus);
        }
        let id = self.explicit_modal_focus_target(requested);
        let Some(workspace) = self.desktop.workspace_for_view(id) else {
            return (false, None);
        };
        let was_minimized = self.desktop.is_minimized(id);
        let was_hidden = self.desktop.is_mapped(id)
            && (!self.desktop.is_visible(id) || !self.desktop.is_on_shown_workspace(id));
        let obscured_special = cover == CoverPolicy::Exit && self.desktop.special_obscures_view(id);
        let shared_slot = self.focus_can_change_presentation(id, Some(RevealIntent::Policy));
        if was_minimized || was_hidden || obscured_special || shared_slot {
            self.capture_resize_presentation();
        }
        let animate_restore = if was_minimized && self.minimize_animation_is_admitted(id) {
            self.mark_restore_fade(id)
        } else {
            if was_minimized {
                self.settle_minimize_transition(id);
            }
            false
        };
        let restored = self.desktop.set_minimized(id, false);
        let switched = if let Some(workspace) = workspace.numbered() {
            self.desktop.switch_workspace(workspace)
        } else {
            self.desktop.reveal_special_view(id)
        };
        let exited_special = cover == CoverPolicy::Exit && self.desktop.exit_special_over(id);
        if switched || exited_special {
            self.settle_window_close_fades();
        }
        // a covered window is hidden, so the capture above already holds the cover
        let uncovered = cover == CoverPolicy::Exit && self.desktop.exit_cover_over(id);
        let focused = self.desktop.focus(id);
        // activation is an explicit request, so it scrolls the window into view
        let revealed = self.desktop.reveal_view(id);
        if restored
            || uncovered
            || exited_special
            || (was_hidden && switched)
            || (shared_slot && (focused || revealed))
        {
            if restored && animate_restore {
                self.stage_minimize_transaction(id, true);
            } else {
                self.stage_resize_transaction();
            }
            self.sync_toplevel_configures();
        } else {
            if was_minimized || was_hidden || obscured_special || shared_slot {
                self.finish_resize_transactions();
            }
            if switched || focused {
                self.sync_toplevel_configures();
                self.reconfigure_popups_for_output();
            }
        }
        self.reveal_overview_selection();
        (true, self.deliver_keyboard_focus())
    }

    pub(crate) fn mark_toplevel_urgent(&mut self, surface: &WlSurface) -> (bool, bool) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, false);
        };
        (true, self.desktop.set_urgent(id))
    }

    pub(crate) fn set_view_urgent(&mut self, id: ViewId, urgent: bool) -> bool {
        let changed = self.desktop.set_urgent_state(id, urgent);
        if changed
            && self
                .views
                .iter()
                .any(|view| view.id() == id && view.is_x11())
        {
            self.sync_toplevel_configure(id);
        }
        changed
    }

    pub(crate) fn close_focused(&self) -> CloseOutcome {
        let Some(focused) = self.desktop.focused() else {
            return CloseOutcome::NoWindow;
        };
        self.close_toplevel_by_id(focused)
    }

    pub(crate) fn close_toplevel(&self, surface: &WlSurface) -> CloseOutcome {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface && self.desktop.is_mapped(view.id()))
            .map(View::id)
        else {
            return CloseOutcome::NoWindow;
        };
        self.close_toplevel_by_id(id)
    }

    pub(crate) fn close_toplevel_by_id(&self, id: ViewId) -> CloseOutcome {
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
        else {
            return CloseOutcome::NoWindow;
        };
        if let Some(remaining) = view.close_protection_remaining(Instant::now()) {
            debug!(
                ?id,
                remaining_ms = remaining.as_millis(),
                "refused protected polite close"
            );
            return CloseOutcome::Protected(id);
        }
        view.send_close();
        CloseOutcome::Sent(id)
    }

    pub(crate) fn request_quit_closes(
        &self,
        asked: &mut std::collections::HashSet<ViewId>,
        send: bool,
    ) -> (usize, Vec<u32>) {
        asked.retain(|id| self.desktop.is_mapped(*id));
        let mut x11 = Vec::new();
        let mut remaining = 0;
        for view in self
            .views
            .iter()
            .filter(|view| self.desktop.is_mapped(view.id()))
        {
            remaining += 1;
            // The parent owns its save dialogs.
            if send && self.desktop.mapped_parent(view.id()).is_none() && asked.insert(view.id()) {
                if let Some(surface) = view.x11_surface() {
                    x11.push(surface.window_id());
                } else {
                    view.send_close();
                }
            }
        }
        (remaining, x11)
    }

    pub(crate) fn toplevel_kind_label(&self, surface: &WlSurface) -> Option<&'static str> {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(|view| view.kind().label())
    }

    pub(crate) fn workspace_snapshots(&self) -> Vec<crate::desktop::WorkspaceSnapshot> {
        self.desktop.workspace_snapshots()
    }

    pub(crate) fn workspace_snapshot(
        &self,
        number: u8,
        output_name: Option<&str>,
    ) -> Result<Option<crate::desktop::WorkspaceSnapshot>, crate::desktop::WorkspaceSnapshotError>
    {
        self.desktop.workspace_snapshot(number, output_name)
    }

    pub(crate) fn mapped_view_id(&self, number: u64) -> Option<ViewId> {
        self.desktop.mapped_view_id(number)
    }

    pub(crate) fn workspace_enabled(&self, workspace: WorkspaceId) -> bool {
        self.desktop.workspace_enabled(workspace)
    }

    pub(crate) fn begin_strip_gesture(
        &mut self,
        output_name: &str,
    ) -> Option<crate::desktop::StripGesture> {
        self.settle_visual_presentation();
        self.desktop.begin_strip_gesture(output_name)
    }

    pub(crate) fn update_strip_gesture(
        &mut self,
        gesture: crate::desktop::StripGesture,
        displacement: f64,
    ) -> bool {
        self.desktop.update_strip_gesture(gesture, displacement)
    }

    pub(crate) fn cancel_strip_gesture(&mut self, gesture: crate::desktop::StripGesture) -> bool {
        self.desktop.cancel_strip_gesture(gesture)
    }

    pub(crate) fn step_strip(&mut self, direction: sweets_config::CycleDirection) -> bool {
        let Some(gesture) = self.desktop.plan_strip_step(direction) else {
            return false;
        };
        self.capture_resize_presentation();
        if !self.desktop.step_strip(gesture, direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    /// moves whenever the desktop may have changed
    pub(crate) fn desktop_revision(&self) -> u64 {
        self.desktop.revision()
    }

    /// the parts of `toplevel_snapshots` the desktop revision does not cover,
    /// for the same windows in the same order
    pub(crate) fn view_details(&self) -> impl Iterator<Item = ViewDetails> {
        self.views
            .iter()
            .filter(|view| self.desktop.is_mapped(view.id()))
            .map(|view| {
                let metadata = view.metadata();
                ViewDetails {
                    id: view.id(),
                    title: metadata.title,
                    app_id: metadata.app_id,
                    class: metadata.class,
                    instance: metadata.instance,
                    icon: metadata.icon,
                    windowed_fullscreen: view.windowed_fullscreen(),
                    unresponsive: view.unresponsive,
                    keep_awake: view.keep_awake,
                }
            })
    }

    pub(crate) fn toplevel_snapshots(&self) -> Vec<ToplevelSnapshot> {
        self.views
            .iter()
            .filter_map(|view| self.toplevel_snapshot_for(view))
            .collect()
    }

    pub(crate) fn group_membership(
        &self,
        id: crate::desktop::ViewId,
    ) -> Option<crate::desktop::GroupMembership> {
        self.desktop.group_membership(id)
    }

    pub(crate) fn group_memberships(
        &self,
    ) -> std::collections::HashMap<crate::desktop::ViewId, crate::desktop::GroupMembership> {
        self.desktop.group_memberships()
    }

    pub(crate) fn scrolling_position(
        &self,
        id: ViewId,
    ) -> Option<crate::desktop::ScrollingPosition> {
        self.desktop.scrolling_position(id)
    }

    pub(crate) fn scrolling_positions(
        &self,
    ) -> std::collections::HashMap<ViewId, crate::desktop::ScrollingPosition> {
        self.desktop.scrolling_positions()
    }

    /// this view can still take keyboard focus
    pub(crate) fn can_focus(&self, id: crate::desktop::ViewId) -> bool {
        self.desktop.can_focus(id)
    }

    /// replaces how long a focus must be held before it counts as recently used
    pub(crate) fn replace_focus_debounce(&mut self, debounce: std::time::Duration) -> bool {
        self.desktop.replace_focus_debounce(debounce)
    }

    /// records that the focused window received input of its own, which makes
    /// it recently used however briefly it has been focused
    pub(crate) fn record_focus_input(&mut self) {
        self.desktop.record_focus_input();
    }

    pub(crate) fn recent_window_entries(
        &self,
        selection: RecentWindowsSelection,
        limit: usize,
    ) -> Vec<crate::switcher::SwitcherEntry> {
        let Ok(app_id) = self
            .recent_window_app_filter(selection)
            .inspect_err(|reason| debug!(reason, "recent-windows app filter refused"))
        else {
            return Vec::new();
        };
        self.desktop
            .recent_views_in(selection.scope)
            .into_iter()
            .filter_map(|id| {
                let view = self.views.iter().find(|view| view.id() == id)?;
                let mut metadata = view.metadata();
                let icon = metadata.icon.take();
                let identity = metadata.application_id();
                if app_id
                    .as_deref()
                    .is_some_and(|expected| identity != Some(expected))
                {
                    return None;
                }
                Some(crate::switcher::SwitcherEntry::new(
                    id,
                    metadata.title.as_deref(),
                    identity,
                    icon,
                ))
            })
            .take(limit)
            .collect()
    }

    fn recent_window_app_filter(
        &self,
        selection: RecentWindowsSelection,
    ) -> Result<Option<String>, &'static str> {
        if selection.filter == RecentWindowsFilter::None {
            return Ok(None);
        }
        let focused = self.desktop.focused().ok_or("no focused window")?;
        if !self
            .desktop
            .view_is_in_recent_scope(focused, selection.scope)
        {
            return Err("focused window is outside the selected scope");
        }
        let view = self
            .views
            .iter()
            .find(|view| view.id() == focused)
            .ok_or("focused view is unavailable")?;
        view.metadata()
            .application_id()
            .map(|id| Some(id.to_owned()))
            .ok_or("focused window has no application ID")
    }

    pub(crate) fn previous_focus_target(
        &self,
        selection: RecentWindowsSelection,
    ) -> Option<ViewId> {
        let app_id = self
            .recent_window_app_filter(selection)
            .inspect_err(|reason| debug!(reason, "focus_last app filter refused"))
            .ok()?;
        let excluded = self.modal_focus_exclusions();
        self.desktop.previous_focus_target(selection.scope, |id| {
            !excluded.contains(&id)
                && app_id.as_deref().is_none_or(|expected| {
                    self.views
                        .iter()
                        .find(|view| view.id() == id)
                        .is_some_and(|view| view.metadata().application_id() == Some(expected))
                })
        })
    }

    pub(crate) fn retain_departing_focus(&mut self) {
        self.desktop.retain_departing_focus();
    }

    pub(crate) fn toplevel_snapshot(&self, number: u64) -> Option<ToplevelSnapshot> {
        let view = self
            .views
            .iter()
            .find(|view| view.id().number() == number)?;
        self.toplevel_snapshot_for(view)
    }

    fn toplevel_snapshot_for(&self, view: &View) -> Option<ToplevelSnapshot> {
        if !self.desktop.is_mapped(view.id()) {
            return None;
        }
        let metadata = view.metadata();
        let workspace = self.desktop.workspace_for_view(view.id())?;
        Some(ToplevelSnapshot {
            id: view.id(),
            parent: self.desktop.mapped_parent(view.id()),
            surface: view.root_surface().clone(),
            kind: view.kind(),
            title: metadata.title,
            app_id: metadata.app_id,
            class: metadata.class,
            instance: metadata.instance,
            sandbox: view
                .opening_decision()
                .map(|decision| decision.identity().sandbox().clone())
                .unwrap_or_default(),
            icon: metadata.icon,
            active: self.desktop.focused() == Some(view.id()) && self.desktop.is_visible(view.id()),
            focus_recency: self.desktop.focus_recency(view.id()),
            maximized: self.desktop.is_maximized(view.id()),
            minimized: self.desktop.is_minimized(view.id()),
            fullscreen: self.desktop.is_fullscreen(view.id()),
            windowed_fullscreen: view.windowed_fullscreen(),
            floating: self.desktop.is_floating(view.id()),
            pinned: self.desktop.is_pinned(view.id()),
            urgent: self.desktop.is_urgent(view.id()),
            unresponsive: view.unresponsive,
            idle_inhibit: self.view_inhibits_idle(view),
            keep_awake: view.keep_awake,
            workspace,
            special_name: self.desktop.special_name_for_view(view.id()).cloned(),
            scratchpad_name: self.desktop.scratchpad_name_for_view(view.id()),
            output_name: (!self.desktop.is_minimized(view.id()))
                .then(|| {
                    workspace.numbered().map_or_else(
                        || {
                            self.desktop
                                .output_name_for_view(view.id())
                                .map(str::to_owned)
                        },
                        |workspace| self.desktop.workspace_group_output_name(workspace),
                    )
                })
                .flatten(),
            target: self.desktop.target(view.id()),
        })
    }

    pub(crate) fn cycle_focus(&mut self, direction: CycleDirection) -> Option<KeyboardFocusChange> {
        let excluded = self.modal_focus_exclusions();
        let shared_slot = self
            .focus_change_is_visual(|desktop| desktop.cycle_focus_excluding(direction, &excluded));
        if shared_slot {
            self.capture_resize_presentation();
        }
        if self.desktop.cycle_focus_excluding(direction, &excluded) {
            if shared_slot {
                self.stage_resize_transaction();
                self.sync_toplevel_configures();
            } else {
                self.sync_toplevel_configures();
            }
        } else if shared_slot {
            self.finish_resize_transactions();
        }
        self.deliver_explicit_modal_focus()
    }

    pub(crate) fn focus_mode_target(
        &self,
        selection: sweets_config::FocusWindowMode,
    ) -> Option<ViewId> {
        self.desktop
            .focus_mode_target(selection, &self.modal_focus_exclusions())
    }

    pub(crate) fn focus_local_window(
        &mut self,
        target: Option<ViewId>,
    ) -> Option<KeyboardFocusChange> {
        let Some(target) = target else {
            return self.deliver_explicit_modal_focus();
        };
        let shared_slot = self.focus_change_is_visual(|desktop| desktop.focus_local_window(target));
        if shared_slot {
            self.capture_resize_presentation();
        }
        if self.desktop.focus_local_window(target) {
            if shared_slot {
                self.stage_resize_transaction();
            }
            self.sync_toplevel_configures();
        } else if shared_slot {
            self.finish_resize_transactions();
        }
        self.deliver_explicit_modal_focus()
    }

    /// urgent window that has waited longest, for the caller to activate
    pub(crate) fn urgent_focus_target(&self) -> Option<ViewId> {
        self.desktop.urgent_focus_target()
    }

    pub(crate) fn swap_with_master(&mut self) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.swap_with_master() {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn rotate_stack(&mut self, direction: CycleDirection) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.rotate_stack(direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn move_cycled_tile(&mut self, direction: CycleDirection) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.move_cycled_tile(direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn focus_master(&mut self) -> Option<KeyboardFocusChange> {
        let shared_slot = self.focus_change_is_visual(|desktop| desktop.focus_master());
        if shared_slot {
            self.capture_resize_presentation();
        }
        if self.desktop.focus_master() {
            if shared_slot {
                self.stage_resize_transaction();
            }
            self.sync_toplevel_configures();
        } else if shared_slot {
            self.finish_resize_transactions();
        }
        self.deliver_explicit_modal_focus()
    }

    pub(crate) fn consume_or_expel(&mut self, side: ColumnSide) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.consume_or_expel(side) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn size_column(&mut self, sizing: ColumnSizing) -> bool {
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            return false;
        }
        self.capture_resize_presentation();
        if !self.desktop.size_column(sizing) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn move_column(&mut self, movement: ColumnMove) -> bool {
        let Some(plan) = self.desktop.plan_column_move(movement) else {
            return false;
        };
        self.capture_resize_presentation();
        if !self.desktop.move_column(plan) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn column_focus_target(
        &self,
        target: sweets_config::ColumnTarget,
    ) -> Option<ViewId> {
        self.desktop.column_focus_target(target)
    }

    /// scrolls the focused windows column into view after a click on it
    pub(crate) fn reveal_focused_window(&mut self) -> bool {
        // asked on every click, so nothing is captured off a strip
        if !self.desktop.focused_is_on_a_strip() {
            return false;
        }
        let Some(id) = self.desktop.focused() else {
            return false;
        };
        self.capture_resize_presentation();
        if !self.desktop.reveal_view(id) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        true
    }

    pub(crate) fn center_windows(&mut self, target: ColumnCenter) -> bool {
        let focus = match target {
            ColumnCenter::Visible => self.desktop.visible_columns_focus(),
            ColumnCenter::Focused if self.desktop.focused_is_on_a_strip() => self.desktop.focused(),
            ColumnCenter::Focused => {
                if !self.desktop.center_focused_floating() {
                    return false;
                }
                self.reconfigure_popups_for_output();
                return true;
            }
        };
        let Some(id) = focus else {
            return false;
        };
        self.capture_resize_presentation();
        if !self
            .desktop
            .reveal_view_with(id, RevealIntent::Center(target))
        {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    /// Moves the focused floating window by a step or to the next edge.
    pub(crate) fn move_focused_floating(
        &mut self,
        direction: Direction,
        target: crate::desktop::FloatingMove,
    ) -> bool {
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            debug!(
                ?direction,
                ?target,
                "floating move refused an active resize"
            );
            return false;
        }
        self.capture_resize_presentation();
        let changed = match target {
            crate::desktop::FloatingMove::Step => self.desktop.move_focused_floating(direction),
            crate::desktop::FloatingMove::Edge => {
                self.desktop.move_focused_floating_to_edge(direction)
            }
        };
        if !changed {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn grow_focused_floating_to_edge(&mut self, direction: Direction) -> bool {
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            debug!(?direction, "floating edge growth refused an active resize");
            return false;
        }
        self.capture_resize_presentation();
        if !self.desktop.grow_focused_floating_to_edge(direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.reconfigure_popups_for_output();
        true
    }

    /// resizes the focused floating window one configured step
    pub(crate) fn resize_focused_floating(
        &mut self,
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            debug!(
                ?axis,
                ?direction,
                "floating resize refused an active resize"
            );
            return false;
        }
        self.capture_resize_presentation();
        if !self.desktop.resize_focused_floating(axis, direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn focus_direction(&mut self, direction: Direction) -> DirectionalFocusOutcome {
        if self.overview_open() {
            return self.focus_overview_direction(direction);
        }
        let geometry = self.committed_tiled_geometry();
        let shared_slot = self.focus_change_is_visual(|desktop| {
            desktop.focus_direction(direction, &geometry, self.focus_cross_monitor)
        });
        if shared_slot {
            self.capture_resize_presentation();
        }
        let moved = self
            .desktop
            .focus_direction(direction, &geometry, self.focus_cross_monitor);
        if moved {
            if shared_slot {
                self.stage_resize_transaction();
            }
            self.sync_toplevel_configures();
        } else if shared_slot {
            self.finish_resize_transactions();
        }
        DirectionalFocusOutcome {
            focus: self.deliver_explicit_modal_focus(),
            moved,
        }
    }

    pub(crate) fn output_matching(
        &self,
        selector: &sweets_config::MonitorSelector,
    ) -> Option<&str> {
        self.desktop.output_matching(selector)
    }

    pub(crate) fn focus_output_named(&mut self, name: &str) -> Option<KeyboardFocusChange> {
        self.capture_resize_presentation();
        if self.desktop.focus_output_named(name) {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        } else {
            self.finish_resize_transactions();
        }
        self.deliver_explicit_modal_focus()
    }

    pub(crate) fn focus_output(&mut self, direction: Direction) -> Option<KeyboardFocusChange> {
        self.capture_resize_presentation();
        if self.desktop.focus_output(direction) {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        } else {
            self.finish_resize_transactions();
        }
        self.deliver_explicit_modal_focus()
    }

    pub(crate) fn cycle_output_focus(
        &mut self,
        direction: CycleDirection,
    ) -> Option<KeyboardFocusChange> {
        self.capture_resize_presentation();
        if self.desktop.cycle_output_focus(direction) {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        } else {
            self.finish_resize_transactions();
        }
        self.deliver_explicit_modal_focus()
    }

    pub(crate) fn focus_output_at(
        &mut self,
        location: (f64, f64),
    ) -> (Option<KeyboardFocusChange>, bool) {
        let output_changed =
            !self.desktop.keeps_output_at(location) && self.desktop.select_output_at(location);
        if output_changed {
            self.sync_toplevel_configures();
        }
        (self.deliver_keyboard_focus(), output_changed)
    }

    pub(crate) fn toplevel_output_move_required(
        &self,
        id: ViewId,
        output_name: &str,
    ) -> Option<bool> {
        self.desktop
            .output_name_available(output_name)
            .then(|| self.desktop.output_name_for_view(id) != Some(output_name))
    }

    /// when shell needs a frame that no other path will ask for
    pub(crate) const fn take_presentation_redraw(&mut self) -> bool {
        std::mem::replace(&mut self.presentation_redraw, false)
    }

    pub(crate) fn move_focused(
        &mut self,
        direction: Direction,
        workspace_follow: Option<bool>,
    ) -> Option<WorkspaceActionOutcome> {
        use crate::desktop::DirectionalMoveRefusal;

        let geometry = self.committed_tiled_geometry();
        let plan =
            match self
                .desktop
                .plan_directional_move(direction, &geometry, self.move_cross_monitor)
            {
                Ok(plan) => plan,
                Err(DirectionalMoveRefusal::Edge) if let Some(follow) = workspace_follow => {
                    if self
                        .desktop
                        .focused()
                        .and_then(|id| self.desktop.workspace_for_view(id))
                        .and_then(crate::desktop::WorkspaceRef::numbered)
                        .is_none()
                    {
                        debug!(
                            ?direction,
                            "directional workspace move refused: source is not numbered"
                        );
                        return None;
                    }
                    let step = direction.workspace_cycle();
                    let target = self.relative_workspace_target(step)?;
                    return Some(self.move_focused_to_workspace(target, Some(follow), Some(step)));
                }
                Err(reason) => {
                    debug!(?direction, ?reason, "directional move refused");
                    return None;
                }
            };
        let moved = self.desktop.focused();
        let source_output = moved
            .and_then(|id| self.desktop.output_name_for_view(id))
            .map(str::to_owned);
        self.capture_resize_presentation();
        if !self.desktop.apply_directional_move(plan) {
            self.finish_resize_transactions();
            debug!(
                ?direction,
                "directional move refused: target no longer available"
            );
            return None;
        }
        self.qualify_keyboard_output_moves(moved, source_output);
        self.stage_resize_transaction();
        Some(WorkspaceActionOutcome {
            focus: None,
            switched: false,
        })
    }

    fn qualify_keyboard_output_moves(
        &mut self,
        members: impl IntoIterator<Item = ViewId>,
        source_output: Option<String>,
    ) {
        self.pending_layout_reposition = LayoutRepositionPolicy::Disabled;
        if let Some(source) = source_output.as_deref() {
            for view in members {
                if let Some(destination) = self.desktop.output_name_for_view(view) {
                    self.presentation
                        .record_keyboard_output_move(view, source, destination);
                }
            }
        }
    }

    pub(crate) fn resize_focused(&mut self, axis: ResizeAxis, direction: ResizeDirection) -> bool {
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            return false;
        }
        self.capture_resize_presentation();
        if !self.desktop.resize_focused(axis, direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn cycle_master_position(&mut self, direction: CycleDirection) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.cycle_master_position(direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition = LayoutRepositionPolicy::Fallback;
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn change_master_count(&mut self, change: sweets_config::MasterCountChange) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.change_master_count(change) {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition = LayoutRepositionPolicy::Fallback;
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn cycle_layout(&mut self, direction: CycleDirection) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.cycle_layout(direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition = LayoutRepositionPolicy::Fallback;
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn reset_layout(&mut self, scope: LayoutResetScope) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.reset_layout(scope) {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition = LayoutRepositionPolicy::Fallback;
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn change_gaps(
        &mut self,
        target: sweets_config::GapsTarget,
        direction: ResizeDirection,
    ) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.change_gaps(target, direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition = LayoutRepositionPolicy::Fallback;
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn toggle_gaps(&mut self) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.toggle_gaps() {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition = LayoutRepositionPolicy::Fallback;
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn set_layout(&mut self, layout: sweets_config::LayoutKind) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.set_layout(layout) {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition = LayoutRepositionPolicy::Fallback;
        self.stage_resize_transaction();
        true
    }

    /// toggles the focused window's pin through the targeted setter
    pub(crate) fn toggle_focused_pin(&mut self) -> bool {
        let Some(focused) = self.desktop.focused() else {
            debug!("toggle pin: nothing is focused");
            return false;
        };
        self.set_view_pinned(focused, !self.desktop.is_pinned(focused))
            .changed()
    }

    /// changes only the pin anchor, leaving focus and visible membership alone
    pub(crate) fn set_view_pinned(
        &mut self,
        id: ViewId,
        pinned: bool,
    ) -> crate::desktop::PinOutcome {
        let outcome = self.desktop.set_view_pinned(id, pinned);
        if outcome.changed() {
            info!(?id, outcome = outcome.as_str(), "set window pin");
        } else {
            debug!(?id, reason = outcome.as_str(), "window pin unchanged");
        }
        outcome
    }

    pub(crate) fn toggle_focused_floating(&mut self) -> bool {
        let Some(focused) = self.desktop.focused() else {
            return false;
        };
        let preferred_size = self.preferred_floating_size(focused);
        self.capture_resize_presentation();
        if !self.desktop.toggle_focused_floating(preferred_size) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn toggle_all_floating(&mut self) -> bool {
        let preferred_sizes = self
            .views
            .iter()
            .map(|view| (view.id(), self.preferred_floating_size(view.id())))
            .collect::<Vec<_>>();
        self.capture_resize_presentation();
        let Some((floating, changed)) = self.desktop.toggle_all_floating(&preferred_sizes) else {
            self.finish_resize_transactions();
            debug!("toggle all floating: the selected workspace has no eligible windows");
            return false;
        };
        if changed == 0 {
            self.finish_resize_transactions();
            debug!(floating, "toggle all floating did not change a window");
            return false;
        }
        self.stage_resize_transaction();
        info!(floating, changed, "toggled all eligible workspace windows");
        true
    }

    pub(crate) fn toggle_focused_stacking(&mut self, class: crate::desktop::StackingClass) -> bool {
        let Some(focused) = self.desktop.focused() else {
            debug!(?class, "toggle stacking: nothing is focused");
            return false;
        };
        if self.desktop.is_covering(focused) {
            debug!(
                ?focused,
                ?class,
                "toggle stacking refused a covering window"
            );
            return false;
        }
        self.capture_resize_presentation();
        if !self.desktop.toggle_stacking_override(focused, class) {
            self.finish_resize_transactions();
            debug!(
                ?focused,
                ?class,
                "toggle stacking did not change the window"
            );
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        info!(?focused, ?class, "toggled window stacking override");
        true
    }

    /// accepted configuration reloads reclaim every runtime window and gaps
    /// override: `None` without one, otherwise whether a shown window changed
    pub(crate) fn clear_runtime_overrides(&mut self) -> Option<bool> {
        let shown = |shell: &Self| {
            shell
                .desktop
                .stacking_top_to_bottom()
                .map(|id| {
                    let outer = shell.desktop.target(id);
                    (
                        id,
                        outer,
                        shell.desktop.content_target(id),
                        outer.map(|outer| shell.effective_corner_radius(id, outer)),
                        shell
                            .views
                            .iter()
                            .find(|view| view.id() == id)
                            .map(|view| shell.drawn_opacity(view)),
                    )
                })
                .collect::<Vec<_>>()
        };
        let before = shown(self);
        let stacking = self.clear_stacking_overrides();
        let opacity = self.clear_opacity_overrides();
        let gaps = self.clear_gaps_overrides();
        (stacking || opacity || gaps).then(|| shown(self) != before)
    }

    /// accepted configuration reloads reclaim the retained opening stacking
    fn clear_stacking_overrides(&mut self) -> bool {
        if !self.desktop.has_stacking_overrides() {
            return false;
        }
        self.capture_resize_presentation();
        if !self.desktop.clear_stacking_overrides() {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        true
    }

    /// accepted configuration reloads reclaim every runtime gaps override
    fn clear_gaps_overrides(&mut self) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.clear_gaps_overrides() {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn set_toplevel_floating(&mut self, id: ViewId, floating: bool) -> bool {
        let preferred_size = self.preferred_floating_size(id);
        self.capture_resize_presentation();
        if !self.desktop.set_view_floating(id, floating, preferred_size) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    fn preferred_floating_size(&self, id: ViewId) -> (i32, i32) {
        let size = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
            .and_then(View::committed_size)
            .unwrap_or((640, 480));
        let border = i32::from(self.border.width()).saturating_mul(2);
        (size.0.saturating_add(border), size.1.saturating_add(border))
    }

    pub(crate) fn switch_workspace(
        &mut self,
        workspace: WorkspaceId,
        shown_elsewhere: sweets_config::WorkspaceShownElsewhere,
        step: Option<CycleDirection>,
    ) -> WorkspaceActionOutcome {
        let workspace = self.back_and_forth_target(workspace);
        if shown_elsewhere == sweets_config::WorkspaceShownElsewhere::Swap
            && self.desktop.can_swap_visible_workspace(workspace)
        {
            return self.swap_workspace_action(|desktop| desktop.swap_visible_workspace(workspace));
        }
        if self.workspace_is_driven() {
            self.settle_visual_presentation();
        }
        self.prepare_workspace_switch_intent();
        self.capture_workspace_switch_presentation();
        let special_was_visible = self.desktop.special_workspace_visible();
        let switched = self.desktop.switch_workspace(workspace);
        if switched {
            self.finish_special_workspace_change(special_was_visible);
            self.settle_window_close_fades();
            self.finish_workspace_switch_intent(step);
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            if !self.presentation.is_active() {
                self.reconfigure_popups_for_output();
            }
            info!(workspace = workspace.number(), "switched workspace");
        } else {
            // refused action leaves the existing slide running
            self.discard_workspace_switch_intents();
            self.finish_resize_transactions();
        }
        self.reveal_overview_selection();
        WorkspaceActionOutcome {
            focus: self.deliver_keyboard_focus(),
            switched,
        }
    }

    pub(crate) fn swap_workspace_with_adjacent_output(
        &mut self,
        direction: Direction,
    ) -> WorkspaceActionOutcome {
        self.swap_workspace_action(|desktop| desktop.swap_workspace_with_adjacent_output(direction))
    }

    pub(crate) fn swap_workspace_with_cycled_output(
        &mut self,
        direction: CycleDirection,
    ) -> WorkspaceActionOutcome {
        self.swap_workspace_action(|desktop| desktop.swap_workspace_with_cycled_output(direction))
    }

    fn swap_workspace_action(
        &mut self,
        action: impl FnOnce(&mut DesktopState) -> bool,
    ) -> WorkspaceActionOutcome {
        if self.workspace_is_driven() {
            self.settle_visual_presentation();
        }
        let special_was_visible = self.desktop.special_workspace_visible();
        if special_was_visible && self.desktop.special_hides_on_workspace_change() {
            self.capture_special_workspace_presentation();
        } else {
            self.capture_resize_presentation();
        }
        let switched = action(&mut self.desktop);
        if switched {
            self.finish_special_workspace_change(special_was_visible);
            self.settle_window_close_fades();
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            if !self.presentation.is_active() {
                self.reconfigure_popups_for_output();
            }
            info!("swapped workspaces between outputs");
        } else {
            self.finish_resize_transactions();
        }
        WorkspaceActionOutcome {
            focus: self.deliver_keyboard_focus(),
            switched,
        }
    }

    /// workspace selected output showed before its last switch
    pub(crate) fn previous_workspace(&self) -> Option<WorkspaceId> {
        self.desktop.previous_workspace_of_selected_output()
    }

    pub(crate) fn first_empty_workspace_target(&self) -> Option<WorkspaceId> {
        let target = self.desktop.first_empty_workspace();
        if target.is_none() {
            debug!("empty workspace action refused: no eligible workspace");
        }
        target
    }

    pub(crate) fn selected_workspace_is_empty(&self) -> bool {
        self.desktop.selected_workspace_is_empty()
    }

    pub(crate) fn selected_output_shows(&self, workspace: WorkspaceId) -> bool {
        self.desktop.selected_output_shows(workspace)
    }

    /// relative target from the selected output, excluding a full-cycle no-op
    pub(crate) fn relative_workspace_target(
        &self,
        direction: CycleDirection,
    ) -> Option<WorkspaceId> {
        let target = self.desktop.relative_workspace(
            direction,
            self.workspace_wrap,
            self.workspace_skip_empty,
        );
        let target = self.relative_workspace_target_or_log(target, direction, "selected output")?;
        if self.desktop.selected_output_shows(target) {
            debug!(
                ?direction,
                workspace = target.number(),
                "relative workspace navigation refused: walk returned to its source"
            );
            return None;
        }
        Some(target)
    }

    /// relative target from one named output, used by driven workspace gestures
    pub(crate) fn relative_workspace_target_on(
        &self,
        output_name: &str,
        direction: CycleDirection,
    ) -> Option<WorkspaceId> {
        let target = self.desktop.relative_workspace_on(
            output_name,
            direction,
            self.workspace_wrap,
            self.workspace_skip_empty,
        );
        let target = self.relative_workspace_target_or_log(target, direction, output_name)?;
        if self.desktop.workspace_on_output(output_name) == Some(target) {
            debug!(
                ?direction,
                origin = output_name,
                workspace = target.number(),
                "relative workspace navigation refused: walk returned to its source"
            );
            return None;
        }
        Some(target)
    }

    fn relative_workspace_target_or_log(
        &self,
        target: Option<WorkspaceId>,
        direction: CycleDirection,
        origin: &str,
    ) -> Option<WorkspaceId> {
        let Some(target) = target else {
            debug!(
                ?direction,
                origin, "relative workspace navigation refused: no neighbour"
            );
            return None;
        };
        Some(target)
    }

    /// redirect a switch that would do nothing to the outputs previous workspace
    fn back_and_forth_target(&self, workspace: WorkspaceId) -> WorkspaceId {
        if !self.workspace_back_and_forth || !self.desktop.selected_output_shows(workspace) {
            return workspace;
        }
        self.desktop
            .previous_workspace_of_selected_output()
            .filter(|previous| previous.number() != workspace.number())
            .inspect(|previous| {
                info!(
                    from = workspace.number(),
                    to = previous.number(),
                    "workspace back and forth"
                );
            })
            .unwrap_or(workspace)
    }

    pub(crate) fn move_focused_to_workspace(
        &mut self,
        workspace: WorkspaceId,
        follow: Option<bool>,
        step: Option<CycleDirection>,
    ) -> WorkspaceActionOutcome {
        self.move_to_workspace(workspace, WorkspaceMove::Window, follow, step)
    }

    pub(crate) fn can_move_focused_column_to_workspace(&self, workspace: WorkspaceId) -> bool {
        self.desktop.column_workspace_target(workspace).is_some()
    }

    pub(crate) fn move_focused_column_to_workspace(
        &mut self,
        workspace: WorkspaceId,
        follow: Option<bool>,
    ) -> WorkspaceActionOutcome {
        if !self.can_move_focused_column_to_workspace(workspace) {
            return WorkspaceActionOutcome {
                focus: None,
                switched: false,
            };
        }
        self.move_to_workspace(workspace, WorkspaceMove::Column, follow, None)
    }

    fn move_to_workspace(
        &mut self,
        workspace: WorkspaceId,
        scope: WorkspaceMove,
        follow: Option<bool>,
        step: Option<CycleDirection>,
    ) -> WorkspaceActionOutcome {
        let follow = follow.unwrap_or(self.workspace_move_follow);
        if follow {
            self.prepare_workspace_switch_intent();
            self.capture_workspace_switch_presentation();
        } else {
            self.capture_resize_presentation();
        }
        let special_was_visible = self.desktop.special_workspace_visible();
        let moved = match scope {
            WorkspaceMove::Window => self.desktop.move_focused_to_workspace(workspace, follow),
            WorkspaceMove::Column => self
                .desktop
                .move_focused_column_to_workspace(workspace, follow),
        };
        if !moved {
            debug!(
                workspace = workspace.number(),
                ?scope,
                "refused focused workspace move"
            );
            self.discard_workspace_switch_intents();
            self.finish_resize_transactions();
            return WorkspaceActionOutcome {
                focus: self.deliver_keyboard_focus(),
                switched: false,
            };
        }
        if follow {
            self.settle_window_close_fades();
            self.finish_special_workspace_change(special_was_visible);
            self.finish_workspace_switch_intent(step);
        }
        self.stage_resize_transaction();
        info!(
            workspace = workspace.number(),
            ?scope,
            "moved focused workspace unit"
        );
        WorkspaceActionOutcome {
            focus: self.deliver_keyboard_focus(),
            switched: follow,
        }
    }

    pub(crate) fn resolve_toplevel_workspace_move(
        &self,
        id: ViewId,
        workspace: WorkspaceId,
        output: Option<&str>,
    ) -> Result<Option<crate::desktop::WorkspaceMoveTarget>, crate::desktop::WorkspaceMoveError>
    {
        let target = match self
            .desktop
            .resolve_view_workspace_move(id, workspace, output)
        {
            Ok(target) => target,
            Err(crate::desktop::WorkspaceMoveError::WorkspaceNotFound) if output.is_none() => {
                return Ok(None);
            }
            Err(reason) => return Err(reason),
        };
        Ok(
            (self.desktop.workspace_for_view(id) != Some(target.workspace.into()))
                .then_some(target),
        )
    }

    pub(crate) fn move_toplevel_to_workspace(
        &mut self,
        id: ViewId,
        target: crate::desktop::WorkspaceMoveTarget,
    ) -> (bool, Option<KeyboardFocusChange>) {
        self.capture_resize_presentation();
        if !self.desktop.move_view_to_workspace(id, target) {
            self.finish_resize_transactions();
            return (false, self.deliver_keyboard_focus());
        }
        self.stage_resize_transaction();
        info!(
            view = id.number(),
            workspace = target.workspace.number(),
            "moved targeted toplevel to workspace"
        );
        (true, self.deliver_keyboard_focus())
    }

    pub(crate) fn toggle_special_workspace(
        &mut self,
        name: &sweets_config::SpecialName,
    ) -> WorkspaceActionOutcome {
        self.capture_special_workspace_presentation();
        let switched = self.desktop.toggle_special_workspace(name);
        // read after the desktop has answered: showing a second name hides the
        // first, so the request is a reveal even though one was already up
        let showing = self.desktop.special_workspace_visible();
        if switched {
            self.queue_special_workspace_transition(showing);
            self.settle_window_close_fades();
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            if !self.presentation.is_active() {
                self.reconfigure_popups_for_output();
            }
            info!(
                name = %name,
                visible = showing,
                "toggled special workspace"
            );
        } else {
            self.finish_resize_transactions();
        }
        WorkspaceActionOutcome {
            focus: self.deliver_keyboard_focus(),
            switched,
        }
    }

    pub(crate) fn special_workspace_named_visible(
        &self,
        name: &sweets_config::SpecialName,
    ) -> bool {
        self.desktop.special_workspace_named_visible(name)
    }

    pub(crate) fn plan_special_workspace_selection(
        &self,
        name: &sweets_config::SpecialName,
        action: sweets_config::SpecialViewAction,
    ) -> Option<crate::desktop::SpecialSelection> {
        self.desktop.plan_special_selection(name, action)
    }

    pub(crate) fn select_special_workspace(
        &mut self,
        selection: crate::desktop::SpecialSelection,
    ) -> WorkspaceActionOutcome {
        let was_visible = self.desktop.special_workspace_visible();
        let previous_output = self
            .desktop
            .special_workspace_output_name()
            .map(str::to_owned);
        self.capture_special_workspace_presentation();
        let switched = self.desktop.apply_special_selection(selection);
        if switched {
            if !was_visible
                || previous_output.as_deref() != self.desktop.special_workspace_output_name()
            {
                self.queue_special_workspace_transition(true);
            }
            self.settle_window_close_fades();
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            if !self.presentation.is_active() {
                self.reconfigure_popups_for_output();
            }
        } else {
            self.finish_resize_transactions();
        }
        WorkspaceActionOutcome {
            focus: self.deliver_explicit_modal_focus(),
            switched,
        }
    }

    pub(crate) fn special_workspace_is_empty(&self, name: &sweets_config::SpecialName) -> bool {
        self.desktop.special_workspace_is_empty(name)
    }

    pub(crate) fn move_focused_to_special_workspace(
        &mut self,
        name: &sweets_config::SpecialName,
    ) -> WorkspaceActionOutcome {
        self.capture_resize_presentation();
        let switched = self.desktop.move_focused_to_special_workspace(name);
        if switched {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            info!(name = %name, "moved focused toplevel to special workspace");
        } else {
            self.finish_resize_transactions();
        }
        WorkspaceActionOutcome {
            focus: self.deliver_keyboard_focus(),
            switched,
        }
    }

    pub(crate) fn is_focused_toplevel(&self, surface: &WlSurface) -> bool {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface)
            .is_some_and(|view| {
                self.desktop.is_visible(view.id()) && self.desktop.focused() == Some(view.id())
            })
    }

    pub(crate) fn surface_is_visible(&self, surface: &WlSurface) -> bool {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface)
            .is_some_and(|view| self.view_is_drawn(view.id(), false))
            || self.popup_root_view(surface).is_some_and(|view_id| {
                self.popup_is_mapped(surface) && self.view_is_drawn(view_id, false)
            })
            || self.unmanaged_x11_contains_surface(surface)
    }

    pub(crate) fn input_method_parent_geometry(
        &self,
        surface: &WlSurface,
    ) -> Option<(Rectangle<i32, Logical>, String)> {
        let view = self.views.iter().find(|view| {
            view.root_surface() == surface
                && self.desktop.is_mapped(view.id())
                && self.desktop.is_visible(view.id())
        })?;
        let content = self.desktop.content_target(view.id())?;
        let output_name = self.desktop.output_name_for_view(view.id())?.to_owned();
        Some((
            Rectangle::new(view.surface_location(content), content.size.into()),
            output_name,
        ))
    }

    pub(crate) fn selected_output_name(&self) -> Option<&str> {
        self.desktop.selected_output_name()
    }

    pub(crate) fn keyboard_focus_surface(&self) -> Option<WlSurface> {
        self.unmanaged_x11_keyboard_focus().or_else(|| {
            self.desktop.focused().and_then(|focused| {
                self.views
                    .iter()
                    .find(|view| view.id() == focused && self.desktop.is_mapped(focused))
                    .map(|view| view.root_surface().clone())
            })
        })
    }

    pub(crate) fn keyboard_focus_target(&self) -> Option<crate::protocol::KeyboardFocusTarget> {
        let root = self.keyboard_focus_surface()?;
        self.x11_surface_for_root(&root)
            .map(crate::protocol::KeyboardFocusTarget::x11)
            .or_else(|| Some(crate::protocol::KeyboardFocusTarget::wayland(root)))
    }

    pub(crate) fn keyboard_focus_view(&self, surface: &WlSurface) -> Option<ViewId> {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface && self.desktop.is_mapped(view.id()))
            .map(View::id)
    }

    pub(crate) fn keyboard_layout(&self, id: ViewId) -> Option<u32> {
        self.desktop.keyboard_layout(id)
    }

    pub(crate) fn remember_keyboard_layout(&mut self, id: ViewId, layout: u32) {
        self.desktop.remember_keyboard_layout(id, layout);
    }

    pub(crate) fn reset_keyboard_layouts(&mut self) {
        self.desktop.reset_keyboard_layouts();
    }

    pub(crate) fn x11_surface_for_root(&self, root: &WlSurface) -> Option<X11Surface> {
        self.views
            .iter()
            .find(|view| view.root_surface() == root)
            .and_then(View::x11_surface)
            .or_else(|| self.unmanaged_x11_surface_for_root(root))
    }

    pub(crate) fn repair_keyboard_focus(&mut self) -> Option<KeyboardFocusChange> {
        if !self.desktop.focus_is_settled() {
            let previous = self.desktop.focused();
            self.desktop.repair_focus();
            if previous != self.desktop.focused() {
                self.sync_toplevel_configures();
            }
        }
        self.deliver_keyboard_focus()
    }

    /// focusing id can change what its layout presents
    fn focus_can_change_presentation(&self, id: ViewId, reveal: Option<RevealIntent>) -> bool {
        // window its layout already shows stays shown, only a scroll
        // could still move anything
        !self.desktop.is_on_shown_workspace(id)
            || !self.desktop.is_visible(id)
            || self.desktop.is_on_a_strip(id)
                && reveal.is_some_and(|intent| self.desktop.reveal_can_scroll(intent))
    }

    fn deliver_keyboard_focus(&mut self) -> Option<KeyboardFocusChange> {
        let next = self.keyboard_focus_surface();
        if self.delivered_focus == next {
            return None;
        }

        self.delivered_focus.clone_from(&next);
        match next {
            Some(surface) => {
                info!(surface = ?surface.id(), "focused managed toplevel");
                Some(KeyboardFocusChange::Changed)
            }
            None => {
                info!("cleared managed toplevel focus");
                Some(KeyboardFocusChange::Changed)
            }
        }
    }

    fn committed_tiled_geometry(&self) -> Vec<(crate::desktop::ViewId, LayoutRect)> {
        self.views
            .iter()
            .filter_map(|view| {
                let outer = self.desktop.target(view.id())?;
                let content = self.desktop.content_target(view.id())?;
                let committed = view.committed_outer_rect(outer, content)?;
                Some((view.id(), committed))
            })
            .collect()
    }
}

pub(crate) enum SurfaceTransition {
    None,
    Mapped(MappedToplevel),
    Unmapped(WlSurface),
    PopupMapped,
    PopupUnmapped,
}

pub(crate) enum KeyboardFocusChange {
    Changed,
}
