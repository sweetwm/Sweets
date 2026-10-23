use smithay::wayland::{compositor::with_states, shell::xdg::XdgToplevelSurfaceData};
use sweets_config::{RuleMatcher, SandboxIdentity, ViewBackend};

use crate::desktop::ViewId;

use super::ShellState;

pub(crate) struct WindowMatch {
    pub(crate) id: ViewId,
    pub(crate) order: usize,
}

impl ShellState {
    pub(crate) fn matching_windows(&self, matcher: &RuleMatcher) -> Vec<WindowMatch> {
        let mut matches = self
            .views
            .iter()
            .filter_map(|view| {
                if !self.desktop.is_mapped(view.id()) || self.desktop.is_closing(view.id()) {
                    return None;
                }
                let sandbox = view
                    .opening_decision()
                    .map(|opening| opening.identity().sandbox());
                let absent = SandboxIdentity::default();
                let sandbox = sandbox.unwrap_or(&absent);
                let matched = if let Some(toplevel) = view.xdg_toplevel() {
                    with_states(toplevel.wl_surface(), |states| {
                        let attributes = states
                            .data_map
                            .get::<XdgToplevelSurfaceData>()?
                            .lock()
                            .ok()?;
                        Some(matcher.matches_metadata(
                            ViewBackend::Xdg,
                            attributes.app_id.as_deref(),
                            None,
                            attributes.title.as_deref(),
                            sandbox,
                        ))
                    })
                    .unwrap_or(false)
                } else if let Some(surface) = view.x11_surface() {
                    // Smithay exposes X11 properties as owned strings
                    let class = surface.class();
                    let instance = surface.instance();
                    let title = surface.title();
                    matcher.matches_metadata(
                        ViewBackend::XWayland,
                        (!class.is_empty()).then_some(class.as_str()),
                        (!instance.is_empty()).then_some(instance.as_str()),
                        (!title.is_empty()).then_some(title.as_str()),
                        sandbox,
                    )
                } else {
                    false
                };
                matched.then_some(WindowMatch {
                    id: view.id(),
                    order: 0,
                })
            })
            .collect::<Vec<_>>();
        matches
            .sort_unstable_by(|left, right| self.desktop.compare_focus_recency(left.id, right.id));
        for (order, candidate) in matches.iter_mut().enumerate() {
            candidate.order = order;
        }
        matches
    }
}
