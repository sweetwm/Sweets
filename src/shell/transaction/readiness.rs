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

#[cfg(test)]
mod tests {
    use super::entering_requires_resend;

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
}
