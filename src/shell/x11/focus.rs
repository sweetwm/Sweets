use smithay::xwayland::xwm::{WmInputModel, WmWindowType};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum X11FocusIntent {
    Never,
    Unlikely,
    Likely,
    Always,
}

impl X11FocusIntent {
    pub(crate) fn from_icccm(input: WmInputModel, window_type: Option<WmWindowType>) -> Self {
        match input {
            WmInputModel::None => Self::Never,
            WmInputModel::Passive | WmInputModel::LocallyActive => Self::Always,
            WmInputModel::GloballyActive => {
                if window_type
                    .is_none_or(|kind| matches!(kind, WmWindowType::Normal | WmWindowType::Dialog))
                {
                    Self::Likely
                } else {
                    Self::Unlikely
                }
            }
        }
    }

    pub(crate) fn accepts_explicit_focus(self) -> bool {
        self != Self::Never
    }

    pub(crate) fn accepts_automatic_focus(self) -> bool {
        matches!(self, Self::Likely | Self::Always)
    }
}

#[cfg(test)]
mod tests {
    use smithay::xwayland::xwm::{WmInputModel, WmWindowType};

    use super::X11FocusIntent;

    #[test]
    fn icccm_focus_matrix_separates_direct_take_focus_and_no_input_clients() {
        assert_eq!(
            X11FocusIntent::from_icccm(WmInputModel::Passive, Some(WmWindowType::Utility)),
            X11FocusIntent::Always
        );
        assert_eq!(
            X11FocusIntent::from_icccm(WmInputModel::LocallyActive, None),
            X11FocusIntent::Always
        );
        assert_eq!(
            X11FocusIntent::from_icccm(WmInputModel::GloballyActive, Some(WmWindowType::Dialog)),
            X11FocusIntent::Likely
        );
        assert_eq!(
            X11FocusIntent::from_icccm(WmInputModel::GloballyActive, Some(WmWindowType::Utility)),
            X11FocusIntent::Unlikely
        );
        assert_eq!(
            X11FocusIntent::from_icccm(WmInputModel::None, Some(WmWindowType::Normal)),
            X11FocusIntent::Never
        );
    }
}
