pub(in crate::protocol) struct ResourceQuota {
    active: usize,
    limit: usize,
}

impl ResourceQuota {
    pub(in crate::protocol) const fn new(limit: usize) -> Self {
        Self { active: 0, limit }
    }

    pub(in crate::protocol) fn reserve(&mut self) -> bool {
        if self.active == self.limit {
            return false;
        }
        self.active += 1;
        true
    }

    pub(in crate::protocol) fn release(&mut self) {
        self.active = self.active.saturating_sub(1);
    }

    pub(in crate::protocol) const fn active(&self) -> usize {
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::ResourceQuota;

    #[test]
    fn virtual_device_quota_is_bounded_and_disconnect_safe() {
        let mut quota = ResourceQuota::new(2);

        assert!(quota.reserve());
        assert!(quota.reserve());
        assert!(!quota.reserve());
        assert_eq!(quota.active(), 2);

        quota.release();
        assert!(quota.reserve());
        quota.release();
        quota.release();
        quota.release();
        assert_eq!(quota.active(), 0);
    }
}
