//! writes a starter user configuration for `sweets --init-config`.

use std::{
    ffi::{OsStr, OsString},
    fmt,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

const OVERRIDES: &str = include_str!("../../config/overrides.lua");

#[derive(Debug)]
pub(crate) enum InitError {
    Path(sweets_config::ConfigError),
    Exists(PathBuf),
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for InitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(error) => write!(formatter, "{error}"),
            Self::Exists(path) => write!(
                formatter,
                "{} already exists; not overwriting it",
                path.display()
            ),
            Self::Io {
                action,
                path,
                source,
            } => write!(formatter, "failed to {action} {}: {source}", path.display()),
        }
    }
}

/// writes the starter file to `path`, or to the standard user path, and
/// returns where it went. An existing file or symlink is never replaced.
pub(crate) fn write(path: Option<PathBuf>) -> Result<PathBuf, InitError> {
    let path = match path {
        Some(path) => std::path::absolute(&path).map_err(io_error("resolve", &path))?,
        None => sweets_config::resolve_user_path().map_err(InitError::Path)?,
    };
    write_new(&path, OVERRIDES.as_bytes())?;
    Ok(path)
}

/// running session watches this path, the file is written aside and
/// linked into place whole. Linking also fails if the target appeared
fn write_new(path: &Path, contents: &[u8]) -> Result<(), InitError> {
    if path.symlink_metadata().is_ok() {
        return Err(InitError::Exists(path.to_path_buf()));
    }
    let (Some(directory), Some(name)) = (path.parent(), path.file_name()) else {
        let source = io::Error::new(io::ErrorKind::InvalidInput, "not a file path");
        return Err(io_error("create", path)(source));
    };
    fs::create_dir_all(directory).map_err(io_error("create", directory))?;

    let (temporary, mut file) = create_temporary(directory, name)?;
    let result = file
        .write_all(contents)
        .and_then(|()| file.sync_all())
        .map_err(io_error("write", &temporary))
        .and_then(|()| {
            fs::hard_link(&temporary, path).map_err(|source| match source.kind() {
                io::ErrorKind::AlreadyExists => InitError::Exists(path.to_path_buf()),
                _ => io_error("create", path)(source),
            })
        });
    // the temporary name is only a staging link, target keeps the data
    if let Err(error) = fs::remove_file(&temporary)
        && result.is_ok()
    {
        crate::cli::report(format_args!(
            "could not remove {}: {error}",
            temporary.display()
        ));
    }
    result
}

/// creates a staging file this run owns. A taken name belongs to another run,
/// which containers sharing a directory can give the same PID, so it is skipped
fn create_temporary(directory: &Path, name: &OsStr) -> Result<(PathBuf, File), InitError> {
    let mut attempt = 0_u32;
    loop {
        let mut temporary_name = OsString::from(".");
        temporary_name.push(name);
        temporary_name.push(format!(".init-{}-{attempt}", std::process::id()));
        let temporary = directory.join(temporary_name);
        match File::create_new(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
            Err(error) => return Err(io_error("create", &temporary)(error)),
        }
    }
}

fn io_error(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> InitError {
    let path = path.to_path_buf();
    move |source| InitError::Io {
        action,
        path,
        source,
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::{InitError, OVERRIDES, write};

    struct TestDirectory(PathBuf);

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn test_directory(name: &str) -> TestDirectory {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        TestDirectory(
            std::env::temp_dir().join(format!("sweets-init-{name}-{}-{nanos}", std::process::id())),
        )
    }

    fn load(name: &str, source: &str) {
        if let Err(error) = sweets_config::load_source(name, source.as_bytes()) {
            panic!("{name} template is not a valid configuration: {error}");
        }
    }

    #[test]
    fn templates_and_their_examples_are_valid_configurations() {
        load("overrides.lua", OVERRIDES);

        let examples = OVERRIDES
            .split_once("-- Examples.")
            .map_or("", |(_, examples)| examples)
            .lines()
            .skip(1)
            .filter_map(|line| {
                let code = line.strip_prefix("-- ")?;
                // Example declarations start at column zero; their table
                // fields are indented. Keep surrounding prose commented.
                (code.starts_with("sweets.")
                    || code.starts_with("local ")
                    || code.starts_with("    ")
                    || code == "})"
                    || code == "}")
                    .then_some(code)
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            examples.contains("sweets."),
            "override examples are missing"
        );
        load("overrides-uncommented.lua", &examples);
    }

    #[test]
    fn an_existing_file_or_symlink_is_never_replaced() {
        let directory = test_directory("existing");
        let path = directory.0.join("nested").join("sweets.lua");

        let written =
            write(Some(path.clone())).unwrap_or_else(|error| panic!("first write failed: {error}"));
        assert_eq!(written, path);
        fs::write(&path, "-- mine\n").unwrap_or_else(|error| panic!("edit failed: {error}"));

        let again = write(Some(path.clone()));
        assert!(matches!(again, Err(InitError::Exists(_))));
        let contents =
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("read failed: {error}"));
        assert_eq!(contents, "-- mine\n");

        let link = directory.0.join("link.lua");
        std::os::unix::fs::symlink(directory.0.join("missing.lua"), &link)
            .unwrap_or_else(|error| panic!("symlink failed: {error}"));
        assert!(matches!(write(Some(link)), Err(InitError::Exists(_))));

        let entries = fs::read_dir(directory.0.join("nested")).map_or(0, |entries| entries.count());
        assert_eq!(entries, 1, "a staging file was left behind");
    }

    #[test]
    fn staging_entries_of_another_run_are_kept() {
        let directory = test_directory("staging");
        fs::create_dir_all(&directory.0).expect("create test directory");
        let staging = |attempt: u32| {
            directory
                .0
                .join(format!(".sweets.lua.init-{}-{attempt}", std::process::id()))
        };
        fs::write(staging(0), "-- other run\n").expect("write staging file");
        std::os::unix::fs::symlink("missing.lua", staging(1)).expect("create staging link");

        let path = directory.0.join("sweets.lua");
        write(Some(path.clone())).expect("a taken staging name is skipped");

        assert_eq!(fs::read_to_string(&path).expect("read config"), OVERRIDES);
        assert_eq!(
            fs::read_to_string(staging(0)).expect("the other file is kept"),
            "-- other run\n"
        );
        assert!(staging(1).is_symlink());
        let entries = fs::read_dir(&directory.0).map_or(0, |entries| entries.count());
        assert_eq!(entries, 3, "only this run's staging file is removed");
    }
}
