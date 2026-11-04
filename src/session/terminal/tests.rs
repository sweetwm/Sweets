use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::{TerminalRequest, fallback, select};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "sweets-terminal-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create terminal fixture");
        Self(path)
    }

    fn executable(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        let shell = std::env::split_paths(&std::env::var_os("PATH").expect("test PATH"))
            .map(|directory| directory.join("sh"))
            .find(|path| path.is_file())
            .expect("test shell");
        fs::write(&path, format!("#!{}\n{body}\n", shell.display()))
            .expect("write terminal fixture");
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .expect("make fixture executable");
    }

    fn request(&self) -> TerminalRequest {
        let mut query = Command::new("xdg-terminal-exec");
        query.env("PATH", &self.0);
        TerminalRequest {
            query,
            path: Some(self.0.clone().into_os_string()),
            allow_x11: false,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn fallback_skips_non_executables_and_requires_xwayland_for_x11() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("foot"), "not executable").expect("write non-executable");
    fixture.executable("xterm", "exit 0");
    assert!(fallback(Some(fixture.0.as_os_str()), false).is_none());
    assert_eq!(
        fallback(Some(fixture.0.as_os_str()), true)
            .expect("X11 fallback")
            .program,
        fixture.0.join("xterm")
    );
    fixture.executable("kitty", "exit 0");
    assert_eq!(
        fallback(Some(fixture.0.as_os_str()), true)
            .expect("Wayland fallback")
            .program,
        fixture.0.join("kitty")
    );
}

#[test]
fn preference_query_preserves_argv_and_falls_back_on_invalid_output() {
    let fixture = Fixture::new();
    fixture.executable("foot", "exit 0");
    fixture.executable("kitty", "exit 0");
    fixture.executable(
        "xdg-terminal-exec",
        "printf 'kitty\\000--title\\000a title; $(false)'",
    );
    let selected = select(fixture.request()).expect("preferred terminal");
    assert_eq!(selected.program, fixture.0.join("kitty"));
    assert_eq!(selected.arguments, ["--title", "a title; $(false)"]);
    fixture.executable(
        "xdg-terminal-exec",
        "printf 'missing\\000--title\\000broken'",
    );
    assert_eq!(
        select(fixture.request()).expect("fallback").program,
        fixture.0.join("foot")
    );
    fixture.executable("xdg-terminal-exec", "exit 1");
    assert_eq!(
        select(fixture.request())
            .expect("failed helper fallback")
            .program,
        fixture.0.join("foot")
    );
}
