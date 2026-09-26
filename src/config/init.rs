//! writes a starter user configuration for `sweets --init-config`.

use std::{
    ffi::OsString,
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

const OVERRIDES: &str = include_str!("../../config/overrides.lua");
const DEFAULTS: &str = include_str!("../../config/sweets.lua");

const FULL_HEADER: &str = "\
-- Sweets user configuration (full copy of the defaults)
--
-- Sweets still loads the installed defaults first, then this file. Anything
-- declared here overrides them, so later default changes will not reach those
-- settings. Delete the parts you do not change to keep getting new defaults.
--
-- Saving this file reloads it. Check it with `sweets --check-config`.
-- You can split it into more files with sweets.include(\"rules.lua\").
--
-- Undeclared variables are errors. Use true/false, quote strings, and declare
-- variables before use.
";

/// which starter file to write
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Template {
    /// commented examples only, so every default stays live
    Overrides,
    /// every installed default, under a user-file header
    Full,
}

impl Template {
    fn contents(self) -> String {
        match self {
            Self::Overrides => OVERRIDES.to_owned(),
            Self::Full => full_copy(),
        }
    }
}

/// installed header says not to edit that copy, so it is swapped out
fn full_copy() -> String {
    let body = DEFAULTS
        .split_once("\n\n")
        .map_or(DEFAULTS, |(_, body)| body);
    format!("{FULL_HEADER}\n{body}")
}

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

/// writes the template to `path`, or to the standard user path, and returns
/// where it went. An existing file or symlink is never replaced.
pub(crate) fn write(path: Option<PathBuf>, template: Template) -> Result<PathBuf, InitError> {
    let path = match path {
        Some(path) => std::path::absolute(&path).map_err(io_error("resolve", &path))?,
        None => sweets_config::resolve_user_path().map_err(InitError::Path)?,
    };
    write_new(&path, template.contents().as_bytes())?;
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

    let mut temporary_name = OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(format!(".init-{}", std::process::id()));
    let temporary = directory.join(temporary_name);

    let result = write_temporary(&temporary, contents).and_then(|()| {
        fs::hard_link(&temporary, path).map_err(|source| match source.kind() {
            io::ErrorKind::AlreadyExists => InitError::Exists(path.to_path_buf()),
            _ => io_error("create", path)(source),
        })
    });
    // the temporary name is only a staging link, target keeps the data
    if let Err(error) = fs::remove_file(&temporary)
        && result.is_ok()
    {
        eprintln!("could not remove {}: {error}", temporary.display());
    }
    result
}

fn write_temporary(path: &Path, contents: &[u8]) -> Result<(), InitError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io_error("create", path))?;
    file.write_all(contents)
        .and_then(|()| file.sync_all())
        .map_err(io_error("write", path))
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

    use super::{InitError, OVERRIDES, Template, full_copy, write};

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
        let full = full_copy();
        load("full.lua", &full);
        assert!(!full.contains("Do not edit the installed copy"));

        let examples = OVERRIDES
            .split_once("-- Examples.")
            .map_or("", |(_, examples)| examples)
            .lines()
            .skip(1)
            .filter_map(|line| {
                let code = line.strip_prefix("-- ")?;
                // Example declarations start at column zero; their table
                // fields are indented. Keep surrounding prose commented.
                (code.starts_with("sweets.") || code.starts_with("    ") || code == "})")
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

        let written = write(Some(path.clone()), Template::Overrides)
            .unwrap_or_else(|error| panic!("first write failed: {error}"));
        assert_eq!(written, path);
        fs::write(&path, "-- mine\n").unwrap_or_else(|error| panic!("edit failed: {error}"));

        let again = write(Some(path.clone()), Template::Full);
        assert!(matches!(again, Err(InitError::Exists(_))));
        let contents =
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("read failed: {error}"));
        assert_eq!(contents, "-- mine\n");

        let link = directory.0.join("link.lua");
        std::os::unix::fs::symlink(directory.0.join("missing.lua"), &link)
            .unwrap_or_else(|error| panic!("symlink failed: {error}"));
        assert!(matches!(
            write(Some(link), Template::Overrides),
            Err(InitError::Exists(_))
        ));

        let entries = fs::read_dir(directory.0.join("nested")).map_or(0, |entries| entries.count());
        assert_eq!(entries, 1, "a staging file was left behind");
    }
}
