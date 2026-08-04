use crate::{
    desktop::ResizeEdge,
    layout::{LayoutRect, MasterPosition},
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    pub(super) fn split(master_position: MasterPosition) -> Self {
        if master_position.horizontal_split() {
            Self::Horizontal
        } else {
            Self::Vertical
        }
    }

    pub(super) fn cross(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }

    pub(super) fn requested(self, edges: ResizeEdge) -> bool {
        match self {
            Self::Horizontal => edges.left || edges.right,
            Self::Vertical => edges.top || edges.bottom,
        }
    }

    pub(super) fn low_requested(self, edges: ResizeEdge) -> bool {
        match self {
            Self::Horizontal => edges.left,
            Self::Vertical => edges.top,
        }
    }

    pub(super) fn high_requested(self, edges: ResizeEdge) -> bool {
        match self {
            Self::Horizontal => edges.right,
            Self::Vertical => edges.bottom,
        }
    }

    pub(super) fn edge(self, low: bool) -> ResizeEdge {
        match (self, low) {
            (Self::Horizontal, true) => ResizeEdge::new(true, false, false, false),
            (Self::Horizontal, false) => ResizeEdge::new(false, true, false, false),
            (Self::Vertical, true) => ResizeEdge::new(false, false, true, false),
            (Self::Vertical, false) => ResizeEdge::new(false, false, false, true),
        }
    }

    pub(super) fn delta(self, delta: (i32, i32)) -> i32 {
        match self {
            Self::Horizontal => delta.0,
            Self::Vertical => delta.1,
        }
    }

    pub(super) fn extent(self, target: LayoutRect) -> i32 {
        match self {
            Self::Horizontal => target.size.0,
            Self::Vertical => target.size.1,
        }
    }
}
