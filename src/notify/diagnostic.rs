use std::path::Path;

use sweets_config::{ConfigError, ConfigErrorKind};

use super::{DISPLAY_ERROR_BYTES, TRUNCATION_SUFFIX, bounded_text};

const MESSAGE_BYTES: usize = 48 * 1024;
const PATH_BYTES: usize = 15 * 1024;
const SOURCE_BYTES: usize = 512;
const ELLIPSIS: &str = "…";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ConfigErrorBarContent {
    pub(super) title: &'static str,
    pub(super) hint: &'static str,
    pub(super) badge: &'static str,
    pub(super) source: Option<String>,
    pub(super) message: String,
    pub(super) path: Option<String>,
}

impl ConfigErrorBarContent {
    pub(crate) fn from_config_error(error: &ConfigError) -> Self {
        let badge = match error.kind() {
            ConfigErrorKind::Path => "PATH ERROR",
            ConfigErrorKind::Read => "READ ERROR",
            ConfigErrorKind::SourceTooLarge => "SOURCE TOO LARGE",
            ConfigErrorKind::Invalid => "INVALID CONFIG",
        };
        let mut content = Self::new(badge, error.path(), error.presentation_detail());
        if let (Some(path), Some(line)) = (error.path(), error.line()) {
            content.source = Some(source_label(path, Some(line)));
        }
        content
    }

    pub(crate) fn apply_error(path: &Path, error: impl std::fmt::Display) -> Self {
        Self::new("APPLY ERROR", Some(path), &error.to_string())
    }

    pub(crate) fn shader_error(
        error: &crate::rendering::animation_shader::AnimationShaderError,
    ) -> Self {
        Self::new("SHADER ERROR", Some(&error.path), &error.to_string())
    }

    pub(crate) fn terminal_error(message: &str) -> Self {
        Self {
            title: "Sweets terminal error",
            hint: "Install a terminal or set MOD+Return · MOD+Shift+E dismisses",
            ..Self::new("TERMINAL ERROR", None, message)
        }
    }

    fn new(badge: &'static str, path: Option<&Path>, detail: &str) -> Self {
        let (line, message) = split_lua_location(detail);
        let source = path.map(|path| source_label(path, line));
        let path = path.map(|path| bounded_text(&path.to_string_lossy(), PATH_BYTES, ELLIPSIS));
        let message = if message.trim().is_empty() {
            "No additional details were provided.".to_owned()
        } else {
            bounded_text(message.trim(), MESSAGE_BYTES, TRUNCATION_SUFFIX)
        };
        let content = Self {
            title: "Sweets configuration error",
            hint: "Fix the configuration to clear · MOD+Shift+E dismisses",
            badge,
            source,
            message,
            path,
        };
        debug_assert!(content.display_bytes() <= DISPLAY_ERROR_BYTES);
        content
    }

    fn display_bytes(&self) -> usize {
        self.title.len()
            + self.hint.len()
            + self.badge.len()
            + self.source.as_ref().map_or(0, String::len)
            + self.message.len()
            + self.path.as_ref().map_or(0, String::len)
    }
}

fn source_label(path: &Path, line: Option<u32>) -> String {
    let name = path
        .file_name()
        .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
    match line {
        Some(line) => bounded_text(&format!("{name} · line {line}"), SOURCE_BYTES, ELLIPSIS),
        None => bounded_text(&name, SOURCE_BYTES, ELLIPSIS),
    }
}

fn split_lua_location(detail: &str) -> (Option<u32>, String) {
    let Some(marker_start) = detail.find("[string \"") else {
        return (None, detail.to_owned());
    };
    let after_marker = &detail[marker_start + "[string \"".len()..];
    let Some(name_end) = after_marker.find("\"]:") else {
        return (None, detail.to_owned());
    };
    let after_name = &after_marker[name_end + "\"]:".len()..];
    let line_end = after_name
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(after_name.len());
    let Ok(line) = after_name[..line_end].parse::<u32>() else {
        return (None, detail.to_owned());
    };
    let Some(after_line) = after_name[line_end..].strip_prefix(':') else {
        return (None, detail.to_owned());
    };

    let prefix = detail[..marker_start]
        .trim()
        .trim_end_matches(':')
        .trim_end();
    let prefix = prefix.strip_suffix(" at").unwrap_or(prefix).trim_end();
    let prefix = without_trailing_lua_c_frame(prefix);
    let suffix = after_line.trim();
    let suffix_is_context = suffix.is_empty()
        || suffix.starts_with("in ")
        || suffix.starts_with("at ")
        || suffix == "main chunk";
    let message = if suffix_is_context {
        prefix.to_owned()
    } else if prefix.is_empty() || matches!(prefix, "syntax error" | "runtime error" | "error") {
        suffix.to_owned()
    } else if let Some(context) = prefix.strip_suffix("syntax error") {
        let context = context.trim_end_matches(':').trim_end();
        if context.is_empty() {
            suffix.to_owned()
        } else {
            format!("{context}: {suffix}")
        }
    } else {
        format!("{prefix}: {suffix}")
    };
    (Some(line), message)
}

fn without_trailing_lua_c_frame(prefix: &str) -> &str {
    let Some((message, frame)) = prefix.rsplit_once(" at [C]: in ") else {
        return prefix;
    };
    if message.trim().is_empty() || frame.trim().is_empty() {
        return prefix;
    }
    message.trim_end()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::ConfigErrorBarContent;

    #[test]
    fn an_error_found_after_evaluation_shows_its_line() {
        let error = sweets_config::load_source(
            Path::new("/tmp/parts/child.lua"),
            b"\nsweets.bind('F6', 'mode', 'resise')",
        )
        .expect_err("the mode is missing");
        let content = ConfigErrorBarContent::from_config_error(&error);
        assert_eq!(content.source.as_deref(), Some("child.lua · line 2"));
        assert_eq!(
            content.message,
            "binding `F6` names undeclared binding mode `resise`"
        );
    }

    #[test]
    fn syntax_diagnostic_separates_source_line_and_message() {
        let path = Path::new("/home/test/.config/sweets/sweets.lua");
        let content = ConfigErrorBarContent::new(
            "INVALID CONFIG",
            Some(path),
            "syntax error: [string \"/home/test/.config/sweets/sweets.lua\"]:18: syntax error near '}'",
        );

        assert_eq!(content.source.as_deref(), Some("sweets.lua · line 18"));
        assert_eq!(content.message, "syntax error near '}'");
        assert_eq!(
            content.path.as_deref(),
            Some("/home/test/.config/sweets/sweets.lua")
        );
        assert!(content.display_bytes() <= super::DISPLAY_ERROR_BYTES);
    }

    #[test]
    fn runtime_diagnostic_omits_lua_c_frames() {
        let path = Path::new("/home/test/.config/sweets/sweets.lua");
        for frame in ["metamethod 'index'", "field 'pointer'"] {
            let detail = format!(
                "runtime error: unknown global `trueee` at [C]: in {frame} [string \"/home/test/.config/sweets/sweets.lua\"]:42: in main chunk"
            );
            let content = ConfigErrorBarContent::new("INVALID CONFIG", Some(path), &detail);

            assert_eq!(content.source.as_deref(), Some("sweets.lua · line 42"));
            assert_eq!(content.message, "runtime error: unknown global `trueee`");
            assert!(!content.message.contains("[C]"));
            assert_eq!(
                content.path.as_deref(),
                Some("/home/test/.config/sweets/sweets.lua")
            );
        }
    }
}
