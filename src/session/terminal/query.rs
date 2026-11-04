use std::{
    ffi::OsString,
    io::{self, Read},
    os::unix::ffi::OsStringExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use nix::fcntl::{FcntlArg, OFlag, fcntl};
use tracing::debug;

use super::SelectedTerminal;

const MAX_BYTES: usize = 32 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn run(command: &mut Command) -> Option<SelectedTerminal> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let result = (|| {
        let mut stdout = child.stdout.take()?;
        fcntl(&stdout, FcntlArg::F_SETFL(OFlag::O_NONBLOCK)).ok()?;
        let started = Instant::now();
        let mut bytes = Vec::new();
        let mut buffer = [0; 4096];
        let mut eof = false;
        loop {
            match stdout.read(&mut buffer) {
                Ok(0) => eof = true,
                Ok(count) => {
                    if bytes.len() + count > MAX_BYTES {
                        return None;
                    }
                    bytes.extend_from_slice(&buffer[..count]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
            if eof && let Some(status) = child.try_wait().ok()? {
                return status.success().then(|| parse(&bytes)).flatten();
            }
            if started.elapsed() >= TIMEOUT {
                debug!("terminal preference query timed out");
                return None;
            }
            thread::sleep(Duration::from_millis(5));
        }
    })();
    // failed or timed-out helper must never remain an owned child without a reaper
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn parse(bytes: &[u8]) -> Option<SelectedTerminal> {
    let mut argv = bytes.split(|byte| *byte == 0);
    let program = argv.next().filter(|program| !program.is_empty())?;
    let arguments = argv
        .map(|argument| OsString::from_vec(argument.to_vec()))
        .collect::<Vec<_>>();
    if arguments.len() > 127 {
        return None;
    }
    Some(SelectedTerminal {
        program: OsString::from_vec(program.to_vec()).into(),
        arguments,
    })
}
