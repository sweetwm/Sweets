use crate::desktop::ViewId;

use crate::shell::ShellState;

impl ShellState {
    pub(in crate::shell) fn visually_focused_view(&self) -> Option<ViewId> {
        resolved_visual_focus(
            self.desktop.focused(),
            self.presented_focus(),
            self.outgoing_of(crate::shell::OutgoingKind::is_closing)
                .map(|closing| (closing.view_id(), closing.holds_visual_focus())),
        )
    }

    pub(in crate::shell) fn border_color(
        &self,
        id: ViewId,
        visually_focused: Option<ViewId>,
    ) -> sweets_config::Rgba {
        resolved_border_color(
            self.border,
            visually_focused == Some(id),
            self.desktop.is_urgent(id),
        )
    }
}

fn resolved_visual_focus(
    current: Option<ViewId>,
    presented: Option<Option<ViewId>>,
    closing: impl Iterator<Item = (ViewId, bool)>,
) -> Option<ViewId> {
    closing
        .filter_map(|(view, held_focus)| held_focus.then_some(view))
        .next()
        .or_else(|| presented.unwrap_or(current))
}

pub(in crate::shell) fn resolved_border_color(
    config: sweets_config::BorderConfig,
    focused: bool,
    urgent: bool,
) -> sweets_config::Rgba {
    if focused {
        config.focused()
    } else if urgent {
        config.urgent()
    } else {
        config.unfocused()
    }
}

#[cfg(test)]
mod tests {
    use crate::desktop::DesktopState;

    #[test]
    fn close_snapshot_holds_visual_focus_until_presentation_settles() {
        let mut desktop = DesktopState::default();
        let closing = desktop
            .create_view(false)
            .expect("test view identifier must fit");
        let survivor = desktop
            .create_view(false)
            .expect("test view identifier must fit");

        assert_eq!(
            super::resolved_visual_focus(Some(survivor), None, [(closing, true)].into_iter()),
            Some(closing)
        );
        assert_eq!(
            super::resolved_visual_focus(Some(survivor), Some(Some(closing)), std::iter::empty()),
            Some(closing)
        );
        assert_eq!(
            super::resolved_visual_focus(Some(survivor), None, [(closing, false)].into_iter()),
            Some(survivor)
        );
    }

    #[test]
    fn focused_color_takes_precedence_over_urgent() {
        let config = sweets_config::BorderConfig::default();
        assert_eq!(
            super::resolved_border_color(config, true, true),
            config.focused()
        );
        assert_eq!(
            super::resolved_border_color(config, false, true),
            config.urgent()
        );
        assert_eq!(
            super::resolved_border_color(config, false, false),
            config.unfocused()
        );
    }
}
