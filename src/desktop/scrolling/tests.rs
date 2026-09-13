use sweets_config::{ColumnWidth, LayoutKind, NarrowStrip, ScrollingConfig, SingleColumn};

use crate::desktop::{DesktopState, OutputDescriptor, ViewId};
use crate::layout::{LayoutGaps, LayoutRect};

const OUTPUT: LayoutRect = LayoutRect {
    location: (0, 0),
    size: (1000, 600),
};

fn strip_desktop() -> DesktopState {
    let mut desktop = DesktopState::default();
    desktop.update_layout_config(None, None, None, Some(LayoutGaps::default()), None, None);
    desktop.sync_outputs(vec![OutputDescriptor::test("test", OUTPUT)]);
    desktop.replace_scrolling(ScrollingConfig::new(
        ColumnWidth::Proportion(5_000),
        SingleColumn::Fill,
        NarrowStrip::Center,
    ));
    assert!(desktop.set_layout(LayoutKind::Scrolling));
    desktop
}

fn open(desktop: &mut DesktopState) -> ViewId {
    let id = desktop
        .create_view(false)
        .unwrap_or_else(|| panic!("a view id is available"));
    assert!(desktop.map_view(id));
    id
}

fn left_edge(desktop: &DesktopState, id: ViewId) -> i32 {
    desktop
        .target(id)
        .unwrap_or_else(|| panic!("a mapped view has a target"))
        .location
        .0
}

#[test]
fn a_new_window_opens_after_the_focused_column_and_is_shown() {
    let mut desktop = strip_desktop();
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    // view follows each focused map to the strips end
    assert_eq!(left_edge(&desktop, third), 500);
    assert!(!desktop.is_visible(first));
    assert!(desktop.is_occluded_by_layout(first));

    assert!(desktop.focus_and_reveal(first));
    assert_eq!(left_edge(&desktop, first), 0);
    let inserted = open(&mut desktop);
    // between the first and second column, shown without scrolling
    assert_eq!(left_edge(&desktop, first), 0);
    assert_eq!(left_edge(&desktop, inserted), 500);
    assert_eq!(left_edge(&desktop, second), 1000);
    assert!(desktop.is_visible(inserted) && !desktop.is_visible(second));
}

#[test]
fn removing_a_column_before_the_anchor_leaves_the_shown_columns_in_place() {
    let mut desktop = strip_desktop();
    let views = (0..6).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    assert!(desktop.focus_and_reveal(views[2]));
    assert_eq!(left_edge(&desktop, views[2]), 0);

    assert!(desktop.unmap_view(views[0]));
    assert_eq!(left_edge(&desktop, views[2]), 0, "the anchor column moved");
    assert_eq!(left_edge(&desktop, views[3]), 500);

    // removing anchor itself keeps the viewport where it was
    assert!(desktop.unmap_view(views[2]));
    let focused = desktop
        .focused()
        .unwrap_or_else(|| panic!("focus is repaired"));
    assert!(desktop.is_visible(focused));
}

#[test]
fn only_a_settled_strip_view_is_confined_to_its_output() {
    let mut desktop = strip_desktop();
    let strip = open(&mut desktop);
    assert!(desktop.presentation_is_output_confined(strip));
    assert!(desktop.set_layout(LayoutKind::Tile));
    assert!(!desktop.presentation_is_output_confined(strip));
}

#[test]
fn reconciliation_is_idempotent() {
    let mut desktop = strip_desktop();
    let views = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    assert!(desktop.focus_and_reveal(views[1]));
    let before = views
        .iter()
        .map(|id| desktop.target(*id))
        .collect::<Vec<_>>();
    let workspace = desktop
        .workspace_for_view(views[0])
        .unwrap_or_else(|| panic!("mapped"));
    desktop.retile_workspace(workspace);
    desktop.retile_workspace(workspace);
    let after = views
        .iter()
        .map(|id| desktop.target(*id))
        .collect::<Vec<_>>();
    assert_eq!(before, after);
}
