//! opt-in input for exercising workspace previews and client gestures without a touchpad

use super::State;
use crate::{animation::TransitionGeneration, desktop::WorkspaceId};
use calloop::{Interest, Mode, PostAction, generic::Generic};
use smithay::backend::input::InputTime;
use std::{env, io, os::unix::net::UnixDatagram, path::PathBuf};
use tracing::{info, warn};

/// installs a bounded nonblocking source only in an explicitly opted-in test backend
pub(crate) fn install(
    handle: &calloop::LoopHandle<'static, State>,
    native: bool,
) -> io::Result<()> {
    if env::var("SWEETS_TEST_WORKSPACE").as_deref() != Ok("1") {
        return Ok(());
    }
    if native {
        warn!("ignoring SWEETS_TEST_WORKSPACE on the native backend");
        return Ok(());
    }
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is missing"))?;
    let path = PathBuf::from(runtime).join("sweets-test-workspace.sock");
    let socket = UnixDatagram::bind(&path)?;
    socket.set_nonblocking(true)?;
    let mut generation = None;
    handle
        .insert_source(
            Generic::new(socket, Interest::READ, Mode::Level),
            move |_, socket, state| {
                // bound a dispatch even if an injector floods its private socket
                for _ in 0..32 {
                    let mut message = [0; 128];
                    let (length, sender) = match socket.recv_from(&mut message) {
                        Ok(received) => received,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                        Err(error) => return Err(error),
                    };
                    let accepted = std::str::from_utf8(&message[..length])
                        .ok()
                        .is_some_and(|command| apply(state, &mut generation, command));
                    if let Some(sender) = sender.as_pathname() {
                        let _ = socket.send_to(if accepted { b"ok" } else { b"no" }, sender);
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
    info!(?path, "enabled synthetic workspace progress input");
    Ok(())
}

fn apply(state: &mut State, generation: &mut Option<TransitionGeneration>, command: &str) -> bool {
    if state.is_session_locked() {
        return false;
    }
    let fields = command.split_whitespace().collect::<Vec<_>>();
    match fields.as_slice() {
        ["overview-toggle"] => {
            state.toggle_overview(None);
            true
        }
        ["swipe-begin", fingers, time] => {
            let (Ok(fingers), Ok(time)) = (fingers.parse::<u32>(), time.parse::<u32>()) else {
                return false;
            };
            if !(2..=5).contains(&fingers) {
                return false;
            }
            state.pointer_gesture_swipe_begin(fingers, InputTime::from_millis(time));
            true
        }
        ["swipe-update", x, y, time] => {
            let (Ok(x), Ok(y), Ok(time)) =
                (x.parse::<f64>(), y.parse::<f64>(), time.parse::<u32>())
            else {
                return false;
            };
            if !x.is_finite() || !y.is_finite() || x.abs() > 10_000.0 || y.abs() > 10_000.0 {
                return false;
            }
            state.pointer_gesture_swipe_update((x, y).into(), InputTime::from_millis(time));
            true
        }
        ["swipe-end", outcome @ ("release" | "cancel"), time] => {
            let Ok(time) = time.parse::<u32>() else {
                return false;
            };
            state.pointer_gesture_swipe_end(*outcome == "cancel", InputTime::from_millis(time));
            true
        }
        ["pinch-begin", fingers, time] => {
            let (Ok(fingers), Ok(time)) = (fingers.parse::<u32>(), time.parse::<u32>()) else {
                return false;
            };
            if !(2..=5).contains(&fingers) {
                return false;
            }
            state.pointer_gesture_pinch_begin(fingers, InputTime::from_millis(time));
            true
        }
        ["pinch-update", x, y, scale, rotation, time] => {
            let (Ok(x), Ok(y), Ok(scale), Ok(rotation), Ok(time)) = (
                x.parse::<f64>(),
                y.parse::<f64>(),
                scale.parse::<f64>(),
                rotation.parse::<f64>(),
                time.parse::<u32>(),
            ) else {
                return false;
            };
            if !x.is_finite()
                || !y.is_finite()
                || !rotation.is_finite()
                || x.abs() > 10_000.0
                || y.abs() > 10_000.0
                || rotation.abs() > 360.0
            {
                return false;
            }
            state.pointer_gesture_pinch_update(
                (x, y).into(),
                scale,
                rotation,
                InputTime::from_millis(time),
            );
            true
        }
        ["pinch-end", outcome @ ("release" | "cancel"), time] => {
            let Ok(time) = time.parse::<u32>() else {
                return false;
            };
            state.pointer_gesture_pinch_end(*outcome == "cancel", InputTime::from_millis(time));
            true
        }
        ["begin", number] => {
            if state.pointer().is_grabbed() {
                return false;
            }
            let Some(workspace) = number.parse().ok().and_then(WorkspaceId::from_number) else {
                return false;
            };
            *generation = state.shell.begin_driven_workspace(workspace);
            generation.is_some()
        }
        ["update", position] => {
            let (Some(generation), Ok(position)) = (*generation, position.parse()) else {
                return false;
            };
            state.shell.update_driven_workspace(generation, position)
        }
        ["release", outcome @ ("commit" | "cancel")] => {
            let Some(token) = generation.take() else {
                return false;
            };
            if let Some(target) = state
                .shell
                .release_driven_workspace(token, *outcome == "commit")
            {
                state.switch_workspace(target);
            }
            true
        }
        _ => false,
    }
}
