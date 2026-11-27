//! the slot a dragged tiled window would land in if let go now

use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::Rectangle,
};
use tracing::debug;

use super::{BorderFill, SceneBorder, SceneFillKind, ShellState};
use crate::{
    desktop::{TiledMove, ViewId},
    layout::LayoutRect,
};

/// where one grab's drop resolves to
#[derive(Clone, Debug, PartialEq)]
struct ShownHint {
    view_id: ViewId,
    output_name: String,
    rect: LayoutRect,
    placement: HintPlacement,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum HintPlacement {
    BelowWindow(ViewId),
    AboveBar(ViewId),
}

pub(super) struct InsertHint {
    paint: Option<sweets_config::BorderPaint>,
    shown: Option<ShownHint>,
    id: Id,
    commit: CommitCounter,
}

impl InsertHint {
    pub(super) fn new(paint: Option<sweets_config::BorderPaint>) -> Self {
        Self {
            paint,
            shown: None,
            id: Id::new(),
            commit: CommitCounter::default(),
        }
    }

    fn show(&mut self, next: Option<ShownHint>) -> bool {
        if self.shown == next {
            return false;
        }
        self.shown = next;
        self.commit.increment();
        true
    }

    fn element(&self, dragged: Option<ViewId>) -> Option<SceneBorder> {
        let paint = self.paint?;
        let shown = self.shown.as_ref().filter(|shown| {
            matches!(shown.placement, HintPlacement::AboveBar(_)) || Some(shown.view_id) == dragged
        })?;
        let rect = Rectangle::new(shown.rect.location.into(), shown.rect.size.into());
        Some(SceneBorder {
            clip: None,
            id: self.id.clone(),
            commit: self.commit,
            kind: SceneFillKind::Whole,
            fill: BorderFill::from_config(paint),
            geometry: rect,
            shape: rect,
            content: rect,
            content_radius: sweets_config::CornerRadius::default(),
            outer_radius: None,
            width: 0,
            primary: true,
            output_name: shown.output_name.clone(),
            exclusive_output: true,
            snapshot_owner: None,
            special: false,
        })
    }
}

impl ShellState {
    pub(crate) fn replace_insert_hint(&mut self, paint: Option<sweets_config::BorderPaint>) {
        if self.insert_hint.paint == paint {
            return;
        }
        self.insert_hint.paint = paint;
        self.insert_hint.commit.increment();
        if paint.is_none() {
            self.insert_hint.shown = None;
        }
    }

    /// resolves the hint through the same policy as the final drop
    pub(super) fn refresh_insert_hint(
        &mut self,
        grab: &TiledMove,
        point: crate::desktop::MovePoint,
    ) -> bool {
        if self.insert_hint.paint.is_none() || self.drag_strip_holds_hint() {
            return false;
        }
        let tab = self.drop_tab_under(point, Some(grab.view_id()));
        if point.projected_workspace().is_none()
            && let Some(hit) =
                tab.filter(|hit| self.desktop.accepts_tab_drop(grab.view_id(), hit.target))
        {
            return self.refresh_tab_insert_hint(grab.view_id(), Some(hit));
        }
        let next = (self.desktop.dragged_view() == Some(grab.view_id()))
            .then(|| {
                self.desktop
                    .tiled_drop_hint(grab, point, tab.map(|hit| hit.target))
            })
            .flatten()
            .map(|(output_name, rect)| ShownHint {
                view_id: grab.view_id(),
                output_name,
                rect,
                placement: HintPlacement::BelowWindow(grab.view_id()),
            });
        let resolved = next.is_some();
        let changed = self.insert_hint.show(next);
        if changed {
            debug!(
                view = ?grab.view_id(),
                resolved,
                output = self
                    .insert_hint
                    .shown
                    .as_ref()
                    .map(|shown| shown.output_name.as_str()),
                rect = ?self.insert_hint.shown.as_ref().map(|shown| shown.rect),
                "insert hint moved"
            );
        }
        changed
    }

    pub(super) fn refresh_tab_insert_hint(
        &mut self,
        view_id: ViewId,
        hit: Option<super::tabs::TabInsertion>,
    ) -> bool {
        if self.insert_hint.paint.is_none() {
            return self.insert_hint.show(None);
        }
        let next = hit.and_then(|hit| {
            let output_name = self
                .desktop
                .output_name_for_view(hit.target.member)?
                .to_owned();
            Some(ShownHint {
                view_id,
                output_name,
                rect: hit.marker,
                placement: HintPlacement::AboveBar(hit.owner),
            })
        });
        self.insert_hint.show(next)
    }

    pub(super) fn clear_insert_hint(&mut self) -> bool {
        self.insert_hint.show(None)
    }

    pub(super) fn insert_hint_element(&self) -> Option<(SceneBorder, HintPlacement)> {
        self.insert_hint
            .element(self.desktop.dragged_view())
            .map(|mut element| {
                element.fill = element
                    .fill
                    .on_monitor(|| self.desktop.output_bounds(&element.output_name));
                element
            })
            .zip(self.insert_hint.shown.as_ref().map(|shown| shown.placement))
    }
}
