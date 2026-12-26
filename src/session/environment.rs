use std::{
    collections::BTreeSet,
    env, fs, io,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use tracing::warn;

const MANIFEST_NAME: &str = "sweets-managed-environment-v1";
const MAX_TRACKED_NAMES: usize = 512;
const MAX_NAME_BYTES: usize = 256;
const MAX_MANIFEST_BYTES: u64 = (MAX_NAME_BYTES as u64 + 1) * MAX_TRACKED_NAMES as u64;

/// bounded name-only ledger for environment entries managed by real sessions
pub(super) struct ManagedEnvironment {
    tracked: Vec<String>,
    stale: Vec<String>,
}

impl ManagedEnvironment {
    pub(super) fn load(
        real_session: bool,
        config: &sweets_config::Config,
        x11_display_available: bool,
    ) -> Self {
        let current = current_names(config, x11_display_available);
        if !real_session {
            return Self::with_authoritative_display(
                Self::from_sets(BTreeSet::new(), current),
                x11_display_available,
            );
        }

        let Some(runtime_dir) = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
            warn!("cannot retain managed environment names because XDG_RUNTIME_DIR is unset");
            return Self::from_sets(BTreeSet::new(), current);
        };
        let path = runtime_dir.join(MANIFEST_NAME);
        let previous = match read_manifest(&path) {
            Ok(previous) => previous,
            Err(error) => {
                warn!(
                    path = %path.display(),
                    %error,
                    "ignored invalid managed environment manifest"
                );
                BTreeSet::new()
            }
        };
        let managed = Self::with_authoritative_display(
            Self::from_sets(previous, current),
            x11_display_available,
        );
        if let Err(error) = write_manifest(&path, managed.tracked.iter().map(String::as_str)) {
            warn!(
                path = %path.display(),
                %error,
                "failed to retain managed environment names"
            );
        }
        managed
    }

    pub(super) fn tracked(&self) -> &[String] {
        &self.tracked
    }

    pub(super) fn stale(&self) -> &[String] {
        &self.stale
    }

    pub(super) fn from_sets(previous: BTreeSet<String>, current: BTreeSet<String>) -> Self {
        let stale = previous.difference(&current).cloned().collect();
        let mut tracked = current.clone();
        tracked.extend(
            previous
                .into_iter()
                .filter(|name| !current.contains(name))
                .take(MAX_TRACKED_NAMES.saturating_sub(tracked.len())),
        );
        let tracked = tracked.into_iter().collect();
        Self { tracked, stale }
    }

    fn with_authoritative_display(mut managed: Self, available: bool) -> Self {
        if !managed.tracked.iter().any(|name| name == "DISPLAY") {
            managed.tracked.push(String::from("DISPLAY"));
            managed.tracked.sort_unstable();
        }
        if !available && !managed.stale.iter().any(|name| name == "DISPLAY") {
            managed.stale.push(String::from("DISPLAY"));
            managed.stale.sort_unstable();
        }
        managed
    }
}

fn current_names(config: &sweets_config::Config, x11_display_available: bool) -> BTreeSet<String> {
    let mut names = config
        .environment()
        .iter()
        .map(|entry| entry.name().to_owned())
        .collect::<BTreeSet<_>>();
    if config.cursor().theme().is_some() {
        names.insert(String::from("XCURSOR_THEME"));
    }
    names.insert(String::from("SWEETS_SOCKET"));
    if x11_display_available {
        names.insert(String::from("DISPLAY"));
    }
    names
}

fn read_manifest(path: &Path) -> io::Result<BTreeSet<String>> {
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_CLOEXEC | nix::libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(BTreeSet::new());
        }
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest is not a regular file",
        ));
    }
    if metadata.len() > MAX_MANIFEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest exceeds its size limit",
        ));
    }

    let mut contents = String::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_string(&mut contents)?;
    if contents.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest exceeds its size limit",
        ));
    }
    let mut names = BTreeSet::new();
    for name in contents.lines() {
        if !valid_name(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "manifest contains an invalid environment name",
            ));
        }
        if names.len() == MAX_TRACKED_NAMES && !names.contains(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "manifest exceeds its entry limit",
            ));
        }
        names.insert(name.to_owned());
    }
    Ok(names)
}

fn write_manifest<'a>(path: &Path, names: impl Iterator<Item = &'a str>) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "manifest has no parent directory",
        ));
    };
    // a taken name can be left from a crashed session with the same PID, so it is skipped
    let mut attempt = 0_u32;
    let (temporary, mut file) = loop {
        let temporary = parent.join(format!(
            ".{MANIFEST_NAME}.{}-{attempt}.tmp",
            std::process::id()
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(nix::libc::O_CLOEXEC | nix::libc::O_NOFOLLOW)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        for name in names {
            writeln!(file, "{name}")?;
        }
        file.flush()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn valid_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return false;
    }
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::{ManagedEnvironment, read_manifest, write_manifest};

    static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn manifest_retains_removed_names_for_cross_session_cleanup() {
        let fixture = Fixture::new();
        write_manifest(&fixture.manifest, ["KEEP", "REMOVE"].into_iter())
            .unwrap_or_else(|error| panic!("test manifest must be writable: {error}"));
        let previous = read_manifest(&fixture.manifest)
            .unwrap_or_else(|error| panic!("test manifest must be readable: {error}"));
        let current = ["KEEP", "NEW"].into_iter().map(str::to_owned).collect();

        let managed = ManagedEnvironment::from_sets(previous, current);

        assert_eq!(managed.stale(), ["REMOVE"]);
        assert_eq!(managed.tracked(), ["KEEP", "NEW", "REMOVE"]);
    }

    #[test]
    fn unavailable_xwayland_forces_display_cleanup() {
        let managed = ManagedEnvironment::with_authoritative_display(
            ManagedEnvironment::from_sets(Default::default(), Default::default()),
            false,
        );
        assert!(managed.stale().iter().any(|name| name == "DISPLAY"));
        assert!(managed.tracked().iter().any(|name| name == "DISPLAY"));

        let available = ManagedEnvironment::with_authoritative_display(
            ManagedEnvironment::from_sets(
                Default::default(),
                [String::from("DISPLAY")].into_iter().collect(),
            ),
            true,
        );
        assert!(!available.stale().iter().any(|name| name == "DISPLAY"));
    }

    #[test]
    fn a_leftover_staging_file_is_kept_and_does_not_block_the_manifest() {
        let fixture = Fixture::new();
        let leftover = fixture.root.join(format!(
            ".{}.{}-0.tmp",
            super::MANIFEST_NAME,
            std::process::id()
        ));
        let read = |path: &std::path::Path| {
            fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        };
        fs::write(&leftover, "OTHER\n").expect("test leftover must be writable");

        write_manifest(&fixture.manifest, ["KEEP"].into_iter())
            .expect("a leftover must not block the manifest");
        assert_eq!(read(&fixture.manifest), "KEEP\n");
        assert_eq!(read(&leftover), "OTHER\n");

        // a write that fails after creating its file removes only that file
        fs::remove_file(&fixture.manifest).expect("test manifest must be removable");
        fs::create_dir(&fixture.manifest).expect("a directory must block the rename");
        assert!(write_manifest(&fixture.manifest, ["KEEP"].into_iter()).is_err());
        assert_eq!(read(&leftover), "OTHER\n");
        let left = fs::read_dir(&fixture.root).expect("test directory must be readable");
        assert_eq!(left.count(), 2);
    }

    struct Fixture {
        root: std::path::PathBuf,
        manifest: std::path::PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let serial = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "sweets-managed-environment-{}-{serial}",
                std::process::id()
            ));
            fs::create_dir(&root)
                .unwrap_or_else(|error| panic!("test directory must be created: {error}"));
            let manifest = root.join("manifest");
            Self { root, manifest }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.root)
                .unwrap_or_else(|error| panic!("test fixture must be removable: {error}"));
        }
    }
}
