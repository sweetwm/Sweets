use std::{env, fs, path::Path, process::Command};

fn main() {
    for name in ["SWEETS_BUILD_REVISION", "SWEETS_BUILD_MODIFIED", "RUSTC"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    for path in [
        "build.rs",
        "Cargo.toml",
        "Cargo.lock",
        "src",
        "crates",
        "config",
        "packaging",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    provenance();
    toolchain();
    smithay();
}

fn provenance() {
    let revision = env::var("SWEETS_BUILD_REVISION")
        .ok()
        .or_else(|| git(&["rev-parse", "HEAD"]));
    let modified = env::var("SWEETS_BUILD_MODIFIED").ok().or_else(|| {
        git(&["status", "--porcelain", "--untracked-files=normal"])
            .map(|status| (!status.is_empty()).to_string())
    });
    // follow worktree indirection as well as branch changes without embedding paths
    for name in ["HEAD", "index", "packed-refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    if let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&["rev-parse", "--git-path", &reference])
    {
        println!("cargo:rerun-if-changed={path}");
    }
    if let Some(files) = git(&[
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ]) {
        for file in files
            .split('\0')
            .filter(|file| !file.is_empty() && !file.contains(['\n', '\r']))
        {
            println!("cargo:rerun-if-changed={file}");
        }
    }
    emit(
        "REVISION",
        revision
            .as_deref()
            .filter(|value| value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .unwrap_or("unknown"),
    );
    emit(
        "MODIFIED",
        modified
            .as_deref()
            .filter(|value| matches!(*value, "true" | "false"))
            .unwrap_or("unknown"),
    );
}

fn toolchain() {
    emit("TARGET", &env::var("TARGET").unwrap_or_default());
    let out = env::var("OUT_DIR").unwrap_or_default();
    let profile = Path::new(&out)
        .ancestors()
        .nth(3)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    emit("PROFILE", profile.unwrap_or("unknown"));
    let rustc = env::var_os("RUSTC").and_then(|rustc| {
        Command::new(rustc)
            .arg("--version")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
    });
    emit("RUSTC", rustc.as_deref().unwrap_or("unknown").trim());
}

fn smithay() {
    // read the pinned revision and feature list from their authoritative manifest
    let manifest = fs::read_to_string("Cargo.toml").unwrap_or_default();
    let smithay = manifest.split("\nsmithay = {").nth(1).unwrap_or_default();
    let revision = smithay
        .split("rev = \"")
        .nth(1)
        .and_then(|value| value.split('"').next());
    emit("SMITHAY_REVISION", revision.unwrap_or("unknown"));
    let features = smithay
        .split("features = [")
        .nth(1)
        .and_then(|value| value.split(']').next())
        .unwrap_or_default();
    let features = features
        .split('"')
        .enumerate()
        .filter(|(index, _)| index % 2 == 1)
        .map(|(_, value)| value)
        .collect::<Vec<_>>();
    emit("SMITHAY_FEATURES", &features.join(","));
}

fn emit(name: &str, value: &str) {
    let value: String = value
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    println!("cargo:rustc-env=SWEETS_META_{name}={value}");
}

fn git(arguments: &[&str]) -> Option<String> {
    // an extracted archive inside another checkout must not inherit its identity
    if !Path::new(".git").exists() {
        return None;
    }
    Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(arguments)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_owned())
}
