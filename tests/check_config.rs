use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

static FIXTURE_ID: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Result<Self, Box<dyn Error>> {
        let binary_dir = Path::new(env!("CARGO_BIN_EXE_sweets"))
            .parent()
            .ok_or("test binary has no parent directory")?
            // Included sources report canonical paths, including when target
            // is a symlink to a cache outside the source checkout.
            .canonicalize()?;
        let path = binary_dir.join(format!(
            "sweets-check-config-{}-{}",
            process::id(),
            FIXTURE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    fn write(&self, path: &str, contents: &str) -> Result<PathBuf, Box<dyn Error>> {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().ok_or("fixture path has no parent")?)?;
        fs::write(&path, contents)?;
        Ok(path)
    }

    fn run(&self, executable: &Path, explicit: Option<&Path>) -> Result<Output, Box<dyn Error>> {
        let mut command = Command::new(executable);
        command.arg("--check-config");
        if let Some(path) = explicit {
            command.arg(path);
        }
        Ok(command
            .env("XDG_CONFIG_HOME", self.0.join("user-config"))
            .env("SWEETS_BACKEND", "headless")
            .output()?)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn check_config_reports_layered_and_explicit_sources_and_failure_origin()
-> Result<(), Box<dyn Error>> {
    let fixture = Fixture::new()?;
    let executable = fixture.0.join("bin/sweets");
    fs::create_dir_all(executable.parent().ok_or("binary path has no parent")?)?;
    fs::hard_link(env!("CARGO_BIN_EXE_sweets"), &executable)?;

    let installed = fixture.write("share/sweets/sweets.lua", "sweets.include('installed.lua')")?;
    let installed_include = fixture.write(
        "share/sweets/installed.lua",
        "sweets.general({ mod_key = 'ALT' })",
    )?;
    let user = fixture.write(
        "user-config/sweets/sweets.lua",
        "sweets.include('user.lua')",
    )?;
    let user_include = fixture.write(
        "user-config/sweets/user.lua",
        "sweets.general({ mod_key = 'SUPER' })",
    )?;

    let output = fixture.run(&executable, None)?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout)?;
    let expected = format!(
        "configuration sources (evaluation order):\n  1. {}\n  2. {}\n  3. {}\n  4. {}",
        installed.display(),
        installed_include.display(),
        user.display(),
        user_include.display()
    );
    assert!(stdout.contains(&expected), "{stdout}");

    let explicit = fixture.write("explicit/sweets.lua", "sweets.include('only.lua')")?;
    let explicit_include = fixture.write("explicit/only.lua", "sweets.layout({ master = 55 })")?;
    let output = fixture.run(&executable, Some(&explicit))?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains(&format!(
        "  1. {}\n  2. {}",
        explicit.display(),
        explicit_include.display()
    )));
    assert!(!stdout.contains(&installed.display().to_string()));
    assert!(!stdout.contains(&user.display().to_string()));

    fs::write(&user_include, "sweets.general({ mod_key = 'BAD' })")?;
    let output = fixture.run(&executable, None)?;
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(
        stderr.contains("configuration sources attempted (in order):"),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!("  4. {}", user_include.display())),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!(
            "invalid configuration at {}",
            user_include.display()
        )),
        "{stderr}"
    );

    fs::remove_file(&installed)?;
    fs::remove_file(&user)?;
    let output = fixture.run(&executable, None)?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains("configuration sources: built-in defaults"),
        "{stdout}"
    );

    std::os::unix::fs::symlink("sweets.lua", &user)?;
    let output = fixture.run(&executable, None)?;
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(
        stderr.contains("configuration sources attempted: none"),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!("cannot read configuration at {}", user.display())),
        "{stderr}"
    );

    fs::remove_file(&explicit)?;
    let output = fixture.run(&executable, Some(&explicit))?;
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(
        stderr.contains(&format!(
            "cannot resolve configuration source {}",
            explicit.display()
        )),
        "{stderr}"
    );
    Ok(())
}
