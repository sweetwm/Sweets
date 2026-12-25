//! commands must survive a reader that has gone, as in `sweets --help | head -1`

use std::{
    io,
    process::{Command, Output, Stdio},
};

fn closed_pipe() -> Stdio {
    let (reader, writer) = io::pipe().expect("pipe");
    drop(reader);
    writer.into()
}

fn sweets(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sweets"));
    command
        .args(arguments)
        .env("SWEETS_SOCKET", "/nonexistent/sweets.sock");
    command
}

fn run(command: &mut Command) -> Output {
    command.output().expect("run sweets")
}

#[test]
fn a_closed_stdout_ends_a_command_quietly() {
    for arguments in [
        &["--help"][..],
        &["--version"],
        &["--system-info"],
        &["--system-info", "--json"],
        &["msg", "--help"],
    ] {
        let output = run(sweets(arguments).stdout(closed_pipe()));
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{arguments:?}: {output:?}");
    }
}

#[test]
fn a_closed_stderr_keeps_the_exit_code() {
    let output = run(sweets(&["msg", "status"]).stderr(closed_pipe()));
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let output = run(sweets(&["--no-such-option"]).stderr(closed_pipe()));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}
