use std::{cell::Cell, rc::Rc};

use mlua::{DebugEvent, Error as LuaError, HookTriggers, Lua, VmState};
use rustix::time::{ClockId, DynamicClockId, Timespec, clock_gettime_dynamic};

pub(super) const MEMORY_BYTES: usize = 16 * 1024 * 1024;

const INSTRUCTION_INTERVAL: u32 = 10_000;
const INSTRUCTION_LIMIT: u64 = 5_000_000;
const CPU_TIME_LIMIT: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 250_000_000,
};
const RECURSION_LIMIT: usize = 128;

pub(super) fn install(lua: &Lua) -> mlua::Result<()> {
    // At boot, waiting for a source file or a CPU can outlast the Lua budget.
    let cpu_deadline = thread_cpu_time()?
        .checked_add(CPU_TIME_LIMIT)
        .ok_or_else(|| resource_error("evaluation CPU deadline overflow"))?;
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
        if thread_cpu_time()? > cpu_deadline {
            return Err(resource_error("evaluation time limit exceeded"));
        }
        Ok(VmState::Continue)
    })
}

fn thread_cpu_time() -> mlua::Result<Timespec> {
    clock_gettime_dynamic(DynamicClockId::Known(ClockId::ThreadCPUTime)).map_err(LuaError::external)
}

fn resource_error(message: &str) -> LuaError {
    LuaError::RuntimeError(format!("configuration resource limit: {message}"))
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use mlua::Lua;

    #[test]
    fn evaluation_can_wait_longer_than_its_cpu_budget() -> mlua::Result<()> {
        let lua = Lua::new();
        lua.globals().set(
            "wait_for_source",
            lua.create_function(|_, ()| {
                thread::sleep(Duration::from_millis(300));
                Ok(())
            })?,
        )?;
        super::install(&lua)?;
        lua.load("wait_for_source(); return 42").exec()
    }
}
