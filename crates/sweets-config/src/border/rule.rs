use crate::{BorderPaint, BorderState};

/// what one rule's border says about the ring's width
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BorderWidthOverride {
    Inherit,
    Fixed(u16),
}

/// per-window border overlay contributed by one matching rule
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BorderOverride {
    pub(crate) width: Option<BorderWidthOverride>,
    pub(crate) focused: Option<BorderPaint>,
    pub(crate) unfocused: Option<BorderPaint>,
    pub(crate) urgent: Option<BorderPaint>,
    pub(crate) unresponsive: Option<BorderPaint>,
    pub(crate) pinned: Option<BorderPaint>,
    pub(crate) above: Option<BorderPaint>,
    pub(crate) captured: Option<BorderPaint>,
}

impl BorderOverride {
    pub fn width(self) -> Option<BorderWidthOverride> {
        self.width
    }

    /// the width this overlay pins the ring to, None inheriting it
    pub fn fixed_width(self) -> Option<u16> {
        match self.width? {
            BorderWidthOverride::Inherit => None,
            BorderWidthOverride::Fixed(width) => Some(width),
        }
    }

    /// paint for the focused view
    pub fn focused(self) -> Option<BorderPaint> {
        self.focused
    }

    /// paint for an ordinary unfocused view
    pub fn unfocused(self) -> Option<BorderPaint> {
        self.unfocused
    }

    /// paint for an unfocused attention-requesting view
    pub fn urgent(self) -> Option<BorderPaint> {
        self.urgent
    }

    /// paint for a view whose client stopped answering pings
    pub fn unresponsive(self) -> Option<BorderPaint> {
        self.unresponsive
    }

    pub fn pinned(self) -> Option<BorderPaint> {
        self.pinned
    }

    pub fn above(self) -> Option<BorderPaint> {
        self.above
    }

    pub fn captured(self) -> Option<BorderPaint> {
        self.captured
    }

    /// the paint for one state, None inheriting it
    pub fn paint_for(self, state: BorderState) -> Option<BorderPaint> {
        match state {
            BorderState::Unresponsive => self.unresponsive,
            BorderState::Captured => self.captured,
            BorderState::Focused => self.focused,
            BorderState::Urgent => self.urgent,
            BorderState::Pinned => self.pinned,
            BorderState::Above => self.above,
            BorderState::Unfocused => self.unfocused,
        }
    }

    /// applies a later rule's overlay over this one, field by field
    pub(crate) fn overlay(&mut self, other: Self) {
        if let Some(width) = other.width {
            self.width = Some(width);
        }
        if let Some(paint) = other.focused {
            self.focused = Some(paint);
        }
        if let Some(paint) = other.unfocused {
            self.unfocused = Some(paint);
        }
        if let Some(paint) = other.urgent {
            self.urgent = Some(paint);
        }
        if let Some(paint) = other.unresponsive {
            self.unresponsive = Some(paint);
        }
        if let Some(paint) = other.pinned {
            self.pinned = Some(paint);
        }
        if let Some(paint) = other.above {
            self.above = Some(paint);
        }
        if let Some(paint) = other.captured {
            self.captured = Some(paint);
        }
    }

    pub(crate) fn is_empty(self) -> bool {
        self.width.is_none()
            && self.focused.is_none()
            && self.unfocused.is_none()
            && self.urgent.is_none()
            && self.unresponsive.is_none()
            && self.pinned.is_none()
            && self.above.is_none()
            && self.captured.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::{BorderOverride, BorderWidthOverride};
    use crate::{BorderFacts, BorderPaint, BorderState, Rgba};

    const RED: Rgba = Rgba::new(0xff, 0, 0, 0xff);
    const BLUE: Rgba = Rgba::new(0, 0, 0xff, 0xff);

    #[test]
    fn a_later_rule_replaces_only_the_fields_it_names() {
        let mut resolved = BorderOverride {
            width: Some(BorderWidthOverride::Fixed(0)),
            focused: Some(BorderPaint::solid(RED)),
            ..Default::default()
        };
        resolved.overlay(BorderOverride {
            unfocused: Some(BorderPaint::solid(BLUE)),
            ..Default::default()
        });
        assert_eq!(resolved.fixed_width(), Some(0));
        assert_eq!(resolved.focused(), Some(BorderPaint::solid(RED)));
        assert_eq!(resolved.unfocused(), Some(BorderPaint::solid(BLUE)));
    }

    /// `border = true` is the only way a later rule can give a window back the
    /// width an earlier `border = false` took away
    #[test]
    fn inherit_clears_an_earlier_fixed_width() {
        let mut resolved = BorderOverride {
            width: Some(BorderWidthOverride::Fixed(0)),
            ..Default::default()
        };
        resolved.overlay(BorderOverride {
            width: Some(BorderWidthOverride::Inherit),
            ..Default::default()
        });
        assert_eq!(resolved.width(), Some(BorderWidthOverride::Inherit));
        assert_eq!(resolved.fixed_width(), None);
    }

    /// the marker is only useful on the window being closed, which is
    /// usually the focused one, so it wins over focus
    #[test]
    fn unresponsive_wins_over_focus_which_wins_over_urgency() {
        assert_eq!(
            BorderState::resolve(
                BorderFacts {
                    focused: true,
                    urgent: true,
                    unresponsive: true,
                    ..Default::default()
                },
                |_| true
            ),
            BorderState::Unresponsive
        );
        assert_eq!(
            BorderState::resolve(
                BorderFacts {
                    focused: true,
                    urgent: true,
                    ..Default::default()
                },
                |_| true
            ),
            BorderState::Focused
        );
        assert_eq!(
            BorderState::resolve(
                BorderFacts {
                    urgent: true,
                    ..Default::default()
                },
                |_| true
            ),
            BorderState::Urgent
        );
        let overlay = BorderOverride {
            focused: Some(BorderPaint::solid(RED)),
            urgent: Some(BorderPaint::solid(BLUE)),
            ..Default::default()
        };
        assert_eq!(
            overlay.paint_for(BorderState::Unresponsive),
            None,
            "a rule naming only focus leaves the unresponsive paint inherited"
        );
        assert_eq!(overlay.paint_for(BorderState::Unfocused), None);
    }
}
