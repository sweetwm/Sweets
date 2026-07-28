use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{DebugEvent, Error as LuaError, HookTriggers, Lua, VmState};

pub(super) const MEMORY_BYTES: usize = 16 * 1024 * 1024;

const INSTRUCTION_INTERVAL: u32 = 10_000;
const INSTRUCTION_LIMIT: u64 = 5_000_000;
const TIME_LIMIT: Duration = Duration::from_millis(250);
const RECURSION_LIMIT: usize = 128;

pub(super) fn install(lua: &Lua) -> mlua::Result<()> {
    let started = Instant::now();
    let instructions = Rc::new(Cell::new(0_u64));
    let depth = Rc::new(Cell::new(0_usize));
    let triggers = HookTriggers::new()
        .on_calls()
        .on_returns()
        .every_nth_instruction(INSTRUCTION_INTERVAL);

    lua.set_hook(triggers, move |_, debug| {
        match debug.event() {
            DebugEvent::Call => {
                let next = depth.get().saturating_add(1);
                depth.set(next);
                if next > RECURSION_LIMIT {
                    return Err(resource_error("recursion limit exceeded"));
                }
            }
            DebugEvent::Ret => depth.set(depth.get().saturating_sub(1)),
            DebugEvent::Count => {
                let next = instructions
                    .get()
                    .saturating_add(u64::from(INSTRUCTION_INTERVAL));
                instructions.set(next);
                if next > INSTRUCTION_LIMIT {
                    return Err(resource_error("instruction limit exceeded"));
                }
            }
            DebugEvent::TailCall | DebugEvent::Line | DebugEvent::Unknown(_) => {}
        }
        if started.elapsed() > TIME_LIMIT {
            return Err(resource_error("evaluation time limit exceeded"));
        }
        Ok(VmState::Continue)
    })
}

fn resource_error(message: &str) -> LuaError {
    LuaError::RuntimeError(format!("configuration resource limit: {message}"))
}
