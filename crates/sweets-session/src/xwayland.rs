use std::{ffi::OsStr, process::Command};

use crate::{environment, log_archive::SessionLog};

const MINIMUM_VERSION: Version = Version::new(24, 1, 0);
const ACCEPTED_VERSION: Version = Version::new(24, 1, 13);

pub(crate) fn probe(session_log: &mut SessionLog) {
    let Some(path) = environment::find_on_path(OsStr::new("Xwayland")) else {
        session_log
            .warn("Xwayland was not found in PATH; native Wayland applications remain available");
        return;
    };

    let output = match Command::new(&path).arg("-version").output() {
        Ok(output) if output.status.success() => output,
        Ok(_) | Err(_) => {
            session_log.warn(&format!(
                "Xwayland version probe failed at {}; compositor startup will retry once",
                path.display()
            ));
            return;
        }
    };
    let mut combined = output.stdout;
    combined.extend_from_slice(&output.stderr);
    let version_text = parse_version_text(&String::from_utf8_lossy(&combined));
    session_log.log(&format!(
        "Xwayland path={} version={} accepted={ACCEPTED_VERSION}",
        path.display(),
        version_text.as_deref().unwrap_or("<unknown>")
    ));

    let Some(version_text) = version_text else {
        session_log.warn(&format!(
            "could not parse the Xwayland version; minimum supported version is {MINIMUM_VERSION}"
        ));
        return;
    };
    let Some(version) = Version::parse(&version_text) else {
        session_log.warn(&format!(
            "could not parse the Xwayland version; minimum supported version is {MINIMUM_VERSION}"
        ));
        return;
    };
    if version < MINIMUM_VERSION {
        session_log.warn(&format!(
            "Xwayland {version} is older than supported minimum {MINIMUM_VERSION}; native Wayland applications remain available"
        ));
    }
}

fn parse_version_text(output: &str) -> Option<String> {
    const MARKER: &str = "Xwayland Version ";
    let tail = output.split_once(MARKER)?.1;
    let version = tail
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .collect::<String>();
    (!version.is_empty()).then_some(version)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    major: u32,
    minor: u32,
    patch: u32,
}

impl Version {
    const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    fn parse(value: &str) -> Option<Self> {
        let mut components = value.split('.');
        let major = components.next()?.parse().ok()?;
        let minor = components.next().unwrap_or("0").parse().ok()?;
        let patch = components.next().unwrap_or("0").parse().ok()?;
        if components.any(|component| component.parse::<u32>().is_err()) {
            return None;
        }
        Some(Self::new(major, minor, patch))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::{MINIMUM_VERSION, Version, parse_version_text};

    #[test]
    fn extracts_the_xwayland_version_line() {
        let output = "xorg-server 24.1.13\nXwayland Version 24.1.13\n";
        assert_eq!(parse_version_text(output).as_deref(), Some("24.1.13"));
        assert_eq!(parse_version_text("Xwayland failed"), None);
    }

    #[test]
    fn compares_numeric_version_components() {
        assert!(Version::parse("24.1").is_some_and(|version| version >= MINIMUM_VERSION));
        assert!(Version::parse("24.0.99").is_some_and(|version| version < MINIMUM_VERSION));
        assert!(Version::parse("invalid").is_none());
    }
}
