mod bindings;
mod diagnostic;
mod icons;
pub(crate) use icons::IconLookup;
pub(crate) mod hints;
mod mode;
pub(crate) mod overview;
mod render;
mod state;
mod switcher;
pub(crate) mod tabs;
pub(crate) mod worker;

pub(crate) use bindings::{BindingsContent, BindingsOverlay};
pub(crate) use diagnostic::ConfigErrorBarContent;
pub(crate) use mode::{ModeIndicator, ModeIndicatorContent};
pub(crate) use state::{ConfigErrorBars, output_spec};
pub(crate) use switcher::{SwitcherContent, SwitcherIcon, SwitcherOverlay, SwitcherRow};
#[cfg(test)]
pub(crate) use worker::RenderedOverlay;
pub(crate) use worker::{
    BindingsRequest, BindingsResult, ConfigErrorBarRequest, ConfigErrorBarResult,
    IndicatorOutputSpec, ModeIndicatorRequest, ModeIndicatorResult, SwitcherRequest,
    SwitcherResult,
};
pub(crate) use worker::{NotifyLoader, NotifyRequest, NotifyResult, NotifyWorker};

const DISPLAY_ERROR_BYTES: usize = 64 * 1024;
const TRUNCATION_SUFFIX: &str = "\n[configuration error truncated]";

pub(crate) fn bounded_text(text: &str, maximum_bytes: usize, suffix: &str) -> String {
    if text.len() <= maximum_bytes {
        return text.to_owned();
    }
    let mut end = maximum_bytes.saturating_sub(suffix.len());
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    format!("{}{suffix}", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::{DISPLAY_ERROR_BYTES, TRUNCATION_SUFFIX, bounded_text};

    #[test]
    fn display_error_bound_preserves_utf8_and_marks_truncation() {
        let message = "é".repeat(DISPLAY_ERROR_BYTES);
        let bounded = bounded_text(&message, DISPLAY_ERROR_BYTES, TRUNCATION_SUFFIX);

        assert!(bounded.len() <= DISPLAY_ERROR_BYTES);
        assert!(bounded.ends_with(TRUNCATION_SUFFIX));
        assert!(std::str::from_utf8(bounded.as_bytes()).is_ok());
    }
}
