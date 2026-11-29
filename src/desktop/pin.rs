use tracing::debug;

use super::{
    DesktopState, OutputId, ViewId, ViewLifecycle, ViewMode, ViewPresentation, ViewRecord,
    WorkspaceRef,
};

/// what one pin request did, so its caller can report a refusal it cannot see
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PinOutcome {
    Pinned,
    Unpinned,
    Unchanged,
    NotFloating,
    Covering,
    Special,
    Scratchpad,
    NoOutput,
    Unknown,
}

impl PinOutcome {
    /// whether the request changed the view's pin
    pub(crate) const fn changed(self) -> bool {
        matches!(self, Self::Pinned | Self::Unpinned)
    }

    /// stable diagnostic name
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Unpinned => "unpinned",
            Self::Unchanged => "unchanged",
            Self::NotFloating => "not floating",
            Self::Covering => "covering its workspace",
            Self::Special => "on the special workspace",
            Self::Scratchpad => "on a scratchpad; release it before pinning",
            Self::NoOutput => "on no live output",
            Self::Unknown => "not a known view",
        }
    }
}

impl ViewRecord {
    pub(super) fn active_pin(&self) -> Option<OutputId> {
        self.pin
            .filter(|_| self.presentation == ViewPresentation::Normal)
    }
}

impl DesktopState {
    /// whether this view is carried onto every numbered workspace its output shows
    pub(crate) fn is_pinned(&self, id: ViewId) -> bool {
        self.view(id).and_then(ViewRecord::active_pin).is_some()
    }

    pub(crate) fn has_suspended_pin(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.pin.is_some() && view.active_pin().is_none())
    }

    /// sets one view's pin, refusing the states a pin cannot describe
    pub(crate) fn set_view_pinned(&mut self, id: ViewId, pinned: bool) -> PinOutcome {
        let Some(view) = self.view(id) else {
            return PinOutcome::Unknown;
        };
        if !pinned {
            if view.pin.is_none() {
                return PinOutcome::Unchanged;
            }
            self.clear_pin(id);
            return PinOutcome::Unpinned;
        }
        if view.active_pin().is_some() {
            return PinOutcome::Unchanged;
        }
        if view.mode != ViewMode::Floating {
            return PinOutcome::NotFloating;
        }
        if view.presentation != ViewPresentation::Normal {
            return PinOutcome::Covering;
        }
        if view.workspace.is_scratchpad() {
            return PinOutcome::Scratchpad;
        }
        if view.workspace.is_special() {
            return PinOutcome::Special;
        }
        let Some(output) = self.pin_output_for_view(id) else {
            return PinOutcome::NoOutput;
        };
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.pin = Some(output);
        }
        PinOutcome::Pinned
    }

    /// drops one view's pin without reporting an outcome
    pub(crate) fn clear_pin(&mut self, id: ViewId) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.pin = None;
        }
    }

    /// the output a pin on this view would anchor to: the one showing its
    /// workspace, else that workspace's remembered home, else the selection
    fn pin_output_for_view(&self, id: ViewId) -> Option<OutputId> {
        let workspace = self.view(id)?.workspace;
        let live = |output: OutputId| self.is_live_output(output).then_some(output);
        self.output_id_for_workspace(workspace)
            .and_then(live)
            .or_else(|| {
                self.workspace(workspace)
                    .and_then(|workspace| workspace.home_output)
                    .and_then(live)
            })
            .or_else(|| self.selected_output.and_then(live))
            .or_else(|| self.outputs.first().map(|output| output.id))
    }

    fn is_live_output(&self, output: OutputId) -> bool {
        self.outputs.iter().any(|live| live.id == output)
    }

    /// carries every pinned view onto the workspace its output currently shows
    pub(crate) fn carry_pinned_views(&mut self) {
        let pinned: Vec<(ViewId, OutputId)> = self
            .views
            .iter()
            .filter_map(|view| view.active_pin().map(|output| (view.id, output)))
            .collect();
        for (id, anchor) in pinned {
            self.carry_pin(id, anchor);
        }
    }

    /// rejoins the anchor's current workspace inside the existing cover transaction
    pub(super) fn restore_pin(&mut self, id: ViewId) {
        let Some(anchor) = self
            .view(id)
            .filter(|view| view.lifecycle == ViewLifecycle::Mapped)
            .and_then(ViewRecord::active_pin)
        else {
            return;
        };
        if let Some(target) = self.carry_pin(id, anchor) {
            self.retile_workspace(target);
        }
        if self.is_pinned(id) {
            debug!(?id, workspace = ?self.workspace_for_view(id), "restored window pin after leaving its cover");
        }
    }

    fn carry_pin(&mut self, id: ViewId, anchor: OutputId) -> Option<WorkspaceRef> {
        let anchor = self.live_anchor(id, anchor)?;
        let target = self
            .outputs
            .iter()
            .find(|output| output.id == anchor)?
            .workspace?;
        let target = WorkspaceRef::Numbered(target);
        let source = self.workspace_for_view(id)?;
        if source == target {
            return None;
        }
        self.carry_pinned_view(id, source, target);
        Some(target)
    }

    /// one pin's anchor, replaced in place when the output it names is gone
    fn live_anchor(&mut self, id: ViewId, anchor: OutputId) -> Option<OutputId> {
        if self.is_live_output(anchor) {
            return Some(anchor);
        }
        let Some(replacement) = self.pin_output_for_view(id) else {
            debug!(
                ?id,
                "pin dropped: its output is gone and no live one holds it"
            );
            self.clear_pin(id);
            return None;
        };
        debug!(?id, "pin re-homed: the output holding it disappeared");
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.pin = Some(replacement);
        }
        Some(replacement)
    }

    /// re-anchors a pinned view after an explicit move placed it elsewhere
    pub(super) fn rehome_pin(
        &mut self,
        id: ViewId,
        target: WorkspaceRef,
        target_output: Option<OutputId>,
    ) {
        if self.view(id).is_none_or(|view| view.pin.is_none()) {
            return;
        }
        let anchor = target
            .numbered()
            .is_some()
            .then_some(target_output)
            .flatten()
            .filter(|output| self.outputs.iter().any(|live| live.id == *output));
        match anchor {
            Some(output) => {
                debug!(?id, "pin re-homed to the output the view moved to");
                if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                    view.pin = Some(output);
                }
            }
            None => {
                debug!(?id, "pin cleared: the view left every output that held it");
                self.clear_pin(id);
            }
        }
    }

    /// moves one pinned view between two workspaces of the same output
    fn carry_pinned_view(&mut self, id: ViewId, source: WorkspaceRef, target: WorkspaceRef) {
        self.remove_from_workspace(source, id);
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.workspace = target;
        }
        if let Some(workspace) = self.workspace_mut(target) {
            workspace.floating_stack.push(id);
        }
        self.repair_workspace_focus(source);
    }
}

#[cfg(test)]
mod tests {
    use super::PinOutcome;
    use crate::desktop::{
        DesktopState, Direction, OutputDescriptor, ViewId, ViewPresentation, WorkspaceId,
    };
    use crate::layout::LayoutRect;

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).expect("valid workspace number")
    }

    fn two_output_desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        desktop
    }

    fn floating_view(desktop: &mut DesktopState) -> ViewId {
        let id = desktop.create_view(true).expect("view");
        assert!(desktop.map_view(id));
        id
    }

    #[test]
    fn a_pinned_view_is_carried_onto_every_workspace_its_output_shows() {
        let mut desktop = two_output_desktop();
        assert!(desktop.switch_workspace(workspace(3)));
        let resident = floating_view(&mut desktop);
        assert!(desktop.switch_workspace(workspace(1)));

        let pinned = floating_view(&mut desktop);
        let ordinary = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(pinned, true), PinOutcome::Pinned);
        assert_eq!(desktop.set_view_pinned(pinned, true), PinOutcome::Unchanged);

        assert!(desktop.set_urgent(pinned));
        assert!(
            desktop
                .workspace_snapshot(1, None)
                .expect("workspace")
                .expect("one")
                .urgent
        );
        assert!(desktop.switch_workspace(workspace(3)));
        assert!(
            desktop
                .workspace_snapshot(3, None)
                .expect("workspace")
                .expect("three")
                .urgent
        );
        assert!(!desktop.is_visible(ordinary));
        assert!(desktop.is_visible(pinned));
        assert_eq!(
            desktop.workspace_for_view(pinned),
            Some(workspace(3).into())
        );
        assert!(desktop.stacking_top_to_bottom().any(|id| id == pinned));
        assert_eq!(desktop.focused(), Some(resident));

        assert!(desktop.switch_workspace(workspace(1)));
        assert!(desktop.is_visible(pinned));
        assert!(desktop.is_visible(ordinary));
        assert_eq!(
            desktop.workspace_for_view(pinned),
            Some(workspace(1).into())
        );
    }

    #[test]
    fn a_switch_that_only_reselects_an_output_carries_nothing() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        let home = desktop.workspace_for_view(view);

        assert!(desktop.switch_workspace(workspace(2)));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert_eq!(desktop.workspace_for_view(view), home);
        assert_eq!(desktop.output_name_for_view(view), Some("left"));
    }

    #[test]
    fn unpinning_leaves_the_view_on_the_workspace_it_was_carried_to() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(desktop.set_view_pinned(view, false), PinOutcome::Unpinned);
        assert_eq!(desktop.set_view_pinned(view, false), PinOutcome::Unchanged);

        assert_eq!(desktop.workspace_for_view(view), Some(workspace(3).into()));
        assert!(desktop.switch_workspace(workspace(1)));
        assert!(!desktop.is_visible(view));
    }

    #[test]
    fn only_an_ordinary_floating_view_can_be_pinned() {
        let mut desktop = two_output_desktop();
        let tiled = desktop.create_view(false).expect("view");
        assert!(desktop.map_view(tiled));
        assert_eq!(
            desktop.set_view_pinned(tiled, true),
            PinOutcome::NotFloating
        );
        assert!(!desktop.is_pinned(tiled));

        let covering = floating_view(&mut desktop);
        assert!(desktop.set_maximized(covering, true));
        assert_eq!(
            desktop.set_view_pinned(covering, true),
            PinOutcome::Covering
        );
        assert!(!desktop.is_pinned(covering));

        assert!(desktop.set_maximized(covering, false));
        let special = floating_view(&mut desktop);
        desktop.focus(special);
        assert_eq!(desktop.focused(), Some(special));
        assert!(desktop.move_focused_to_special_workspace(&sweets_config::SpecialName::default()));
        assert_eq!(desktop.set_view_pinned(special, true), PinOutcome::Special);

        let outputless = floating_view(&mut desktop);
        desktop.sync_outputs(Vec::new());
        assert_eq!(
            desktop.set_view_pinned(outputless, true),
            PinOutcome::NoOutput
        );
        assert_eq!(
            desktop.set_view_pinned(outputless, false),
            PinOutcome::Unchanged
        );
        assert!(desktop.remove_view(outputless));
        assert_eq!(
            desktop.set_view_pinned(outputless, true),
            PinOutcome::Unknown
        );
    }

    #[test]
    fn a_pin_suspends_through_both_covers_and_returns_to_its_original_output() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        // a client's own fullscreen request must never be silently denied
        assert!(desktop.set_presentation(view, ViewPresentation::Fullscreen));
        assert!(!desktop.is_pinned(view));
        let home = desktop.workspace_for_view(view);
        assert!(desktop.switch_workspace(workspace(4)));
        assert_eq!(desktop.workspace_for_view(view), home);
        assert!(desktop.switch_workspace(workspace(2)));

        assert!(desktop.set_maximized(view, true));
        assert!(!desktop.is_pinned(view));
        assert!(desktop.set_maximized(view, false));
        assert!(desktop.is_pinned(view));
        assert_eq!(desktop.output_name_for_view(view), Some("left"));
        assert_eq!(desktop.workspace_for_view(view), Some(workspace(4).into()));
        assert!(desktop.is_visible(view));
        assert!(desktop.set_view_floating(view, false, (400, 300)));
        assert!(!desktop.is_pinned(view));
    }

    #[test]
    fn explicit_unpin_and_unmap_discard_a_suspended_pin() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        assert!(desktop.set_maximized(view, true));
        assert_eq!(desktop.set_view_pinned(view, false), PinOutcome::Unpinned);
        assert!(desktop.set_maximized(view, false));
        assert!(!desktop.is_pinned(view));

        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        assert!(desktop.set_maximized(view, true));
        assert!(desktop.unmap_view(view));
        assert!(desktop.map_view(view));
        assert!(!desktop.is_pinned(view));
    }

    #[test]
    fn superseding_a_cover_restores_its_pin_even_when_its_workspace_is_hidden() {
        let mut desktop = two_output_desktop();
        let pinned = floating_view(&mut desktop);
        let other = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(pinned, true), PinOutcome::Pinned);
        assert!(desktop.set_maximized(pinned, true));
        assert!(desktop.switch_workspace(workspace(4)));
        assert!(desktop.set_maximized(other, true));
        assert!(desktop.is_pinned(pinned));
        assert_eq!(
            desktop.workspace_for_view(pinned),
            Some(workspace(4).into())
        );
        assert!(desktop.is_visible(pinned));
    }

    #[test]
    fn a_minimized_pinned_view_stays_hidden_and_is_carried_with_its_output() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        assert!(desktop.set_minimized(view, true));

        assert!(desktop.switch_workspace(workspace(4)));
        assert!(!desktop.is_visible(view));
        assert!(desktop.is_pinned(view));
        assert_eq!(desktop.workspace_for_view(view), Some(workspace(4).into()));

        assert!(desktop.set_minimized(view, false));
        assert!(desktop.is_visible(view));
    }

    #[test]
    fn moving_a_pinned_view_to_another_output_re_homes_its_pin() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        assert_eq!(desktop.output_name_for_view(view), Some("left"));

        assert!(desktop.move_view_to_output(view, Direction::Right));
        assert!(desktop.is_pinned(view));
        assert_eq!(desktop.output_name_for_view(view), Some("right"));

        // the pin now follows the destination output, not the source. Switching
        // the source output's workspace must not drag the view back
        let carried = desktop.workspace_for_view(view);
        assert!(desktop.switch_workspace(workspace(5)));
        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        assert_eq!(desktop.workspace_for_view(view), carried);
    }

    #[test]
    fn a_pin_drops_when_its_output_disappears_and_nothing_replaces_it() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert!(desktop.move_view_to_output(view, Direction::Right));
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        assert_eq!(desktop.output_name_for_view(view), Some("right"));

        desktop.sync_outputs(vec![OutputDescriptor::test(
            "left",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        // the pin re-anchors to the surviving output and carries the view onto
        // what that output shows, rather than stranding it with the monitor
        assert!(desktop.is_pinned(view));
        assert_eq!(desktop.output_name_for_view(view), Some("left"));
        assert!(desktop.is_visible(view));
        assert!(desktop.switch_workspace(workspace(6)));
        assert!(desktop.is_visible(view));

        desktop.sync_outputs(Vec::new());
        assert!(!desktop.is_pinned(view));
    }

    #[test]
    fn moving_a_pinned_view_into_the_special_workspace_clears_its_pin() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);

        assert!(desktop.move_focused_to_special_workspace(&sweets_config::SpecialName::default()));
        assert!(desktop.special_workspace_contains(view));
        assert!(!desktop.is_pinned(view));

        assert!(desktop.switch_workspace(workspace(3)));
        assert!(desktop.special_workspace_contains(view));
    }

    #[test]
    fn destroying_a_pinned_view_leaves_no_pin_behind() {
        let mut desktop = two_output_desktop();
        let view = floating_view(&mut desktop);
        assert_eq!(desktop.set_view_pinned(view, true), PinOutcome::Pinned);
        assert!(desktop.remove_view(view));

        assert!(!desktop.is_pinned(view));
        assert!(desktop.switch_workspace(workspace(2)));
        assert!(desktop.stacking_top_to_bottom().all(|id| id != view));
    }
}
