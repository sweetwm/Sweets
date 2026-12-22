use std::collections::{BTreeMap, HashMap};

use super::super::{DesktopState, ViewId, ViewLifecycle, WorkspaceRef};

pub(super) struct SpecialFamily {
    pub(super) root: ViewId,
    pub(super) members: Vec<ViewId>,
    pub(super) eligible: bool,
}

fn representative(parents: &BTreeMap<ViewId, ViewId>, mut id: ViewId) -> ViewId {
    while let Some(parent) = parents.get(&id).filter(|parent| **parent != id) {
        id = *parent;
    }
    id
}

fn join(parents: &mut BTreeMap<ViewId, ViewId>, left: ViewId, right: ViewId) {
    let left = representative(parents, left);
    let right = representative(parents, right);
    if left != right {
        // representatives only point to smaller IDs, so this forest cannot cycle
        parents.insert(left.max(right), left.min(right));
    }
}

impl DesktopState {
    pub(super) fn special_families(&self, workspace: WorkspaceRef) -> Vec<SpecialFamily> {
        let views = self
            .views
            .iter()
            .filter(|view| view.workspace == workspace && view.lifecycle == ViewLifecycle::Mapped)
            .collect::<Vec<_>>();
        let mut parents = views
            .iter()
            .map(|view| (view.id, view.id))
            .collect::<BTreeMap<_, _>>();
        let mut groups = HashMap::new();
        for view in &views {
            if let Some(parent) = view.parent.filter(|parent| parents.contains_key(parent)) {
                join(&mut parents, view.id, parent);
            }
            if let Some(group) = view.group {
                if let Some(peer) = groups.get(&group) {
                    join(&mut parents, view.id, *peer);
                } else {
                    groups.insert(group, view.id);
                }
            }
        }
        let mut families: BTreeMap<ViewId, Vec<ViewId>> = BTreeMap::new();
        for view in views {
            families
                .entry(representative(&parents, view.id))
                .or_default()
                .push(view.id);
        }
        let mut families = families
            .into_values()
            .filter_map(|members| {
                let roots = members
                    .iter()
                    .copied()
                    .filter(|id| {
                        self.view(*id).is_some_and(|view| {
                            view.parent.is_none_or(|parent| !members.contains(&parent))
                        })
                    })
                    .collect::<Vec<_>>();
                let root = roots.iter().copied().min()?;
                let eligible = roots
                    .into_iter()
                    .any(|id| self.special_ancestor_is_eligible(id));
                Some(SpecialFamily {
                    root,
                    members,
                    eligible,
                })
            })
            .collect::<Vec<_>>();
        families.sort_unstable_by_key(|family| family.root);
        families
    }

    fn special_ancestor_is_eligible(&self, id: ViewId) -> bool {
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        let mut current = Some(id);
        for _ in 0..=16 {
            let Some(view) = current.and_then(|id| self.view(id)) else {
                return true;
            };
            if view.workspace != workspace {
                return true;
            }
            if view.lifecycle != ViewLifecycle::Mapped || view.closing.is_some() || view.minimized {
                return false;
            }
            current = view.parent;
        }
        current.is_none()
    }

    pub(in crate::desktop) fn special_allows_view(&self, id: ViewId) -> bool {
        let Some(visible) = self
            .visible_special
            .filter(|visible| visible.selected_root.is_some())
        else {
            return true;
        };
        let Some(view) = self
            .view(id)
            .filter(|view| view.workspace == WorkspaceRef::Special(visible.id))
        else {
            return true;
        };
        let Some(special) = self
            .specials
            .iter()
            .find(|special| special.id == visible.id)
        else {
            return false;
        };
        if special.selected_members.contains(&id) {
            return self.special_ancestor_is_eligible(id);
        }
        if view.lifecycle == ViewLifecycle::Unmapped {
            let mut parent = view.parent;
            for _ in 0..16 {
                let Some(candidate) = parent.and_then(|id| self.view(id)) else {
                    break;
                };
                if candidate.workspace != view.workspace {
                    break;
                }
                if special.selected_members.contains(&candidate.id) {
                    return true;
                }
                parent = candidate.parent;
            }
            return view
                .opening_group
                .and_then(crate::desktop::OpeningGroup::anchor)
                .is_some_and(|anchor| special.selected_members.contains(&anchor));
        }
        false
    }

    pub(in crate::desktop) fn special_parent_is_shown(&self, id: ViewId) -> bool {
        let Some(visible) = self
            .visible_special
            .filter(|visible| visible.selected_root.is_some())
        else {
            return true;
        };
        let Some(view) = self
            .view(id)
            .filter(|view| view.workspace == WorkspaceRef::Special(visible.id))
        else {
            return true;
        };
        let mut parent = view.parent;
        for _ in 0..16 {
            let Some(candidate) = parent.and_then(|id| self.view(id)) else {
                return true;
            };
            if candidate.workspace != view.workspace {
                return true;
            }
            if candidate.group.is_some() && candidate.group != view.group {
                let shown =
                    self.shown_in(self.group_members(candidate.id).into_iter().filter(|id| {
                        self.view(*id).is_some_and(|member| {
                            member.lifecycle == ViewLifecycle::Mapped
                                && !member.minimized
                                && member.closing.is_none()
                        })
                    }));
                if shown.is_some_and(|shown| shown != candidate.id) {
                    return false;
                }
            }
            parent = candidate.parent;
        }
        parent.is_none()
    }
}
