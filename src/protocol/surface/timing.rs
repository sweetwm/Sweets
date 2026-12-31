use std::{cell::Cell, time::Duration};

use smithay::{
    desktop::utils::surface_primary_scanout_output,
    output::Output,
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::{Monotonic, Time},
    wayland::{
        commit_timing::{
            CommitTimerBarrierState, CommitTimerBarrierStateUserData, CommitTimerStateUserData,
        },
        compositor::{SurfaceData, with_states},
        fifo::FifoBarrierCachedState,
    },
};

use super::State;
use crate::protocol::client::compositor_state_for_client;

/// How far a predicted presentation may fall short of a commit timestamp that names the same
/// refresh. The kernel reports whole microseconds and a display drifts from its nominal rate, so
/// a client and the frame clock counting from different refreshes need not agree exactly
const PREDICTION_TOLERANCE: Duration = Duration::from_micros(100);

#[derive(Default)]
struct SignalResult {
    clients: Vec<Client>,
    barriers: u64,
}

impl State {
    pub(in crate::protocol) fn track_surface(&mut self, surface: &WlSurface) {
        self.surfaces.push(surface.downgrade());
    }

    pub(in crate::protocol) fn forget_surface(&mut self, surface: &WlSurface) {
        for tracked in [&mut self.surfaces, &mut self.timing_surfaces] {
            tracked.retain(|known| known.upgrade().is_ok_and(|candidate| candidate != *surface));
        }
    }

    /// Runs before Smithay's own hook turns the timestamp into a barrier, which happens in the
    /// same commit even when that commit is then held back
    pub(in crate::protocol) fn track_commit_timer(&mut self, surface: &WlSurface) {
        let timed = with_states(surface, |states| {
            states
                .data_map
                .get::<CommitTimerStateUserData>()
                .is_some_and(|state| state.borrow().timestamp.is_some())
        });
        if timed {
            self.track_timing_surface(surface);
        }
    }

    /// Runs once a commit applies. A held commit's FIFO barrier becomes current only then
    pub(in crate::protocol) fn track_fifo_barrier(&mut self, surface: &WlSurface) {
        if with_states(surface, has_fifo_barrier) {
            self.track_timing_surface(surface);
        }
    }

    fn track_timing_surface(&mut self, surface: &WlSurface) {
        let surface = surface.downgrade();
        if !self.timing_surfaces.contains(&surface) {
            self.timing_surfaces.push(surface);
        }
    }

    /// The scene of this round is built after this release and draws `output` now or at its next
    /// refresh, and with `every_output` all the others too. The redraw a released commit asks for
    /// there is then already met, and keeping it would flip a redundant frame into the next
    /// refresh that commit could use
    pub(crate) fn prepare_output_timing(
        &mut self,
        output: &Output,
        target: Duration,
        every_output: bool,
    ) {
        let requested = self.redraw_requested;
        let marked = self
            .outputs
            .iter()
            .map(|output| output.needs_redraw)
            .collect::<Vec<_>>();
        let output_name = output.name();
        let result = self.signal_commit_timers(
            |surface, states| {
                self.timing_surface_matches_output(surface, states, output, &output_name)
            },
            Time::<Monotonic>::from(release_limit(target)),
        );
        self.record_output_commit_timers(output, result.barriers);
        self.notify_timing_clients(result.clients);
        if every_output {
            self.redraw_requested = requested;
        }
        for (registered, marked) in self.outputs.iter_mut().zip(marked) {
            if every_output || registered.output == *output {
                registered.needs_redraw = marked;
            }
        }
    }

    pub(crate) fn next_commit_timing_wake(&self) -> Option<Duration> {
        self.live_timing_surfaces()
            .into_iter()
            .filter_map(|surface| {
                with_states(&surface, |states| {
                    let deadline = next_commit_deadline(states)?;
                    let attempted = states
                        .data_map
                        .get::<EarlyRender>()
                        .is_some_and(|early| early.0.get() == Some(deadline));
                    Some(commit_timing_wake(
                        deadline,
                        self.commit_timing_lead(&surface, states),
                        attempted,
                    ))
                })
            })
            .min()
    }

    pub(crate) fn handle_commit_timing_wakeup(&mut self, now: Duration) {
        // the render this wake requests is each lead-reached deadline's one early attempt
        let mut due = vec![false; self.outputs.len()];
        for surface in self.live_timing_surfaces() {
            with_states(&surface, |states| {
                let Some(deadline) = next_commit_deadline(states) else {
                    return;
                };
                if self
                    .commit_timing_lead(&surface, states)
                    .is_some_and(|lead| deadline.saturating_sub(lead) <= now)
                {
                    states.data_map.insert_if_missing(EarlyRender::default);
                    if let Some(early) = states.data_map.get::<EarlyRender>() {
                        early.0.set(Some(deadline));
                    }
                    for (due, registered) in due.iter_mut().zip(&self.outputs) {
                        *due |= self.timing_surface_matches_output(
                            &surface,
                            states,
                            &registered.output,
                            &registered.output.name(),
                        );
                    }
                }
            });
        }
        for (registered, due) in self.outputs.iter_mut().zip(due) {
            registered.needs_redraw |= due;
        }
        let result = self.signal_commit_timers(|_, _| true, Time::<Monotonic>::from(now));
        self.notify_timing_clients(result.clients);
        self.release_unpresented_timing(now);
    }

    pub(crate) fn release_unpresented_timing(&mut self, now: Duration) {
        // Surfaces without barriers have nothing to release. Commits apply only after the
        // client notifications below, so signalling cannot add work to this subset mid-pass.
        self.timing_surfaces.retain(|surface| {
            surface
                .upgrade()
                .is_ok_and(|live| has_pending_timing(&live))
        });
        let mut visible = self.live_timing_surfaces();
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
        if clients.is_empty() {
            return;
        }
        self.notify_timing_clients(deduplicate_clients(clients));
        self.request_timing_recheck();
    }

    /// Called after commits apply behind the turn's cleanup. No frame releases the FIFO barrier of
    /// a surface that is not shown, so without another turn the rest of its queue would wait for
    /// an unrelated wakeup
    pub(in crate::protocol) fn request_timing_recheck(&mut self) {
        self.timing_recheck |= self
            .live_timing_surfaces()
            .iter()
            .any(|surface| with_states(surface, has_fifo_barrier));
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

    pub(crate) fn has_fifo_barrier_for_output(&self, output: &Output) -> bool {
        let output_name = output.name();
        self.live_timing_surfaces().into_iter().any(|surface| {
            with_states(&surface, |states| {
                self.timing_surface_matches_output(&surface, states, output, &output_name)
                    && has_fifo_barrier(states)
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

    /// the refresh interval of the active output whose render releases this surface's timers
    /// None when no render would, which leaves release to the deadline itself
    fn commit_timing_lead(&self, surface: &WlSurface, states: &SurfaceData) -> Option<Duration> {
        self.outputs
            .iter()
            .filter(|registered| {
                registered.frame.is_active()
                    && self.timing_surface_matches_output(
                        surface,
                        states,
                        &registered.output,
                        &registered.output.name(),
                    )
            })
            .map(|registered| registered.frame.refresh_interval())
            .min()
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

/// deadline whose early render this surface has already had
#[derive(Default)]
struct EarlyRender(Cell<Option<Duration>>);

fn next_commit_deadline(states: &SurfaceData) -> Option<Duration> {
    let state = states.data_map.get::<CommitTimerBarrierStateUserData>()?;
    let deadline: Time<Monotonic> = lock_commit_timers(state).next_deadline()?.into();
    Some(deadline.into())
}

/// the latest commit timestamp a frame predicted to appear at `target` satisfies
fn release_limit(target: Duration) -> Duration {
    target.saturating_add(PREDICTION_TOLERANCE)
}

/// One refresh of the releasing output before the deadline, so that render's predicted target
/// covers it. A deadline already inside the lead wakes at once, and after that one attempt the
/// deadline itself is the fallback, so a timestamp the grid does not cover cannot spin the timer
fn commit_timing_wake(deadline: Duration, lead: Option<Duration>, attempted: bool) -> Duration {
    match lead {
        Some(lead) if !attempted => deadline.saturating_sub(lead),
        _ => deadline,
    }
}

fn has_pending_timing(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        next_commit_deadline(states).is_some() || has_fifo_barrier(states)
    })
}

fn has_fifo_barrier(states: &SurfaceData) -> bool {
    states.cached_state.has::<FifoBarrierCachedState>()
        && states
            .cached_state
            .get::<FifoBarrierCachedState>()
            .current()
            .barrier
            .is_some()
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{commit_timing_wake, release_limit};
    use crate::frame::FrameClock;

    #[test]
    fn a_prediction_from_a_later_refresh_still_releases_the_commit_it_can_show() {
        let mut clock = FrameClock::new(143_998);
        let refresh = clock.refresh_interval();
        let client_saw = Duration::from_micros(346_041_054);
        let wanted = client_saw + refresh * 2;
        // the refresh in between, as an RX 580 reported it, moves the prediction 540 ns short
        let cursor_frame = client_saw + Duration::from_micros(6_944);
        clock.presented(cursor_frame, None);
        let target = clock.next_presentation_time(cursor_frame + refresh / 10);
        assert!(target < wanted);
        assert!(release_limit(target) >= wanted);
        // a time this refresh really misses waits for the next one
        assert!(release_limit(target) < target + refresh / 10);
    }

    #[test]
    fn a_deadline_inside_the_lead_renders_at_once_and_then_waits_for_the_deadline() {
        let refresh = Duration::from_nanos(6_944_540);
        let now = Duration::from_secs(10);
        let next_refresh = now + refresh / 2;
        assert_eq!(
            commit_timing_wake(next_refresh, Some(refresh), false).saturating_sub(now),
            Duration::ZERO
        );
        assert_eq!(
            commit_timing_wake(next_refresh, Some(refresh), true),
            next_refresh
        );
        // the lead is the releasing output's own refresh, whatever other outputs run at
        assert_eq!(
            commit_timing_wake(now + refresh * 2, Some(refresh), false),
            now + refresh
        );
        assert_eq!(commit_timing_wake(next_refresh, None, false), next_refresh);
    }
}
