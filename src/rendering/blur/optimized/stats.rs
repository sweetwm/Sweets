#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct OptimizedBlurStats {
    pub(crate) resource_sets: u64,
    pub(crate) source_renders: u64,
    pub(crate) blur_renders: u64,
    pub(crate) releases: u64,
    pub(crate) failures: u64,
    pub(crate) occlusion_culls: u64,
}

impl OptimizedBlurStats {
    pub(crate) fn saturating_delta(self, previous: Self) -> Self {
        Self {
            resource_sets: self.resource_sets.saturating_sub(previous.resource_sets),
            source_renders: self.source_renders.saturating_sub(previous.source_renders),
            blur_renders: self.blur_renders.saturating_sub(previous.blur_renders),
            releases: self.releases.saturating_sub(previous.releases),
            failures: self.failures.saturating_sub(previous.failures),
            occlusion_culls: self
                .occlusion_culls
                .saturating_sub(previous.occlusion_culls),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::OptimizedBlurStats;

    #[test]
    fn profiler_deltas_saturate_across_counter_baseline_changes() {
        let previous = OptimizedBlurStats {
            resource_sets: 4,
            source_renders: 8,
            blur_renders: 7,
            releases: 3,
            failures: 2,
            occlusion_culls: 11,
        };
        let current = OptimizedBlurStats {
            resource_sets: 6,
            source_renders: 13,
            blur_renders: 8,
            releases: 3,
            failures: 1,
            occlusion_culls: 18,
        };
        assert_eq!(
            current.saturating_delta(previous),
            OptimizedBlurStats {
                resource_sets: 2,
                source_renders: 5,
                blur_renders: 1,
                releases: 0,
                failures: 0,
                occlusion_culls: 7,
            }
        );
    }
}
