use crate::desktop::ViewId;

use super::super::view::{CommitEvidence, ConfigureFence, content_covers};

pub(super) struct ConfigureParticipant {
    pub(super) view_id: ViewId,
    pub(super) fence: ConfigureFence,
}

impl ConfigureParticipant {
    pub(super) fn is_ready(&self, evidence: CommitEvidence) -> bool {
        self.fence.is_ready(evidence)
    }
}

pub(super) fn entering_requires_resend(
    entering_presentation: bool,
    target_size: (i32, i32),
    committed_size: Option<(i32, i32)>,
) -> bool {
    entering_presentation && !content_covers(target_size, committed_size)
}

pub(super) fn paces_presented_output(
    waiting: bool,
    presented_output: Option<&str>,
    output_name: &str,
) -> bool {
    waiting && presented_output == Some(output_name)
}

#[cfg(test)]
mod tests {
    use super::{entering_requires_resend, paces_presented_output};

    #[test]
    fn entering_presentation_requires_covering_content_even_at_the_same_layout_size() {
        assert!(entering_requires_resend(
            true,
            (1_000, 1_000),
            Some((560, 400))
        ));
        assert!(!entering_requires_resend(
            true,
            (1_000, 1_000),
            Some((1_000, 1_000))
        ));
    }

    #[test]
    fn only_waiting_participants_are_paced_on_their_held_output() {
        assert!(paces_presented_output(true, Some("DP-2"), "DP-2"));
        assert!(!paces_presented_output(true, Some("DP-2"), "DP-1"));
        assert!(!paces_presented_output(false, Some("DP-2"), "DP-2"));
        assert!(!paces_presented_output(true, None, "DP-2"));
    }
}
