mod column;
mod geometry;
mod hit;
pub(crate) use hit::TabHit;
pub(in crate::shell) use hit::TabInsertion;
mod placement;
mod policy;
pub(in crate::shell) use placement::TabMotionSource;
pub(crate) mod text;
mod visual;
use super::{KeyboardFocusChange, ShellState};
use crate::desktop::{CycleDirection, TabBar, ViewId};
pub(super) use visual::TabVisuals;

impl ShellState {
    pub(crate) fn close_tab_on_middle_click(&mut self, id: ViewId) {
        if !self.desktop.tab_middle_click_close() {
            tracing::debug!(?id, "tab middle-click closing is disabled");
            return;
        }
        self.close_toplevel_by_id(id);
    }

    pub(crate) fn replace_tabs_paints(
        &mut self,
        config: sweets_config::TabsConfig,
        icon_theme_changed: bool,
    ) -> bool {
        if !self.desktop.replace_tabs(config.clone()) && !icon_theme_changed {
            return false;
        }
        self.replace_presented_tab_paints(config);
        self.forget_tab_fades();
        true
    }

    pub(crate) fn focus_tab(&mut self, id: ViewId) -> Option<KeyboardFocusChange> {
        if self.desktop.is_covering(self.desktop.focused()?) {
            return None;
        }
        let root = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .root_surface()
            .clone();
        self.focus_toplevel(&root)
    }

    pub(crate) fn tab_scroll_to_switch(&self) -> bool {
        self.desktop.tab_scroll_to_switch()
    }

    pub(crate) fn wheel_tab(&self, member: ViewId, direction: CycleDirection) -> Option<ViewId> {
        self.desktop.tab_step(member, direction)
    }

    pub(super) fn capture_tab_elements(
        &mut self,
        view: ViewId,
        output: &str,
        opening: &super::transition::open::OpenCloseHandoff,
    ) -> Vec<super::SceneElement> {
        self.presented_tab_bar(view)
            .filter(|bar| bar.members.len() == 1)
            .map(|bar| {
                self.tab_elements(
                    &bar,
                    opening.outer,
                    output,
                    false,
                    self.presented_is_special(view),
                    None,
                    Some((opening.anchor, opening.scale, opening.offset, opening.alpha)),
                )
            })
            .unwrap_or_default()
    }

    pub(super) fn outgoing_tab_elements(
        &self,
        presentation: &super::OutgoingPresentation,
    ) -> Vec<super::SceneElement> {
        let sample = presentation.scene_sample();
        let commit = presentation.damage().map(|damage| damage.commit);
        presentation
            .tabs
            .iter()
            .cloned()
            .filter_map(|mut element| {
                match &mut element {
                    super::SceneElement::Border(tab) => {
                        tab.fill = tab.fill.scaled(sample.alpha);
                        super::hit_test::project_window_shadow(
                            tab,
                            sample.outer,
                            sample.scale,
                            sample.offset,
                        );
                        if let Some(commit) = commit {
                            tab.commit = commit;
                        }
                    }
                    super::SceneElement::Text(text) => {
                        text.project(sample.outer, sample.scale, sample.offset, sample.alpha)
                    }
                    _ => return None,
                }
                Some(element)
            })
            .collect()
    }
}

fn tab_state(bar: &TabBar, member: ViewId, focused: Option<ViewId>, urgent: bool) -> usize {
    if member == bar.shown && focused == Some(bar.shown) {
        0
    } else if urgent {
        3
    } else if member == bar.shown {
        1
    } else {
        2
    }
}
