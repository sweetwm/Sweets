mod render;
mod state;
mod worker;

pub(crate) use state::{ConfigErrorBars, output_spec};
pub(crate) use worker::{
    ConfigErrorBarLoader, ConfigErrorBarRequest, ConfigErrorBarResult, ConfigErrorBarWorker,
};

const DISPLAY_ERROR_BYTES: usize = 64 * 1024;
const TRUNCATION_SUFFIX: &str = "\n[configuration error truncated]";

fn bounded_message(message: &str) -> String {
    if message.len() <= DISPLAY_ERROR_BYTES {
        return message.to_owned();
    }
    let mut end = DISPLAY_ERROR_BYTES.saturating_sub(TRUNCATION_SUFFIX.len());
    while !message.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    format!("{}{TRUNCATION_SUFFIX}", &message[..end])
}

#[cfg(test)]
mod tests {
    use super::{DISPLAY_ERROR_BYTES, TRUNCATION_SUFFIX, bounded_message};

    #[test]
    fn display_error_bound_preserves_utf8_and_marks_truncation() {
        let message = "é".repeat(DISPLAY_ERROR_BYTES);
        let bounded = bounded_message(&message);

        assert!(bounded.len() <= DISPLAY_ERROR_BYTES);
        assert!(bounded.ends_with(TRUNCATION_SUFFIX));
        assert!(std::str::from_utf8(bounded.as_bytes()).is_ok());
    }
}
