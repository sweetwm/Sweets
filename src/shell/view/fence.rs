use smithay::utils::Serial;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum ConfigureEmission {
    Xdg {
        serial: Serial,
    },
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Slice 2 defines the X11 fence contract before Slice 4 instantiates it"
        )
    )]
    X11 {
        configure_generation: u64,
        required_commit_epoch: u64,
    },
}

impl ConfigureEmission {
    pub(in crate::shell) fn fence(self, target_size: (i32, i32)) -> ConfigureFence {
        ConfigureFence {
            emission: self,
            target_size,
        }
    }

    pub(in crate::shell) fn requires_fence(
        self,
        size_changed: bool,
        entering_presentation: bool,
        target_size: (i32, i32),
        committed_size: Option<(i32, i32)>,
    ) -> bool {
        match self {
            Self::Xdg { .. } => {
                size_changed
                    || (entering_presentation && !content_covers(target_size, committed_size))
            }
            Self::X11 { .. } => {
                entering_presentation || !content_covers(target_size, committed_size)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct ConfigureFence {
    emission: ConfigureEmission,
    target_size: (i32, i32),
}

impl ConfigureFence {
    pub(in crate::shell) fn is_ready(self, evidence: CommitEvidence) -> bool {
        let order_is_ready = match (self.emission, evidence) {
            (
                ConfigureEmission::Xdg { serial: required },
                CommitEvidence::Xdg {
                    acknowledged,
                    content_size: _,
                },
            ) => acknowledged.is_no_older_than(&required),
            (
                ConfigureEmission::X11 {
                    configure_generation: _,
                    required_commit_epoch,
                },
                CommitEvidence::X11 {
                    commit_epoch,
                    content_size: _,
                },
            ) => commit_epoch >= required_commit_epoch,
            _ => false,
        };
        order_is_ready && content_covers(self.target_size, evidence.content_size())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum CommitEvidence {
    Xdg {
        acknowledged: Serial,
        content_size: Option<(i32, i32)>,
    },
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "defines X11 commit evidence before instantiates it"
        )
    )]
    X11 {
        commit_epoch: u64,
        content_size: Option<(i32, i32)>,
    },
}

impl CommitEvidence {
    fn content_size(self) -> Option<(i32, i32)> {
        match self {
            Self::Xdg { content_size, .. } | Self::X11 { content_size, .. } => content_size,
        }
    }
}

pub(in crate::shell) fn content_covers(
    target_size: (i32, i32),
    content_size: Option<(i32, i32)>,
) -> bool {
    content_size.is_some_and(|size| size.0 >= target_size.0 && size.1 >= target_size.1)
}

#[cfg(test)]
mod tests {
    use super::{CommitEvidence, ConfigureEmission};

    #[test]
    fn xdg_fence_requires_acknowledgement_and_covering_content() {
        let fence = ConfigureEmission::Xdg {
            serial: 7_u32.into(),
        }
        .fence((800, 600));

        assert!(!fence.is_ready(CommitEvidence::Xdg {
            acknowledged: 6_u32.into(),
            content_size: Some((800, 600)),
        }));
        assert!(!fence.is_ready(CommitEvidence::Xdg {
            acknowledged: 7_u32.into(),
            content_size: Some((800, 200)),
        }));
        assert!(fence.is_ready(CommitEvidence::Xdg {
            acknowledged: 8_u32.into(),
            content_size: Some((900, 700)),
        }));
    }

    #[test]
    fn x11_fence_requires_a_post_configure_covering_commit() {
        let fence = ConfigureEmission::X11 {
            configure_generation: 12,
            required_commit_epoch: 8,
        }
        .fence((800, 600));

        assert!(!fence.is_ready(CommitEvidence::X11 {
            commit_epoch: 7,
            content_size: Some((800, 600)),
        }));
        assert!(!fence.is_ready(CommitEvidence::X11 {
            commit_epoch: 8,
            content_size: Some((600, 600)),
        }));
        assert!(fence.is_ready(CommitEvidence::X11 {
            commit_epoch: 8,
            content_size: Some((800, 600)),
        }));
    }

    #[test]
    fn evidence_from_another_protocol_cannot_satisfy_a_fence() {
        let fence = ConfigureEmission::Xdg {
            serial: 7_u32.into(),
        }
        .fence((800, 600));

        assert!(!fence.is_ready(CommitEvidence::X11 {
            commit_epoch: u64::MAX,
            content_size: Some((800, 600)),
        }));
    }

    #[test]
    fn x11_can_crop_a_covering_buffer_but_xdg_keeps_serial_resize_semantics() {
        let xdg = ConfigureEmission::Xdg {
            serial: 7_u32.into(),
        };
        let x11 = ConfigureEmission::X11 {
            configure_generation: 12,
            required_commit_epoch: 8,
        };

        assert!(xdg.requires_fence(true, false, (800, 600), Some((1_000, 700))));
        assert!(!x11.requires_fence(true, false, (800, 600), Some((1_000, 700))));
        assert!(x11.requires_fence(true, false, (1_200, 800), Some((1_000, 700))));
        assert!(x11.requires_fence(false, true, (800, 600), Some((1_000, 700))));
    }
}
