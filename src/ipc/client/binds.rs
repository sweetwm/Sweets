use std::io::{self, Write};

use sweets_ipc::{BindingEdge, BindsSnapshot};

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
    let triggers = snapshot
        .bindings
        .iter()
        .map(|binding| {
            let mut trigger = binding.trigger.clone();
            if binding.context == sweets_ipc::BindingContext::Desktop {
                trigger.push_str(" (desktop)");
            }
            if binding.layout_dependent {
                trigger.push_str(" (active layout)");
            }
            if binding.on == BindingEdge::Release {
                trigger.push_str(" (release)");
            }
            trigger
        })
        .collect::<Vec<_>>();
    let width = triggers
        .iter()
        .map(|trigger| trigger.chars().count())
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
    for ((binding, trigger), command) in snapshot.bindings.iter().zip(triggers).zip(commands) {
        match &binding.description {
            Some(description) => writeln!(
                out,
                "{:width$}  {command:command_width$}  {description}",
                trigger
            )?,
            None => writeln!(out, "{trigger:width$}  {command}")?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{BindingEdge, BindingSnapshot, BindsSnapshot};

    use super::write_binds;

    #[test]
    fn release_binding_is_labeled_in_human_listing() {
        let snapshot = BindsSnapshot {
            mode: None,
            active_mode: None,
            modes: Vec::new(),
            bindings: vec![BindingSnapshot {
                context: sweets_ipc::BindingContext::All,
                trigger: "Super_L".to_owned(),
                action: "spawn".to_owned(),
                argument: Some("fuzzel".to_owned()),
                description: None,
                allow_when_locked: false,
                allow_inhibiting: true,
                allow_extra_modifiers: false,
                layout_dependent: true,
                all_modes: false,
                repeating: false,
                on: BindingEdge::Release,
                cooldown_ms: 0,
            }],
        };
        let mut output = Vec::new();
        write_binds(&mut output, &snapshot).expect("format binds");
        assert!(
            String::from_utf8(output)
                .expect("utf8 listing")
                .contains("Super_L (active layout) (release)")
        );
    }
}
