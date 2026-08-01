use crate::shell::ShellState;

impl ShellState {
    pub(super) fn x11_window_output_name(&self, window: u32) -> Option<String> {
        if let Some(view) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
        {
            return self
                .desktop
                .output_name_for_view(view.id())
                .map(str::to_owned);
        }
        if let Some(pending) = self
            .pending_x11
            .iter()
            .find(|pending| pending.surface.window_id() == window)
        {
            return self
                .desktop
                .output_name_for_view(pending.id)
                .map(str::to_owned);
        }
        self.unmanaged_x11
            .iter()
            .find(|candidate| candidate.id.raw() == window)
            .and_then(|candidate| {
                self.desktop
                    .preferred_output_intersecting(super::scene::layout_rect(candidate.geometry))
            })
    }
}

pub(super) fn hold_reused_transient_until_repositioned(
    mapped_once: bool,
    parent_output: Option<&str>,
    geometry_output: Option<&str>,
) -> bool {
    mapped_once
        && parent_output
            .zip(geometry_output)
            .is_some_and(|(parent, geometry)| parent != geometry)
}

#[cfg(test)]
mod tests {
    use super::hold_reused_transient_until_repositioned;

    #[test]
    fn reused_transient_is_held_only_when_its_geometry_is_on_the_old_output() {
        assert!(!hold_reused_transient_until_repositioned(
            false,
            Some("DP-2"),
            Some("DP-1")
        ));
        assert!(!hold_reused_transient_until_repositioned(
            true,
            Some("DP-2"),
            Some("DP-2")
        ));
        assert!(hold_reused_transient_until_repositioned(
            true,
            Some("DP-2"),
            Some("DP-1")
        ));
    }
}
