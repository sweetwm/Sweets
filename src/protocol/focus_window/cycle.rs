use std::sync::Arc;

use sweets_config::RuleMatcher;

use crate::{desktop::ViewId, shell::WindowMatch};

#[derive(Default)]
pub(in crate::protocol) struct WindowCycle {
    matcher: Option<Arc<RuleMatcher>>,
    matches: Vec<WindowMatch>,
    selected: usize,
    pub(super) focused: Option<ViewId>,
}

impl WindowCycle {
    pub(super) fn select(
        &mut self,
        matcher: Arc<RuleMatcher>,
        mut matches: Vec<WindowMatch>,
        focused: Option<ViewId>,
    ) -> Option<ViewId> {
        if matches.is_empty() {
            return None;
        }
        matches.sort_unstable_by_key(|candidate| candidate.id.number());
        let continuing = self.matcher.as_ref() == Some(&matcher)
            && self.focused == focused
            && self.matches.len() == matches.len()
            && self
                .matches
                .iter()
                .zip(&matches)
                .all(|(old, new)| old.id == new.id);
        if continuing {
            self.selected = (self.selected + 1) % matches.len();
        } else {
            self.selected = matches
                .iter()
                .find(|candidate| Some(candidate.id) == focused)
                .map_or(0, |candidate| (candidate.order + 1) % matches.len());
            self.matches = matches;
            self.matcher = Some(matcher);
        }
        self.matches
            .iter()
            .find(|candidate| candidate.order == self.selected)
            .map(|candidate| candidate.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher() -> Arc<RuleMatcher> {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/cycle.lua"),
            b"sweets.bind('F9', 'focus_window', {app_id='foot'})",
        )
        .expect("config");
        config
            .bindings()
            .iter()
            .find_map(|binding| match binding.action() {
                sweets_config::BindingAction::FocusWindow { matcher, .. } => {
                    Some(Arc::clone(matcher))
                }
                _ => None,
            })
            .expect("matcher")
    }

    fn candidates(ids: &[u64]) -> Vec<WindowMatch> {
        ids.iter()
            .enumerate()
            .map(|(order, id)| WindowMatch {
                id: ViewId::for_test(*id),
                order,
            })
            .collect()
    }

    #[test]
    fn a_cycle_reaches_every_match_despite_recency_changes_and_wraps() {
        let matcher = matcher();
        let mut cycle = WindowCycle::default();
        let mut focused = Some(ViewId::for_test(99));
        for (order, expected) in [
            ([4, 3, 2, 1], 4),
            ([4, 3, 2, 1], 3),
            ([3, 4, 2, 1], 2),
            ([2, 3, 4, 1], 1),
            ([1, 2, 3, 4], 4),
        ] {
            let selected = cycle.select(Arc::clone(&matcher), candidates(&order), focused);
            assert_eq!(selected, Some(ViewId::for_test(expected)));
            focused = selected;
            cycle.focused = focused;
        }
        // A live title change or a newly mapped window starts from current recency.
        assert_eq!(
            cycle.select(matcher, candidates(&[4, 3, 5]), focused),
            Some(ViewId::for_test(3))
        );
    }
}
