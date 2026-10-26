use std::{sync::Arc, time::Instant};

use smithay::backend::input::{KeyState, Keycode};
use sweets_config::BindingModifiers;

use super::{Action, DispatchedAction, ShortcutState, TapCandidate};

#[cfg(test)]
mod tests;

pub(crate) enum HoldTimerUpdate {
    Unchanged,
    Cancel,
    Schedule { revision: u64, deadline: Instant },
}

pub(in crate::input) struct PendingHold {
    pub(in crate::input) context: TapCandidate,
    pub(in crate::input) mode: usize,
    pub(in crate::input) node: usize,
    pub(in crate::input) modifiers: Option<BindingModifiers>,
    pub(in crate::input) deadline: Instant,
    pub(in crate::input) short: Arc<[Action]>,
    pub(in crate::input) long: Arc<[Action]>,
}

pub(in crate::input) struct HoldDispatch {
    pub(in crate::input) mode: usize,
    pub(in crate::input) node: usize,
    pub(in crate::input) actions: Arc<[Action]>,
}

pub(in crate::input) struct BindingHoldState {
    pending: Option<PendingHold>,
    revision: u64,
    update: HoldTimerUpdate,
}

impl Default for BindingHoldState {
    fn default() -> Self {
        Self {
            pending: None,
            revision: 0,
            update: HoldTimerUpdate::Unchanged,
        }
    }
}

impl BindingHoldState {
    pub(in crate::input) fn start(&mut self, pending: PendingHold) {
        self.revision = self.revision.wrapping_add(1);
        self.update = HoldTimerUpdate::Schedule {
            revision: self.revision,
            deadline: pending.deadline,
        };
        self.pending = Some(pending);
    }

    pub(in crate::input) fn pending(&self) -> Option<&PendingHold> {
        self.pending.as_ref()
    }

    pub(in crate::input) fn cancel(&mut self) {
        if self.pending.take().is_some() {
            self.update = HoldTimerUpdate::Cancel;
        }
    }

    pub(in crate::input) fn take_update(&mut self) -> HoldTimerUpdate {
        std::mem::replace(&mut self.update, HoldTimerUpdate::Unchanged)
    }

    pub(in crate::input) fn key(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        modifiers: Option<BindingModifiers>,
        locked: bool,
        inhibited: bool,
        now: Instant,
    ) -> Option<HoldDispatch> {
        let pending = self.pending.as_ref()?;
        if modifiers != pending.modifiers
            || locked
            || inhibited != pending.context.inhibited
            || (state == KeyState::Pressed && keycode != pending.context.keycode)
        {
            self.cancel();
            return None;
        }
        if state != KeyState::Released || keycode != pending.context.keycode {
            return None;
        }
        let pending = self.pending.take()?;
        self.update = HoldTimerUpdate::Cancel;
        Some(HoldDispatch {
            mode: pending.mode,
            node: pending.node,
            actions: if now >= pending.deadline {
                pending.long
            } else {
                pending.short
            },
        })
    }

    pub(in crate::input) fn tick(&mut self, revision: u64, now: Instant) -> Option<HoldDispatch> {
        if revision != self.revision || now < self.pending.as_ref()?.deadline {
            return None;
        }
        let pending = self.pending.take()?;
        Some(HoldDispatch {
            mode: pending.mode,
            node: pending.node,
            actions: pending.long,
        })
    }
}

impl ShortcutState {
    pub(in crate::input) fn hold_tick(
        &mut self,
        revision: u64,
        now: Instant,
    ) -> Option<DispatchedAction> {
        let dispatch = self.hold.tick(revision, now)?;
        self.dispatch_hold(dispatch, now)
    }

    pub(super) fn dispatch_hold(
        &mut self,
        dispatch: HoldDispatch,
        now: Instant,
    ) -> Option<DispatchedAction> {
        let node = self
            .modes
            .get_mut(dispatch.mode)?
            .nodes
            .get_mut(dispatch.node)?;
        if !node.try_run(now) {
            return None;
        }
        DispatchedAction::from_actions(dispatch.actions, false)
    }
}
