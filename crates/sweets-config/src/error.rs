use std::{error::Error, fmt, fmt::Write as _, path::PathBuf};

const MAX_DETAIL_CHARS: usize = 768;
const MAX_FORMATTED_CHARS: usize = 4_096;

/// broad failure category for configuration diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigErrorKind {
    /// the standard user configuration path could not be determined.
    Path,
    /// the configuration file could not be read.
    Read,
    /// the source exceeded the configured source-size bound.
    SourceTooLarge,
    /// lua evaluation or typed validation failed.
    Invalid,
}

/// a bounded configuration diagnostic with its source path.
#[derive(Debug)]
pub struct ConfigError {
    kind: ConfigErrorKind,
    path: Option<PathBuf>,
    line: Option<u32>,
    detail: String,
    presentation_detail: String,
}

impl ConfigError {
    /// rejects a configuration whose referenced resource could not be prepared
    pub fn invalid_resource(path: PathBuf, detail: impl fmt::Display) -> Self {
        Self::new(ConfigErrorKind::Invalid, Some(path), detail)
    }

    pub(crate) fn new(
        kind: ConfigErrorKind,
        path: Option<PathBuf>,
        detail: impl fmt::Display,
    ) -> Self {
        let detail = sanitize_detail(&bounded_detail(detail));
        Self {
            kind,
            path,
            line: None,
            presentation_detail: detail.clone(),
            detail,
        }
    }

    pub(crate) fn with_root(
        kind: ConfigErrorKind,
        path: Option<PathBuf>,
        root: &std::path::Path,
        detail: impl fmt::Display,
    ) -> Self {
        let detail = bounded_detail(detail);
        let presentation_detail = sanitize_detail(&detail);
        let mut bounded = BoundedWriter::default();
        let _ = write!(&mut bounded, "root {}: {detail}", root.display());
        Self {
            kind,
            path,
            line: None,
            detail: sanitize_detail(&bounded.text),
            presentation_detail,
        }
    }

    pub(crate) fn at_line(mut self, line: usize) -> Self {
        self.line = u32::try_from(line).ok();
        self
    }

    /// failure category.
    pub fn kind(&self) -> ConfigErrorKind {
        self.kind
    }

    /// configuration source associated with the failure, when known.
    pub fn path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }

    /// line of the declaration a check after evaluation refused; an error raised
    /// during evaluation carries its line in the detail instead.
    pub fn line(&self) -> Option<u32> {
        self.line
    }

    /// bounded, sanitized failure detail without the category or source prefix.
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// user-facing detail without internal configuration-root context.
    pub fn presentation_detail(&self) -> &str {
        &self.presentation_detail
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.kind {
            ConfigErrorKind::Path => "cannot resolve configuration path",
            ConfigErrorKind::Read => "cannot read configuration",
            ConfigErrorKind::SourceTooLarge => "configuration source is too large",
            ConfigErrorKind::Invalid => "invalid configuration",
        };
        match &self.path {
            Some(path) if let Some(line) = self.line => write!(
                formatter,
                "{label} at {}:{line}: {}",
                path.display(),
                self.detail
            ),
            Some(path) => write!(formatter, "{label} at {}: {}", path.display(), self.detail),
            None => write!(formatter, "{label}: {}", self.detail),
        }
    }
}

impl Error for ConfigError {}

fn bounded_detail(detail: impl fmt::Display) -> String {
    let mut bounded = BoundedWriter::default();
    let _ = write!(&mut bounded, "{detail}");
    bounded.text
}

fn sanitize_detail(detail: &str) -> String {
    let (root, location) =
        detail
            .split_once("stack traceback:")
            .map_or((detail, None), |(root, trace)| {
                let location = trace
                    .lines()
                    .map(str::trim)
                    .find(|line| line.contains("[string") && line.contains("]:"));
                (root, location)
            });
    let mut collapsed = root.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(location) = location {
        collapsed.push_str(" at ");
        collapsed.push_str(&location.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    let mut result = collapsed.chars().take(MAX_DETAIL_CHARS).collect::<String>();
    if collapsed.chars().count() > MAX_DETAIL_CHARS {
        result.push('…');
    }
    result
}

#[derive(Default)]
struct BoundedWriter {
    text: String,
    chars: usize,
}

impl fmt::Write for BoundedWriter {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        for character in value.chars() {
            if self.chars == MAX_FORMATTED_CHARS {
                return Err(fmt::Error);
            }
            self.text.push(if character.is_control() {
                ' '
            } else {
                character
            });
            self.chars += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{ConfigError, ConfigErrorKind};

    #[test]
    fn loader_root_is_retained_but_excluded_from_presentation() {
        for (root, failure) in [
            (
                "/usr/share/sweets/sweets.lua",
                "/home/test/.config/sweets/sweets.lua",
            ),
            (
                "/home/test/.config/sweets/sweets.lua",
                "/home/test/.config/sweets/parts/input.lua",
            ),
            (
                "/usr/share/sweets/sweets.lua",
                "/usr/share/sweets/sweets.lua",
            ),
        ] {
            let error = ConfigError::with_root(
                ConfigErrorKind::Invalid,
                Some(failure.into()),
                Path::new(root),
                "runtime error: invalid value",
            );

            assert_eq!(
                error.detail(),
                format!("root {root}: runtime error: invalid value")
            );
            assert_eq!(error.presentation_detail(), "runtime error: invalid value");
            assert_eq!(error.path(), Some(Path::new(failure)));
            assert!(error.to_string().contains(&format!("root {root}:")));
        }
    }
}
