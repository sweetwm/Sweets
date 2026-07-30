use std::time::Duration;

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1,
        wayland_server::Resource,
    },
    utils::{Logical, Size},
    wayland::session_lock::{LockSurface, SessionLockManagerState, SessionLocker},
};

use super::State;
use output::LockOutput;

mod handler;
mod output;
mod scene;
#[cfg(test)]
mod tests;

const LOCK_SURFACE_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
enum LockPhase {
    #[default]
    Unlocked,
    WaitingForSurfaces,
    Locking,
    Locked,
    Abandoned,
}

impl LockPhase {
    fn is_secure(self) -> bool {
        matches!(self, Self::Locking | Self::Locked | Self::Abandoned)
    }

    fn pending_owner_lost(self) -> Option<(Self, LockPrune)> {
        match self {
            Self::WaitingForSurfaces => Some((Self::Unlocked, LockPrune::Cancelled)),
            Self::Locking => Some((Self::Abandoned, LockPrune::Abandoned)),
            _ => None,
        }
    }

    fn confirmed_owner_lost(self) -> Option<(Self, LockPrune)> {
        (self == Self::Locked).then_some((Self::Abandoned, LockPrune::Abandoned))
    }
}

pub(in crate::protocol) struct SessionLock {
    manager: SessionLockManagerState,
    phase: LockPhase,
    confirmation: Option<SessionLocker>,
    lock: Option<ExtSessionLockV1>,
    outputs: Vec<LockOutput>,
    generation: u64,
    deadline_request: Option<u64>,
}

impl SessionLock {
    pub(in crate::protocol) fn new(
        display: &smithay::reexports::wayland_server::DisplayHandle,
    ) -> Self {
        Self {
            manager: SessionLockManagerState::new::<State, _>(
                display,
                super::security::client_is_unrestricted,
            ),
            phase: LockPhase::Unlocked,
            confirmation: None,
            lock: None,
            outputs: Vec::new(),
            generation: 0,
            deadline_request: None,
        }
    }

    fn is_secure(&self) -> bool {
        self.phase.is_secure()
    }

    fn request(&mut self, confirmation: SessionLocker) -> LockRequest {
        if matches!(
            self.phase,
            LockPhase::WaitingForSurfaces | LockPhase::Locking
        ) {
            return LockRequest::Rejected;
        }
        if self.phase == LockPhase::Locked && self.lock.as_ref().is_some_and(Resource::is_alive) {
            return LockRequest::Rejected;
        }
        if matches!(self.phase, LockPhase::Locked | LockPhase::Abandoned) {
            self.clear_surfaces();
            let lock = confirmation.ext_session_lock().clone();
            confirmation.lock();
            self.lock = Some(lock);
            self.phase = LockPhase::Locked;
            return LockRequest::Replaced;
        }

        self.generation = self.generation.wrapping_add(1);
        self.confirmation = Some(confirmation);
        self.lock = None;
        self.phase = LockPhase::WaitingForSurfaces;
        self.deadline_request = Some(self.generation);
        if self.outputs.is_empty() {
            LockRequest::BeginSecure
        } else {
            LockRequest::Waiting
        }
    }

    fn begin_locking(&mut self) -> bool {
        if self.phase != LockPhase::WaitingForSurfaces {
            return false;
        }
        self.phase = LockPhase::Locking;
        self.deadline_request = None;
        for output in &mut self.outputs {
            output.secure_presented = false;
        }
        true
    }

    fn handle_timeout(&mut self, generation: u64) -> bool {
        generation == self.generation && self.phase == LockPhase::WaitingForSurfaces
    }

    fn surfaces_ready(&self) -> bool {
        self.phase == LockPhase::WaitingForSurfaces
            && self.outputs.iter().all(LockOutput::surface_mapped)
    }

    fn presented(&mut self, output: &Output) -> bool {
        if !self.is_secure() {
            return false;
        }
        if let Some(lock_output) = self
            .outputs
            .iter_mut()
            .find(|known| known.output == *output)
        {
            lock_output.secure_presented = true;
        }
        self.confirm_if_secure()
    }

    fn output_power_changed(&mut self, output_name: &str, powered: bool) -> bool {
        if self.phase != LockPhase::Locking {
            return false;
        }
        if let Some(output) = self
            .outputs
            .iter_mut()
            .find(|output| output.output.name() == output_name)
        {
            output.secure_presented = !powered;
        }
        self.confirm_if_secure()
    }

    fn confirm_if_secure(&mut self) -> bool {
        if self.phase != LockPhase::Locking
            || !all_secure(self.outputs.iter().map(|output| output.secure_presented))
        {
            return false;
        }
        let Some(confirmation) = self.confirmation.take() else {
            self.phase = LockPhase::Abandoned;
            return false;
        };
        let lock = confirmation.ext_session_lock().clone();
        confirmation.lock();
        self.lock = Some(lock);
        self.phase = LockPhase::Locked;
        true
    }

    fn unlock(&mut self) -> bool {
        if self.phase != LockPhase::Locked {
            return false;
        }
        self.phase = LockPhase::Unlocked;
        self.confirmation = None;
        self.lock = None;
        self.deadline_request = None;
        self.clear_surfaces();
        for output in &mut self.outputs {
            output.secure_presented = false;
        }
        true
    }

    fn prune_dead(&mut self) -> LockPrune {
        let dead_pending = self
            .confirmation
            .as_ref()
            .is_some_and(|pending| !pending.ext_session_lock().is_alive());
        if dead_pending {
            if let Some((phase, result)) = self.phase.pending_owner_lost() {
                self.phase = phase;
                self.confirmation = None;
                self.deadline_request = None;
                self.clear_surfaces();
                return result;
            }
        }

        let dead_confirmed = self.lock.as_ref().is_some_and(|lock| !lock.is_alive());
        if dead_confirmed {
            if let Some((phase, result)) = self.phase.confirmed_owner_lost() {
                self.phase = phase;
                self.lock = None;
                self.clear_surfaces();
                return result;
            }
        }

        let had_dead_surface = self.outputs.iter_mut().any(|output| {
            if output
                .surface
                .as_ref()
                .is_some_and(|surface| !surface.alive())
            {
                output.surface = None;
                true
            } else {
                false
            }
        });
        if had_dead_surface && self.is_secure() {
            LockPrune::SurfaceRemoved
        } else {
            LockPrune::None
        }
    }

    fn accepts_surface(&self, surface: &LockSurface) -> bool {
        let accepted = self
            .confirmation
            .as_ref()
            .map(SessionLocker::ext_session_lock)
            .or(self.lock.as_ref());
        accepted.and_then(Resource::client) == surface.wl_surface().client()
    }

    fn set_surface(&mut self, output: &Output, surface: LockSurface) -> bool {
        let Some(lock_output) = self
            .outputs
            .iter_mut()
            .find(|known| known.output == *output)
        else {
            return false;
        };
        lock_output.surface = Some(surface);
        true
    }

    fn sync_outputs(&mut self, active: &[(Output, Size<i32, Logical>)]) {
        let mut previous = std::mem::take(&mut self.outputs);
        self.outputs = active
            .iter()
            .map(|(output, size)| {
                let existing = previous
                    .iter()
                    .position(|known| known.output == *output)
                    .map(|index| previous.remove(index));
                let is_new = existing.is_none();
                let mut lock_output =
                    existing.unwrap_or_else(|| LockOutput::new(output.clone(), *size));
                lock_output.output = output.clone();
                let changed = lock_output.resize(*size);
                if self.phase == LockPhase::Locking && (is_new || changed) {
                    lock_output.secure_presented = false;
                }
                lock_output
            })
            .collect();
    }

    fn clear_surfaces(&mut self) {
        for output in &mut self.outputs {
            output.surface = None;
        }
    }

    fn take_deadline_request(&mut self) -> Option<(u64, Duration)> {
        self.deadline_request
            .take()
            .map(|generation| (generation, LOCK_SURFACE_WAIT))
    }
}

fn all_secure(presented: impl IntoIterator<Item = bool>) -> bool {
    presented.into_iter().all(std::convert::identity)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LockRequest {
    Waiting,
    BeginSecure,
    Replaced,
    Rejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LockPrune {
    None,
    Cancelled,
    Abandoned,
    SurfaceRemoved,
}
