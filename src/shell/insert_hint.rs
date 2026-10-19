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

    /// the fill below the dragged window, while dragged is the grab it
    /// was resolved for
    fn element(&self, dragged: Option<ViewId>) -> Option<SceneBorder> {
        let paint = self.paint?;
        let shown = self
            .shown
            .as_ref()
            .filter(|shown| Some(shown.view_id) == dragged)?;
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

    /// re-resolves where this grab would drop. Asks the same resolver the
    /// release does, so the hint cannot name a slot the drop would not take
    pub(super) fn refresh_insert_hint(
        &mut self,
        grab: &TiledMove,
        point: crate::desktop::MovePoint,
    ) {
        if self.insert_hint.paint.is_none() {
            return;
        }
        let tab = self.drop_tab_under(point, grab.view_id());
        let next = (self.desktop.dragged_view() == Some(grab.view_id()))
            .then(|| self.desktop.tiled_drop_hint(grab, point, tab))
            .flatten()
            .map(|(output_name, rect)| ShownHint {
                view_id: grab.view_id(),
                output_name,
                rect,
            });
        let resolved = next.is_some();
        if self.insert_hint.show(next) {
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
    }

    pub(super) fn clear_insert_hint(&mut self) {
        self.insert_hint.show(None);
    }

    pub(super) fn insert_hint_element(&self) -> Option<SceneBorder> {
        self.insert_hint.element(self.desktop.dragged_view())
    }
}
