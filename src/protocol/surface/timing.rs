use std::time::Duration;

use smithay::{
    desktop::utils::surface_primary_scanout_output,
    output::Output,
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::{Monotonic, Time},
    wayland::{
        commit_timing::{CommitTimerBarrierState, CommitTimerBarrierStateUserData},
        compositor::{SurfaceData, with_states},
        fifo::FifoBarrierCachedState,
    },
};

use super::State;
use crate::protocol::client::compositor_state_for_client;

#[derive(Default)]
struct SignalResult {
    clients: Vec<Client>,
    barriers: u64,
}

impl State {
    pub(in crate::protocol) fn track_timing_surface(&mut self, surface: &WlSurface) {
        self.timing_surfaces.push(surface.downgrade());
    }

    pub(in crate::protocol) fn forget_timing_surface(&mut self, surface: &WlSurface) {
        self.timing_surfaces
            .retain(|known| known.upgrade().is_ok_and(|candidate| candidate != *surface));
    }

    pub(crate) fn prepare_output_timing(&mut self, output: &Output, target: Duration) {
        let output_name = output.name();
        let result = self.signal_commit_timers(
            |surface, states| {
                self.timing_surface_matches_output(surface, states, output, &output_name)
            },
            Time::<Monotonic>::from(target),
        );
        self.record_output_commit_timers(output, result.barriers);
        self.notify_timing_clients(result.clients);
    }

    pub(crate) fn next_commit_timing_deadline(&self) -> Option<Duration> {
        self.live_timing_surfaces()
            .into_iter()
            .filter_map(|surface| {
                with_states(&surface, |states| {
                    let state = states.data_map.get::<CommitTimerBarrierStateUserData>()?;
                    let state = lock_commit_timers(state);
                    state.next_deadline().map(|deadline| {
                        let deadline: Time<Monotonic> = deadline.into();
                        deadline.into()
                    })
                })
            })
            .min()
    }

    pub(crate) fn commit_timing_wakeup(&self, deadline: Duration, now: Duration) -> Duration {
        let lead = self
            .outputs
            .iter()
            .map(|registered| registered.frame.refresh_interval())
            .max()
            .unwrap_or_else(|| Duration::from_micros(16_667));
        let early = deadline.saturating_sub(lead);
        if now < early {
            early.saturating_sub(now)
        } else {
            deadline.saturating_sub(now)
        }
    }

    pub(crate) fn handle_commit_timing_wakeup(&mut self, now: Duration) {
        let result = self.signal_commit_timers(|_, _| true, Time::<Monotonic>::from(now));
        self.notify_timing_clients(result.clients);
        self.release_unpresented_timing(now);
        self.redraw_requested = true;
    }

    pub(crate) fn release_unpresented_timing(&mut self, now: Duration) {
        let mut visible = self.live_timing_surfaces();
        // Surfaces without barriers have nothing to release. Commits apply only after the
        // client notifications below, so signalling cannot add work to this subset mid-pass.
        visible.retain(has_pending_timing);
        if visible.is_empty() {
            return;
        }
        let active_outputs = self.active_frame_output_names();
        self.retain_visible_surfaces(&mut visible);
        let result = self.signal_commit_timers(
            |surface, states| unpresented(surface, states, &visible, &active_outputs),
            Time::<Monotonic>::from(now),
        );
        let mut clients = result.clients;
        clients.extend(
            self.signal_fifo_barriers(|surface, states| {
                unpresented(surface, states, &visible, &active_outputs)
            })
            .clients,
        );
        self.notify_timing_clients(deduplicate_clients(clients));
    }

    pub(crate) fn release_all_timing(&mut self) {
        let deadline = Time::<Monotonic>::from(Duration::from_secs(i64::MAX as u64));
        let mut clients = self.signal_commit_timers(|_, _| true, deadline).clients;
        clients.extend(self.signal_fifo_barriers(|_, _| true).clients);
        self.notify_timing_clients(deduplicate_clients(clients));
    }

    pub(in crate::protocol) fn signal_output_fifo(&mut self, output: &Output) {
        let output_name = output.name();
        let result = self.signal_fifo_barriers(|surface, states| {
            self.timing_surface_matches_output(surface, states, output, &output_name)
        });
        self.record_output_fifo_barriers(output, result.barriers);
        self.notify_timing_clients(result.clients);
    }

    pub(in crate::protocol) fn has_fifo_barrier_for_output(&self, output: &Output) -> bool {
        let output_name = output.name();
        self.live_timing_surfaces().into_iter().any(|surface| {
            with_states(&surface, |states| {
                self.timing_surface_matches_output(&surface, states, output, &output_name)
                    && states
                        .cached_state
                        .get::<FifoBarrierCachedState>()
                        .current()
                        .barrier
                        .is_some()
            })
        })
    }

    fn timing_surface_matches_output(
        &self,
        surface: &WlSurface,
        states: &SurfaceData,
        output: &Output,
        output_name: &str,
    ) -> bool {
        self.shell
            .resize_transaction_paces_surface_on_output(surface, output_name)
            || surface_primary_scanout_output(surface, states).as_ref() == Some(output)
    }

    fn signal_commit_timers(
        &self,
        select: impl Fn(&WlSurface, &SurfaceData) -> bool,
        deadline: Time<Monotonic>,
    ) -> SignalResult {
        let mut result = SignalResult::default();
        for surface in self.live_timing_surfaces() {
            let signaled = with_states(&surface, |states| {
                if !select(&surface, states) {
                    return false;
                }
                let Some(state) = states.data_map.get::<CommitTimerBarrierStateUserData>() else {
                    return false;
                };
                lock_commit_timers(state).signal_until(deadline)
            });
            if signaled {
                result.barriers = result.barriers.saturating_add(1);
                if let Some(client) = surface.client() {
                    result.clients.push(client);
                }
            }
        }
        result.clients = deduplicate_clients(result.clients);
        result
    }

    fn signal_fifo_barriers(
        &self,
        select: impl Fn(&WlSurface, &SurfaceData) -> bool,
    ) -> SignalResult {
        let mut result = SignalResult::default();
        for surface in self.live_timing_surfaces() {
            let signaled = with_states(&surface, |states| {
                if !select(&surface, states) {
                    return false;
                }
                let barrier = states
                    .cached_state
                    .get::<FifoBarrierCachedState>()
                    .current()
                    .barrier
                    .take();
                if let Some(barrier) = barrier {
                    barrier.signal();
                    true
                } else {
                    false
                }
            });
            if signaled {
                result.barriers = result.barriers.saturating_add(1);
                if let Some(client) = surface.client() {
                    result.clients.push(client);
                }
            }
        }
        result.clients = deduplicate_clients(result.clients);
        result
    }

    fn live_timing_surfaces(&self) -> Vec<WlSurface> {
        self.timing_surfaces
            .iter()
            .filter_map(|surface| surface.upgrade().ok())
            .collect()
    }

    fn notify_timing_clients(&mut self, clients: Vec<Client>) {
        let display = self.display_handle.clone();
        for client in clients {
            compositor_state_for_client(&client).blocker_cleared(self, &display);
        }
    }
}

fn has_pending_timing(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        states
            .data_map
            .get::<CommitTimerBarrierStateUserData>()
            .is_some_and(|state| lock_commit_timers(state).next_deadline().is_some())
            || states
                .cached_state
                .get::<FifoBarrierCachedState>()
                .current()
                .barrier
                .is_some()
    })
}

fn unpresented(
    surface: &WlSurface,
    states: &SurfaceData,
    visible: &[WlSurface],
    active_outputs: &[String],
) -> bool {
    if !visible.contains(surface) {
        return true;
    }
    surface_primary_scanout_output(surface, states)
        .is_some_and(|output| !active_outputs.contains(&output.name()))
}

fn lock_commit_timers(
    state: &CommitTimerBarrierStateUserData,
) -> std::sync::MutexGuard<'_, CommitTimerBarrierState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn deduplicate_clients(clients: Vec<Client>) -> Vec<Client> {
    let mut unique = Vec::<Client>::new();
    for client in clients {
        if !unique.iter().any(|known| known.id() == client.id()) {
            unique.push(client);
        }
    }
    unique
}
