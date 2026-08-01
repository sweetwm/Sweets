use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use rustix::fs::Access;

pub(crate) fn validate_runtime_dir() -> Result<PathBuf, String> {
    let runtime_dir = nonempty_env("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| String::from("XDG_RUNTIME_DIR is not set"))?;
    if !runtime_dir.is_absolute() {
        return Err(format!(
            "XDG_RUNTIME_DIR must be absolute: {}",
            runtime_dir.display()
        ));
    }

    let metadata = fs::symlink_metadata(&runtime_dir).map_err(|_| {
        format!(
            "XDG_RUNTIME_DIR is not a real directory: {}",
            runtime_dir.display()
        )
    })?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
        return Err(format!(
            "XDG_RUNTIME_DIR is not a real directory: {}",
            runtime_dir.display()
        ));
    }

    let uid = rustix::process::getuid().as_raw();
    if metadata.uid() != uid {
        return Err(format!(
            "XDG_RUNTIME_DIR is not owned by uid {uid}: {}",
            runtime_dir.display()
        ));
    }
    let mode = metadata.permissions().mode() & 0o7777;
    if mode != 0o700 {
        return Err(format!(
            "XDG_RUNTIME_DIR must have mode 0700: {}",
            runtime_dir.display()
        ));
    }
    rustix::fs::access(&runtime_dir, Access::WRITE_OK | Access::EXEC_OK).map_err(|_| {
        format!(
            "XDG_RUNTIME_DIR is not writable and searchable: {}",
            runtime_dir.display()
        )
    })?;
    Ok(runtime_dir)
}

pub(crate) fn find_sweets() -> Result<PathBuf, String> {
    if let Some(binary) = nonempty_env("SWEETS_BINARY").map(PathBuf::from) {
        return executable(&binary)
            .then_some(binary.clone())
            .ok_or_else(|| format!("SWEETS_BINARY is not executable: {}", binary.display()));
    }

    if let Ok(current_executable) = env::current_exe()
        && let Some(directory) = current_executable.parent()
    {
        let adjacent = directory.join("sweets");
        if executable(&adjacent) {
            return Ok(adjacent);
        }
    }

    let path = nonempty_env("PATH")
        .ok_or_else(|| String::from("cannot find sweets; install it or set SWEETS_BINARY"))?;
    for directory in env::split_paths(&path) {
        let candidate = directory.join("sweets");
        if executable(&candidate) {
            return Ok(candidate);
        }
    }
    Err(String::from(
        "cannot find sweets; install it or set SWEETS_BINARY",
    ))
}

pub(crate) fn find_on_path(name: &OsStr) -> Option<PathBuf> {
    let path = nonempty_env("PATH")?;
    env::split_paths(&path)
        .map(|directory| directory.join(name))
        .find(|candidate| executable(candidate))
}

pub(crate) fn nonempty_env(name: &str) -> Option<OsString> {
    env::var_os(name).filter(|value| !value.is_empty())
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    metadata.file_type().is_file()
        && metadata.permissions().mode() & 0o111 != 0
        && rustix::fs::access(path, Access::EXEC_OK).is_ok()
}
