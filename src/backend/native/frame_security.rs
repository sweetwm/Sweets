#[derive(Default)]
pub(super) struct PendingPageFlip {
    pending: bool,
    secure: bool,
}

impl PendingPageFlip {
    pub(super) fn is_pending(&self) -> bool {
        self.pending
    }

    pub(super) fn queue(&mut self, secure: bool) {
        self.pending = true;
        self.secure = secure;
    }

    pub(super) fn clear(&mut self) {
        self.pending = false;
        self.secure = false;
    }

    pub(super) fn take_pending(&mut self) -> bool {
        let pending = self.pending;
        self.clear();
        pending
    }

    pub(super) fn complete(&mut self, submitted: bool) -> bool {
        let secure = submitted && self.pending && self.secure;
        self.clear();
        secure
    }
}

#[cfg(test)]
mod tests {
    use super::PendingPageFlip;

    #[test]
    fn stale_desktop_flip_cannot_confirm_a_later_secure_scene() {
        let mut flip = PendingPageFlip::default();
        flip.queue(false);

        assert!(flip.is_pending());
        assert!(!flip.complete(true));

        flip.queue(true);
        assert!(flip.complete(true));
        assert!(!flip.is_pending());
    }

    #[test]
    fn cancelled_or_unsubmitted_secure_flip_does_not_confirm() {
        let mut flip = PendingPageFlip::default();
        flip.queue(true);
        assert!(!flip.complete(false));

        flip.queue(true);
        flip.clear();
        assert!(!flip.complete(true));
    }

    #[test]
    fn session_pause_remembers_and_clears_an_interrupted_flip() {
        let mut flip = PendingPageFlip::default();
        flip.queue(false);

        assert!(flip.take_pending());
        assert!(!flip.is_pending());
        assert!(!flip.take_pending());
    }
}
