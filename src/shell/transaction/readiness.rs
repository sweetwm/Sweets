use smithay::utils::Serial;

use crate::desktop::ViewId;

pub(super) struct ResizeParticipant {
    pub(super) view_id: ViewId,
    pub(super) serial: Serial,
    pub(super) target_size: (i32, i32),
}

impl ResizeParticipant {
    pub(super) fn is_ready(
        &self,
        commit_serial: Serial,
        committed_size: Option<(i32, i32)>,
    ) -> bool {
        content_is_ready(self.serial, self.target_size, commit_serial, committed_size)
    }
}

pub(super) fn content_requires_commit(
    size_changed: bool,
    entering_presentation: bool,
    configure_sent: bool,
    target_size: (i32, i32),
    committed_size: Option<(i32, i32)>,
) -> bool {
    (size_changed && configure_sent)
        || (entering_presentation && !content_covers(target_size, committed_size))
}

fn content_covers(target_size: (i32, i32), committed_size: Option<(i32, i32)>) -> bool {
    committed_size.is_some_and(|size| size.0 >= target_size.0 && size.1 >= target_size.1)
}

fn content_is_ready(
    required_serial: Serial,
    target_size: (i32, i32),
    commit_serial: Serial,
    committed_size: Option<(i32, i32)>,
) -> bool {
    commit_serial.is_no_older_than(&required_serial) && content_covers(target_size, committed_size)
}

#[cfg(test)]
mod tests {
    use super::{content_is_ready, content_requires_commit};

    #[test]
    fn entering_presentation_requires_covering_content_even_at_the_same_layout_size() {
        assert!(content_requires_commit(
            false,
            true,
            false,
            (1_000, 1_000),
            Some((560, 400))
        ));
        assert!(!content_requires_commit(
            false,
            true,
            false,
            (1_000, 1_000),
            Some((1_000, 1_000))
        ));
    }

    #[test]
    fn participant_needs_serial_and_covering_content() {
        assert!(!content_is_ready(
            7_u32.into(),
            (800, 600),
            6_u32.into(),
            Some((800, 600))
        ));
        assert!(!content_is_ready(
            7_u32.into(),
            (800, 600),
            7_u32.into(),
            None
        ));
        assert!(!content_is_ready(
            7_u32.into(),
            (800, 600),
            7_u32.into(),
            Some((800, 200))
        ));
        assert!(content_is_ready(
            7_u32.into(),
            (800, 600),
            7_u32.into(),
            Some((800, 600))
        ));
        assert!(content_is_ready(
            7_u32.into(),
            (800, 600),
            8_u32.into(),
            Some((900, 700))
        ));
    }
}
