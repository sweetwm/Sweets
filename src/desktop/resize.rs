use super::{
    DesktopState, ResizeEdge, ViewId, ViewLifecycle, ViewMode, ViewPresentation, WorkspaceId,
};
use crate::layout::MasterRatio;

pub(super) const DEFAULT_STACK_WEIGHT: u32 = 1_000;
const MINIMUM_STACK_WEIGHT: u32 = 100;

pub(crate) struct TiledResize {
    view_id: ViewId,
    workspace: WorkspaceId,
    edges: ResizeEdge,
    start_ratio: MasterRatio,
    split_span: i32,
    stack: Option<StackResize>,
}

struct StackResize {
    neighbor: ViewId,
    start_self: u32,
    start_neighbor: u32,
    total_weight: u32,
    span: i32,
    invert_delta: bool,
}

impl TiledResize {
    pub(crate) fn view_id(&self) -> ViewId {
        self.view_id
    }

    pub(crate) fn edges(&self) -> ResizeEdge {
        self.edges
    }
}

impl DesktopState {
    pub(crate) fn begin_tiled_resize(
        &mut self,
        id: ViewId,
        requested: ResizeEdge,
    ) -> Option<TiledResize> {
        let view = self.view(id)?;
        if view.lifecycle != ViewLifecycle::Mapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.minimized
        {
            return None;
        }

        let workspace_id = view.workspace;
        let workspace = self.workspace(workspace_id)?;
        let start_ratio = workspace.master_ratio;
        let tiled = workspace
            .tiled_order
            .iter()
            .copied()
            .filter(|candidate| self.participates_in_layout(*candidate))
            .collect::<Vec<_>>();
        let position = tiled.iter().position(|candidate| *candidate == id)?;
        if tiled.len() < 2 {
            return None;
        }

        let horizontal = requested.left || requested.right;
        let mut edges = ResizeEdge::new(
            horizontal && position > 0,
            horizontal && position == 0,
            false,
            false,
        );
        let stack = self.stack_resize(&tiled, position, requested);
        if let Some(stack) = &stack {
            edges.top = requested.top && stack.invert_delta;
            edges.bottom = requested.bottom && !stack.invert_delta;
        }
        if !edges.is_valid() && stack.is_none() {
            return None;
        }

        let split_span = self
            .target(tiled[0])
            .zip(self.target(tiled[1]))
            .map(|(master, stack)| master.size.0.saturating_add(stack.size.0))
            .unwrap_or(1)
            .max(1);
        self.focus(id);
        Some(TiledResize {
            view_id: id,
            workspace: workspace_id,
            edges,
            start_ratio,
            split_span,
            stack,
        })
    }

    pub(crate) fn update_tiled_resize(&mut self, grab: &TiledResize, delta: (i32, i32)) -> bool {
        let Some(view) = self.view(grab.view_id) else {
            return false;
        };
        if view.workspace != grab.workspace
            || view.lifecycle != ViewLifecycle::Mapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.minimized
        {
            return false;
        }

        let next_ratio = (grab.edges.left || grab.edges.right)
            .then(|| grab.start_ratio.resized_by(delta.0, grab.split_span));
        let next_stack = grab
            .stack
            .as_ref()
            .map(|stack| resized_stack_pair(stack, delta.1));
        let Some(current_ratio) = self
            .workspace(grab.workspace)
            .map(|workspace| workspace.master_ratio)
        else {
            return false;
        };
        let ratio_changed = next_ratio.is_some_and(|ratio| ratio != current_ratio);
        let stack_changed = next_stack.is_some_and(|weights| {
            self.view(grab.view_id)
                .zip(
                    grab.stack
                        .as_ref()
                        .and_then(|stack| self.view(stack.neighbor)),
                )
                .is_some_and(|(view, neighbor)| {
                    (view.stack_weight, neighbor.stack_weight) != weights
                })
        });
        if !ratio_changed && !stack_changed {
            return false;
        }

        if let Some(ratio) = next_ratio
            && let Some(workspace) = self.workspace_mut(grab.workspace)
        {
            workspace.master_ratio = ratio;
            workspace.master_ratio_overridden = true;
        }
        if let Some((self_weight, neighbor_weight)) = next_stack
            && let Some(stack) = &grab.stack
        {
            for view in &mut self.views {
                if view.id == grab.view_id {
                    view.stack_weight = self_weight;
                } else if view.id == stack.neighbor {
                    view.stack_weight = neighbor_weight;
                }
            }
        }
        self.retile_workspace(grab.workspace);
        true
    }

    fn stack_resize(
        &self,
        tiled: &[ViewId],
        position: usize,
        edges: ResizeEdge,
    ) -> Option<StackResize> {
        if position == 0 {
            return None;
        }
        let (neighbor_position, invert_delta) = if edges.top && position >= 2 {
            (position - 1, true)
        } else if edges.bottom && position + 1 < tiled.len() {
            (position + 1, false)
        } else {
            return None;
        };
        let view = self.view(tiled[position])?;
        let neighbor = self.view(tiled[neighbor_position])?;
        let total_weight = tiled
            .iter()
            .skip(1)
            .filter_map(|id| self.view(*id))
            .fold(0_u32, |total, view| total.saturating_add(view.stack_weight))
            .max(1);
        let span = tiled
            .iter()
            .skip(1)
            .filter_map(|id| self.target(*id))
            .fold(0_i32, |total, target| total.saturating_add(target.size.1))
            .max(1);
        Some(StackResize {
            neighbor: neighbor.id,
            start_self: view.stack_weight,
            start_neighbor: neighbor.stack_weight,
            total_weight,
            span,
            invert_delta,
        })
    }
}

fn resized_stack_pair(stack: &StackResize, delta: i32) -> (u32, u32) {
    let delta = if stack.invert_delta {
        delta.saturating_neg()
    } else {
        delta
    };
    let weight_delta = rounded_div(
        i64::from(delta).saturating_mul(i64::from(stack.total_weight)),
        i64::from(stack.span),
    );
    let pair = stack.start_self.saturating_add(stack.start_neighbor);
    let minimum = MINIMUM_STACK_WEIGHT.min(pair / 2);
    let maximum = pair.saturating_sub(minimum);
    let self_weight = i64::from(stack.start_self)
        .saturating_add(weight_delta)
        .clamp(i64::from(minimum), i64::from(maximum));
    let self_weight = u32::try_from(self_weight).unwrap_or(maximum);
    (self_weight, pair.saturating_sub(self_weight))
}

fn rounded_div(numerator: i64, denominator: i64) -> i64 {
    let denominator = denominator.max(1);
    if numerator.is_negative() {
        -((-numerator + denominator / 2) / denominator)
    } else {
        (numerator + denominator / 2) / denominator
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        desktop::{DesktopState, OutputDescriptor, ResizeEdge, ViewId},
        layout::LayoutRect,
    };

    #[test]
    fn tiled_pointer_resize_moves_shared_boundaries_without_floating() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let bottom = desktop.create_view(false).unwrap_or(ViewId(0));
        let top = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(bottom));
        assert!(desktop.map_view(top));
        assert!(desktop.map_view(master));

        let grab = desktop.begin_tiled_resize(top, ResizeEdge::new(true, false, false, true));
        assert!(grab.is_some());
        let Some(grab) = grab else {
            return;
        };
        assert_eq!(grab.edges(), ResizeEdge::new(true, false, false, true));
        assert!(desktop.update_tiled_resize(&grab, (100, 100)));

        assert!(!desktop.is_floating(master));
        assert!(!desktop.is_floating(top));
        assert!(!desktop.is_floating(bottom));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (600, 600)))
        );
        assert_eq!(
            desktop.target(top),
            Some(LayoutRect::new((600, 0), (400, 400)))
        );
        assert_eq!(
            desktop.target(bottom),
            Some(LayoutRect::new((600, 400), (400, 200)))
        );
        assert_eq!(desktop.focused(), Some(top));
    }
}
