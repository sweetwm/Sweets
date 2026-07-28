use std::{
    env,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::{Config, ConfigError, ConfigErrorKind, lua};

const MAX_SOURCE_BYTES: u64 = 256 * 1024;

/// Whether a load used a file or the defaults for a missing user file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigOrigin {
    /// A configuration file was evaluated.
    File,
    /// The resolved user file did not exist, so authoritative defaults were used.
    MissingDefaults,
}

/// The result of resolving and loading the standard user configuration.
#[derive(Debug)]
pub struct ConfigLoad {
    path: PathBuf,
    config: Config,
    origin: ConfigOrigin,
}

impl ConfigLoad {
    /// Resolved source path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Fully owned, validated configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Whether the source was present.
    pub fn origin(&self) -> ConfigOrigin {
        self.origin
    }

    /// Consumes the load result and returns its owned configuration.
    pub fn into_config(self) -> Config {
        self.config
    }
}

/// Resolves `$XDG_CONFIG_HOME/sweets/sweets.lua`, falling back to
/// `$HOME/.config/sweets/sweets.lua`.
pub fn resolve_user_path() -> Result<PathBuf, ConfigError> {
    resolve_from(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

/// Loads the standard user path. A missing file is a successful default load.
pub fn load_user() -> Result<ConfigLoad, ConfigError> {
    let path = resolve_user_path()?;
    match read_source(&path) {
        Ok(source) => {
            let config = load_source(&path, &source)?;
            Ok(ConfigLoad {
                path,
                config,
                origin: ConfigOrigin::File,
            })
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(ConfigLoad {
            path,
            config: Config::default(),
            origin: ConfigOrigin::MissingDefaults,
        }),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Err(source_too_large(&path)),
        Err(error) => Err(ConfigError::new(ConfigErrorKind::Read, Some(path), error)),
    }
}

/// Loads an explicitly named file. Missing files are errors.
pub fn load_explicit(path: impl AsRef<Path>) -> Result<Config, ConfigError> {
    let path = path.as_ref();
    let source = read_source(path).map_err(|error| {
        if error.kind() == io::ErrorKind::FileTooLarge {
            source_too_large(path)
        } else {
            ConfigError::new(ConfigErrorKind::Read, Some(path.to_path_buf()), error)
        }
    })?;
    load_source(path, &source)
}

/// Evaluates source bytes under the complete sandbox and returns owned types.
pub fn load_source(path: impl AsRef<Path>, source: &[u8]) -> Result<Config, ConfigError> {
    let path = path.as_ref();
    if source.len() as u64 > MAX_SOURCE_BYTES {
        return Err(source_too_large(path));
    }
    lua::evaluate(path, source)
}

fn resolve_from(
    xdg_config_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Result<PathBuf, ConfigError> {
    let base = xdg_config_home
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .map(|path| path.join(".config"))
        })
        .ok_or_else(|| {
            ConfigError::new(
                ConfigErrorKind::Path,
                None,
                "neither XDG_CONFIG_HOME nor HOME is set",
            )
        })?;
    if !base.is_absolute() {
        return Err(ConfigError::new(
            ConfigErrorKind::Path,
            None,
            "XDG_CONFIG_HOME and HOME must resolve to an absolute path",
        ));
    }
    Ok(base.join("sweets").join("sweets.lua"))
}

fn read_source(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "source exceeds 256 KiB",
        ));
    }
    let mut source = Vec::new();
    file.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut source)?;
    if source.len() as u64 > MAX_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "source exceeds 256 KiB",
        ));
    }
    Ok(source)
}

fn source_too_large(path: &Path) -> ConfigError {
    ConfigError::new(
        ConfigErrorKind::SourceTooLarge,
        Some(path.to_path_buf()),
        "maximum source size is 256 KiB",
    )
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::resolve_from;

    #[test]
    fn path_resolution_prefers_xdg_and_falls_back_to_home() {
        let xdg = resolve_from(
            Some(OsString::from("/xdg")),
            Some(OsString::from("/home/user")),
        )
        .expect("test path should resolve");
        assert_eq!(xdg, std::path::Path::new("/xdg/sweets/sweets.lua"));

        let home = resolve_from(None, Some(OsString::from("/home/user")))
            .expect("test path should resolve");
        assert_eq!(
            home,
            std::path::Path::new("/home/user/.config/sweets/sweets.lua")
        );

        assert!(resolve_from(Some(OsString::from("relative")), None).is_err());
    }
}
