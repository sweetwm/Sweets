use smithay::{
    backend::renderer::{Color32F, element::Id, utils::CommitCounter},
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Rectangle},
    xwayland::X11Surface,
};
use tracing::info;

use crate::{
    desktop::{
        CycleDirection, DesktopState, Direction, LayoutResetScope, OutputDescriptor, ResizeAxis,
        ResizeDirection, ViewId, WorkspaceId,
    },
    layout::LayoutRect,
};

pub(crate) mod appearance;
mod border;
mod capture;
mod closing;
mod config;
mod configure;
mod dialog;
mod effect;
mod fullscreen;
mod grab;
mod hit_test;
mod layer;
mod lifecycle;
mod opening;
mod pointer;
mod popup;
mod transaction;
mod view;
mod visual;
mod x11;

pub(crate) use capture::ViewCaptureScene;
pub(crate) use grab::{WindowGrabSource, WindowGrabStart};
pub(crate) use hit_test::{
    PointerTarget, SceneBlur, SceneBlurAlphaMask, SceneBorder, SceneElement, SceneMemory,
    SceneProtocolBlur, SceneRounding, SceneSnapshot, SceneSolid, SceneSurface, SurfaceDamagePolicy,
    SurfaceOutputAssignment,
};

pub(crate) struct WindowGrabFinish {
    pub(crate) focus: Option<KeyboardFocusChange>,
    pub(crate) topology_changed: bool,
}

pub(crate) struct WorkspaceActionOutcome {
    pub(crate) focus: Option<KeyboardFocusChange>,
    pub(crate) switched: bool,
}

use appearance::AppearanceRuleSet;
use closing::ClosingPresentation;
pub(crate) use layer::{LayerAppearanceUpdate, LayerScene, LayerShellSnapshot};
pub(crate) use lifecycle::{MappedToplevel, ToplevelMapKind};
pub(crate) use opening::OpeningRuleSnapshot;
use opening::{OpeningDecision, OpeningRuleSet};
use popup::Popup;
pub(crate) use popup::PopupConstraint;
pub(crate) use transaction::{ResizeCommitAction, ResizeTransactionTimerUpdate};
use view::View;
pub(crate) use view::ViewKind;
pub(crate) use x11::X11WindowId;

#[derive(Clone, Debug)]
pub(crate) struct ToplevelSnapshot {
    pub(crate) id: crate::desktop::ViewId,
    pub(crate) surface: WlSurface,
    pub(crate) kind: ViewKind,
    pub(crate) title: Option<String>,
    pub(crate) app_id: Option<String>,
    pub(crate) class: Option<String>,
    pub(crate) instance: Option<String>,
    pub(crate) active: bool,
    pub(crate) maximized: bool,
    pub(crate) minimized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) floating: bool,
    pub(crate) urgent: bool,
    pub(crate) workspace: crate::desktop::WorkspaceRef,
    pub(crate) output_name: Option<String>,
    pub(crate) target: Option<LayoutRect>,
}

pub(crate) struct ShellState {
    desktop: DesktopState,
    views: Vec<View>,
    popups: Vec<Popup>,
    delivered_focus: Option<WlSurface>,
    floating_resize: Option<FloatingResize>,
    tiled_resize: Option<crate::desktop::ViewId>,
    resize_transactions: transaction::ResizeTransactions,
    closing_presentations: Vec<ClosingPresentation>,
    pending_x11: Vec<x11::PendingX11View>,
    unmanaged_x11: Vec<x11::UnmanagedX11>,
    unmanaged_focus: Vec<x11::X11WindowId>,
    x11_coordinates: x11::X11CoordinateSpace,
    border: sweets_config::BorderConfig,
    window: sweets_config::WindowConfig,
    blur: sweets_config::BlurConfig,
    blur_epoch: u64,
    special_dim: Color32F,
    special_dim_id: Id,
    special_dim_commit: CommitCounter,
    workspace_move_follow: bool,
    focus_cross_monitor: bool,
    move_cross_monitor: bool,
    drag_center_cursor: bool,
    animation_config: sweets_config::AnimationsConfig,
    opening_rules: OpeningRuleSet,
    appearance_rules: AppearanceRuleSet,
    animations: crate::animation::AnimationState,
    animation_damage_id: Id,
    animation_frame_generation: u64,
}

struct FloatingResize {
    view_id: crate::desktop::ViewId,
}

impl Default for ShellState {
    fn default() -> Self {
        Self::new(&sweets_config::Config::default())
    }
}

impl ShellState {
    pub(crate) fn new(config: &sweets_config::Config) -> Self {
        let border = *config.border();
        let mut desktop = DesktopState::new(
            config.layout().default_layout(),
            crate::layout::MasterRatio::new(config.layout().master_percent()),
            crate::layout::MasterPosition::from(config.layout().master_position()),
            crate::layout::LayoutGaps::from_config(config.gaps()),
            crate::layout::LayoutBorder::from_config(&border),
            config.general().workspace_mode(),
        );
        desktop.replace_new_window(config.layout().new_window());
        desktop.replace_reorder_ratio(config.layout().reorder_ratio());
        desktop.replace_layout_cycle(config.layout().cycle());
        desktop.replace_layout_styles(crate::layout::LayoutStyleOverrides::from_config(
            config.layout_styles(),
        ));
        desktop.replace_workspace_count(config.general().workspace_count());
        desktop.set_workspace_rules(config.workspace_rules());
        Self {
            desktop,
            views: Vec::new(),
            popups: Vec::new(),
            delivered_focus: None,
            floating_resize: None,
            tiled_resize: None,
            resize_transactions: Default::default(),
            closing_presentations: Vec::new(),
            pending_x11: Vec::new(),
            unmanaged_x11: Vec::new(),
            unmanaged_focus: Vec::new(),
            x11_coordinates: Default::default(),
            border,
            window: config.window(),
            blur: config.blur(),
            blur_epoch: 0,
            special_dim: config.special().dim().as_f32().into(),
            special_dim_id: Id::new(),
            special_dim_commit: CommitCounter::default(),
            workspace_move_follow: config.general().workspace_move_follow(),
            focus_cross_monitor: config.general().focus_cross_monitor(),
            move_cross_monitor: config.general().move_cross_monitor(),
            drag_center_cursor: config.general().drag_center_cursor(),
            animation_config: config.animations(),
            opening_rules: OpeningRuleSet::new(0, config.window_rules()),
            appearance_rules: AppearanceRuleSet::new(0, config.window_rules()),
            animations: Default::default(),
            animation_damage_id: Id::new(),
            animation_frame_generation: 0,
        }
    }

    pub(crate) fn special_workspace_visible(&self) -> bool {
        self.desktop.special_workspace_visible()
    }

    pub(crate) fn freeze_animation_frames(
        &mut self,
        observed_at: std::time::Duration,
        outputs: Vec<(String, std::time::Duration)>,
    ) -> crate::animation::AnimationFrameSet {
        self.animation_frame_generation = self.animation_frame_generation.wrapping_add(1).max(1);
        crate::animation::AnimationFrameSet::new(
            self.animation_frame_generation,
            observed_at,
            outputs,
        )
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "could not freeze animation output samples; using observation fallback");
            crate::animation::AnimationFrameSet::new(
                self.animation_frame_generation,
                observed_at,
                [],
            )
            .expect("empty animation frame set is valid")
        })
    }

    pub(crate) fn capture_animation_frames(
        &self,
        output_names: &[String],
    ) -> crate::animation::AnimationFrameSet {
        self.animations.capture_frames(output_names)
    }

    pub(crate) fn animation_output_has_demand(&self, output_name: &str) -> bool {
        self.animations.has_output_demand(output_name)
    }

    pub(crate) fn animation_output_requires_composition(
        &self,
        output_name: &str,
        frames: &crate::animation::AnimationFrameSet,
    ) -> bool {
        self.animations
            .output_requires_composition(output_name, frames)
    }

    pub(crate) fn record_animation_output_submitted(
        &mut self,
        output_name: &str,
        frames: &crate::animation::AnimationFrameSet,
    ) {
        self.animations.record_submitted(output_name, frames);
    }

    pub(crate) fn record_animation_render_failure(&mut self, output_name: &str) {
        self.animations.record_render_failure(output_name);
        // Renderer-owned transition textures and the submitted projection are
        // no longer trustworthy after a failed frame. The logical target is
        // already authoritative, so settle every live projection and retain
        // only the bounded cleanup damage.
        self.animations.settle_all();
    }

    pub(crate) fn cancel_animations(&mut self) {
        self.animations.cancel_all();
        self.closing_presentations.clear();
    }

    pub(crate) fn cancel_x11_close_animations(&mut self) {
        let transitions = self
            .closing_presentations
            .iter()
            .filter(|closing| closing.x11)
            .filter_map(ClosingPresentation::transition)
            .collect::<Vec<_>>();
        for transition in transitions {
            self.animations.cancel(transition);
        }
        self.closing_presentations.retain(|closing| !closing.x11);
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

    pub(crate) fn special_workspace_views(&self) -> Vec<crate::desktop::ViewId> {
        self.desktop.special_workspace_views()
    }

    pub(crate) fn replace_special_config(&mut self, config: sweets_config::SpecialConfig) {
        let color: Color32F = config.dim().as_f32().into();
        if self.special_dim != color {
            self.special_dim = color;
            self.special_dim_commit.increment();
        }
    }

    pub(crate) fn sync_output_topology(&mut self, outputs: Vec<OutputDescriptor>) {
        let output_names = outputs
            .iter()
            .map(|output| output.name().to_owned())
            .collect::<Vec<_>>();
        let removed_closing = self
            .closing_presentations
            .iter()
            .filter(|closing| !output_names.contains(&closing.output_name))
            .filter_map(|closing| closing.transition())
            .collect::<Vec<_>>();
        for transition in removed_closing {
            self.animations.cancel(transition);
        }
        self.closing_presentations
            .retain(|closing| output_names.contains(&closing.output_name));
        self.animations.retain_outputs(&output_names);
        let coordinates = x11::X11CoordinateSpace::from_outputs(&outputs);
        if coordinates != self.x11_coordinates {
            self.x11_coordinates = coordinates;
            self.sync_unmanaged_x11_coordinates(coordinates);
            for view in &mut self.views {
                view.set_x11_coordinates(coordinates);
            }
        }
        self.desktop.sync_outputs(outputs);
    }

    pub(crate) fn finish_output_sync(&mut self, work_areas: &[(String, LayoutRect)]) {
        self.desktop.set_output_work_areas(work_areas);
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
    }

    pub(crate) fn update_work_areas(&mut self, work_areas: &[(String, LayoutRect)]) -> bool {
        if !self.desktop.set_output_work_areas(work_areas) {
            return false;
        }
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn set_workspace_rules(&mut self, rules: &[sweets_config::WorkspaceRule]) {
        self.desktop.set_workspace_rules(rules);
    }

    pub(crate) fn replace_workspace_rules(
        &mut self,
        rules: &[sweets_config::WorkspaceRule],
    ) -> bool {
        if !self.desktop.replace_workspace_rules(rules) {
            return false;
        }
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn focus_toplevel(&mut self, surface: &WlSurface) -> Option<KeyboardFocusChange> {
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
        let shared_slot = focus_changes_presentation(self.desktop.layout_for_view(id));
        if shared_slot {
            self.capture_resize_presentation();
        }
        self.clear_unmanaged_x11_focus();
        if !self.desktop.focus(id) {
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
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(surface) = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
            .map(|view| view.root_surface().clone())
        else {
            return (false, None);
        };
        self.activate_toplevel(&surface)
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
                && view.x11_surface().is_none_or(|surface| {
                    x11::X11FocusIntent::from_icccm(surface.input_model(), surface.window_type())
                        .accepts_automatic_focus()
                })
        });
        if focusable {
            self.focus_toplevel(surface)
        } else {
            self.deliver_keyboard_focus()
        }
    }

    pub(crate) fn activate_toplevel(
        &mut self,
        surface: &WlSurface,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, None);
        };
        let Some(workspace) = self.desktop.workspace_for_view(id) else {
            return (false, None);
        };
        let was_minimized = self.desktop.is_minimized(id);
        let was_hidden = self.desktop.is_mapped(id) && !self.desktop.is_visible(id);
        let shared_slot = focus_changes_presentation(self.desktop.layout_for_view(id));
        if was_minimized || was_hidden || shared_slot {
            self.capture_resize_presentation();
        }
        let restored = self.desktop.set_minimized(id, false);
        let switched = if let Some(workspace) = workspace.numbered() {
            self.desktop.switch_workspace(workspace)
        } else {
            self.desktop.show_special_workspace()
        };
        let focused = self.desktop.focus(id);
        if restored || (was_hidden && switched) || (shared_slot && focused) {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        } else {
            if was_minimized || was_hidden || shared_slot {
                self.finish_resize_transactions();
            }
            if switched || focused {
                self.sync_toplevel_configures();
                self.reconfigure_popups_for_output();
            }
        }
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

    pub(crate) fn close_focused(&self) -> bool {
        let Some(focused) = self.desktop.focused() else {
            return false;
        };
        let Some(view) = self.views.iter().find(|view| view.id() == focused) else {
            return false;
        };
        view.send_close();
        true
    }

    pub(crate) fn close_toplevel(&self, surface: &WlSurface) -> bool {
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface && self.desktop.is_mapped(view.id()))
        else {
            return false;
        };
        view.send_close();
        true
    }

    pub(crate) fn close_toplevel_by_id(&self, id: ViewId) -> bool {
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
        else {
            return false;
        };
        view.send_close();
        true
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

    pub(crate) fn toplevel_snapshots(&self) -> Vec<ToplevelSnapshot> {
        self.views
            .iter()
            .filter_map(|view| self.toplevel_snapshot_for(view))
            .collect()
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
            surface: view.root_surface().clone(),
            kind: view.kind(),
            title: metadata.title,
            app_id: metadata.app_id,
            class: metadata.class,
            instance: metadata.instance,
            active: self.desktop.focused() == Some(view.id()) && self.desktop.is_visible(view.id()),
            maximized: self.desktop.is_maximized(view.id()),
            minimized: self.desktop.is_minimized(view.id()),
            fullscreen: self.desktop.is_fullscreen(view.id()),
            floating: self.desktop.is_floating(view.id()),
            urgent: self.desktop.is_urgent(view.id()),
            workspace,
            output_name: (!self.desktop.is_minimized(view.id()))
                .then(|| {
                    workspace.numbered().map_or_else(
                        || {
                            self.desktop
                                .special_workspace_output_name()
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
        let shared_slot = self
            .desktop
            .focused()
            .is_some_and(|id| focus_changes_presentation(self.desktop.layout_for_view(id)));
        if shared_slot {
            self.capture_resize_presentation();
        }
        if self.desktop.cycle_focus(direction) {
            if shared_slot {
                self.stage_resize_transaction();
                self.sync_toplevel_configures();
            } else {
                self.sync_toplevel_configures();
            }
        } else if shared_slot {
            self.finish_resize_transactions();
        }
        self.deliver_keyboard_focus()
    }

    pub(crate) fn focus_direction(&mut self, direction: Direction) -> Option<KeyboardFocusChange> {
        let geometry = self.committed_tiled_geometry();
        let shared_slot = self
            .desktop
            .focused()
            .is_some_and(|id| focus_changes_presentation(self.desktop.layout_for_view(id)));
        if shared_slot {
            self.capture_resize_presentation();
        }
        if self
            .desktop
            .focus_direction(direction, &geometry, self.focus_cross_monitor)
        {
            if shared_slot {
                self.stage_resize_transaction();
            }
            self.sync_toplevel_configures();
        } else if shared_slot {
            self.finish_resize_transactions();
        }
        self.deliver_keyboard_focus()
    }

    pub(crate) fn focus_output(&mut self, direction: Direction) -> Option<KeyboardFocusChange> {
        self.capture_resize_presentation();
        if self.desktop.focus_output(direction) {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        } else {
            self.finish_resize_transactions();
        }
        self.deliver_keyboard_focus()
    }

    pub(crate) fn focus_output_at(
        &mut self,
        location: (f64, f64),
    ) -> (Option<KeyboardFocusChange>, bool) {
        let output_changed = self.desktop.select_output_at(location);
        if output_changed {
            self.sync_toplevel_configures();
        }
        (self.deliver_keyboard_focus(), output_changed)
    }

    pub(crate) fn move_focused_to_output(
        &mut self,
        direction: Direction,
    ) -> Option<KeyboardFocusChange> {
        self.capture_resize_presentation();
        if !self.desktop.move_focused_to_output(direction) {
            self.finish_resize_transactions();
            return self.deliver_keyboard_focus();
        }
        self.stage_resize_transaction();
        self.deliver_keyboard_focus()
    }

    pub(crate) fn move_toplevel_to_output(
        &mut self,
        id: ViewId,
        direction: Direction,
    ) -> (bool, Option<KeyboardFocusChange>) {
        self.capture_resize_presentation();
        if !self.desktop.move_view_to_output(id, direction) {
            self.finish_resize_transactions();
            return (false, self.deliver_keyboard_focus());
        }
        self.stage_resize_transaction();
        (true, self.deliver_keyboard_focus())
    }

    pub(crate) fn move_toplevel_to_output_id(
        &mut self,
        id: ViewId,
        output_name: &str,
    ) -> (Option<bool>, Option<KeyboardFocusChange>) {
        self.capture_resize_presentation();
        let changed = self.desktop.move_view_to_output_name(id, output_name);
        if changed == Some(true) {
            self.stage_resize_transaction();
        } else {
            self.finish_resize_transactions();
        }
        (changed, self.deliver_keyboard_focus())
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

    pub(crate) fn move_focused(&mut self, direction: Direction) -> bool {
        let geometry = self.committed_tiled_geometry();
        self.capture_resize_presentation();
        if !self
            .desktop
            .move_focused(direction, &geometry, self.move_cross_monitor)
        {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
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
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn cycle_layout(&mut self, direction: CycleDirection) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.cycle_layout(direction) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn reset_layout(&mut self, scope: LayoutResetScope) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.reset_layout(scope) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn set_layout(&mut self, layout: sweets_config::LayoutKind) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.set_layout(layout) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn toggle_focused_floating(&mut self) -> bool {
        let Some(focused) = self.desktop.focused() else {
            return false;
        };
        let preferred_size = self
            .views
            .iter()
            .find(|view| view.id() == focused)
            .and_then(View::committed_size)
            .unwrap_or((640, 480));
        let border = i32::from(self.border.width()).saturating_mul(2);
        let preferred_size = (
            preferred_size.0.saturating_add(border),
            preferred_size.1.saturating_add(border),
        );
        self.capture_resize_presentation();
        if !self.desktop.toggle_focused_floating(preferred_size) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn set_toplevel_floating(&mut self, id: ViewId, floating: bool) -> bool {
        let preferred_size = self
            .views
            .iter()
            .find(|view| view.id() == id && self.desktop.is_mapped(id))
            .and_then(View::committed_size)
            .unwrap_or((640, 480));
        let border = i32::from(self.border.width()).saturating_mul(2);
        let preferred_size = (
            preferred_size.0.saturating_add(border),
            preferred_size.1.saturating_add(border),
        );
        self.capture_resize_presentation();
        if !self.desktop.set_view_floating(id, floating, preferred_size) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        true
    }

    pub(crate) fn switch_workspace(&mut self, workspace: WorkspaceId) -> WorkspaceActionOutcome {
        self.capture_resize_presentation();
        let switched = self.desktop.switch_workspace(workspace);
        if switched {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            if !self.resize_transactions.is_active() {
                self.reconfigure_popups_for_output();
            }
            info!(workspace = workspace.number(), "switched workspace");
        } else {
            self.finish_resize_transactions();
        }
        WorkspaceActionOutcome {
            focus: self.deliver_keyboard_focus(),
            switched,
        }
    }

    pub(crate) fn move_focused_to_workspace(
        &mut self,
        workspace: WorkspaceId,
    ) -> WorkspaceActionOutcome {
        self.capture_resize_presentation();
        if !self
            .desktop
            .move_focused_to_workspace(workspace, self.workspace_move_follow)
        {
            self.finish_resize_transactions();
            return WorkspaceActionOutcome {
                focus: self.deliver_keyboard_focus(),
                switched: false,
            };
        }
        self.stage_resize_transaction();
        info!(
            workspace = workspace.number(),
            "moved focused XDG toplevel to workspace"
        );
        WorkspaceActionOutcome {
            focus: self.deliver_keyboard_focus(),
            switched: self.workspace_move_follow,
        }
    }

    pub(crate) fn move_toplevel_to_workspace(
        &mut self,
        id: ViewId,
        workspace: WorkspaceId,
    ) -> (bool, Option<KeyboardFocusChange>) {
        self.capture_resize_presentation();
        if !self.desktop.move_view_to_workspace(id, workspace) {
            self.finish_resize_transactions();
            return (false, self.deliver_keyboard_focus());
        }
        self.stage_resize_transaction();
        info!(
            view = id.number(),
            workspace = workspace.number(),
            "moved targeted toplevel to workspace"
        );
        (true, self.deliver_keyboard_focus())
    }

    pub(crate) fn toggle_special_workspace(&mut self) -> WorkspaceActionOutcome {
        self.capture_resize_presentation();
        let switched = self.desktop.toggle_special_workspace();
        if switched {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            if !self.resize_transactions.is_active() {
                self.reconfigure_popups_for_output();
            }
            info!(
                visible = self.desktop.special_workspace_visible(),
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

    pub(crate) fn move_focused_to_special_workspace(&mut self) -> WorkspaceActionOutcome {
        self.capture_resize_presentation();
        let switched = self.desktop.move_focused_to_special_workspace();
        if switched {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
            info!("moved focused toplevel to special workspace");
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
            .is_some_and(|view| self.desktop.is_visible(view.id()))
            || self.popup_root_view(surface).is_some_and(|view_id| {
                self.popup_is_mapped(surface) && self.desktop.is_visible(view_id)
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

    pub(crate) fn x11_surface_for_root(&self, root: &WlSurface) -> Option<X11Surface> {
        self.views
            .iter()
            .find(|view| view.root_surface() == root)
            .and_then(View::x11_surface)
            .or_else(|| self.unmanaged_x11_surface_for_root(root))
    }

    pub(crate) fn repair_keyboard_focus(&mut self) -> Option<KeyboardFocusChange> {
        let previous = self.desktop.focused();
        self.desktop.repair_focus();
        if previous != self.desktop.focused() {
            self.sync_toplevel_configures();
        }
        self.deliver_keyboard_focus()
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

fn focus_changes_presentation(layout: Option<sweets_config::LayoutKind>) -> bool {
    matches!(
        layout,
        Some(sweets_config::LayoutKind::Monocle | sweets_config::LayoutKind::Deck)
    )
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
