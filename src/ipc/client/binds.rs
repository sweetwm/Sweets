use std::io::{self, Write};

use sweets_ipc::BindsSnapshot;

const TRIGGER_COLUMN: usize = 32;

pub(super) fn print_binds(snapshot: BindsSnapshot) -> io::Result<()> {
    match write_binds(&mut io::stdout().lock(), &snapshot) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

fn write_binds(out: &mut impl Write, snapshot: &BindsSnapshot) -> io::Result<()> {
    let listed = snapshot.mode.as_deref().unwrap_or("default");
    let active = snapshot.active_mode.as_deref().unwrap_or("default");
    if listed == active {
        writeln!(out, "set: {listed} (active)")?;
    } else {
        writeln!(out, "set: {listed} (active: {active})")?;
    }
    if !snapshot.modes.is_empty() {
        writeln!(out, "modes: {}", snapshot.modes.join(", "))?;
    }
    let width = snapshot
        .bindings
        .iter()
        .map(|binding| binding.trigger.chars().count())
        .max()
        .unwrap_or(0)
        .min(TRIGGER_COLUMN);
    let commands = snapshot
        .bindings
        .iter()
        .map(|binding| match &binding.argument {
            Some(argument) => format!("{} {argument}", binding.action),
            None => binding.action.clone(),
        })
        .collect::<Vec<_>>();
    let command_width = commands
        .iter()
        .map(|command| command.chars().count())
        .max()
        .unwrap_or(0)
        .min(TRIGGER_COLUMN);
    for (binding, command) in snapshot.bindings.iter().zip(commands) {
        match &binding.description {
            Some(description) => writeln!(
                out,
                "{:width$}  {command:command_width$}  {description}",
                binding.trigger
            )?,
            None => writeln!(out, "{:width$}  {command}", binding.trigger)?,
        }
    }
    Ok(())
}
