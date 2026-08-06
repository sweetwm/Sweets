use crate::{
    desktop::{DesktopState, Direction, OutputDescriptor, TiledMoveAnchor, ViewId},
    layout::LayoutRect,
};

#[test]
fn tiled_drag_reflows_vacated_slot_and_places_without_floating() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let right = desktop.create_view(false).unwrap_or(ViewId(0));
    let left = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(right));
    assert!(desktop.map_view(left));

    let grab = desktop.begin_tiled_move(left, TiledMoveAnchor::CenterAt((100.0, 100.0)));
    assert!(grab.is_some());
    let Some(grab) = grab else {
        return;
    };
    assert_eq!(
        desktop.target(right),
        Some(LayoutRect::new((0, 0), (1000, 600)))
    );
    assert_eq!(
        desktop.target(left),
        Some(LayoutRect::new((-150, -200), (500, 600)))
    );
    assert!(desktop.update_tiled_move(&grab, (650, 200)));
    assert!(!desktop.is_floating(left));
    assert_eq!(
        desktop.target(left),
        Some(LayoutRect::new((500, 0), (500, 600)))
    );

    let finish = desktop.finish_tiled_move(&grab, (750.0, 300.0));
    assert!(finish.is_some());
    assert!(!finish.is_some_and(|finish| finish.workspace_changed));
    assert!(!desktop.is_floating(left));
    assert_eq!(
        desktop.target(right),
        Some(LayoutRect::new((0, 0), (500, 600)))
    );
    assert_eq!(
        desktop.target(left),
        Some(LayoutRect::new((500, 0), (500, 600)))
    );
    assert_eq!(desktop.focused(), Some(left));
}

#[test]
fn deck_drag_repopulates_both_tiled_slots() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let oldest = desktop.create_view(false).unwrap_or(ViewId(0));
    let stack = desktop.create_view(false).unwrap_or(ViewId(0));
    let master = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(oldest));
    assert!(desktop.map_view(stack));
    assert!(desktop.map_view(master));
    assert!(desktop.set_layout(crate::layout::LayoutKind::Deck));
    let origin = desktop.target(master);

    let Some(grab) = desktop.begin_tiled_move(master, TiledMoveAnchor::Preserve) else {
        panic!("deck master should start a tiled move");
    };
    assert_eq!(desktop.target(master), origin);
    assert_eq!(desktop.move_overlay(), Some(master));
    assert!(desktop.is_visible(stack));
    assert!(desktop.is_visible(oldest));
    assert_ne!(desktop.target(stack), desktop.target(oldest));

    desktop.cancel_tiled_move(&grab);
    assert!(desktop.is_visible(master));
    assert!(desktop.is_visible(stack));
    assert!(!desktop.is_visible(oldest));
}

#[test]
fn tiled_drag_rehomes_into_the_workspace_under_the_drop() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
        OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
    ]);
    let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
    let dragged = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(survivor));
    assert!(desktop.map_view(dragged));

    assert!(desktop.focus_output(Direction::Right));
    let destination = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(destination));
    assert!(desktop.focus_output(Direction::Left));
    desktop.focus(dragged);

    let grab = desktop.begin_tiled_move(dragged, TiledMoveAnchor::Preserve);
    assert!(grab.is_some());
    let Some(grab) = grab else {
        return;
    };
    assert!(desktop.update_tiled_move(&grab, (900, 0)));
    let finish = desktop.finish_tiled_move(&grab, (1_000.0, 300.0));

    assert!(finish.is_some_and(|finish| finish.workspace_changed));
    assert_eq!(desktop.output_name_for_view(dragged), Some("right"));
    assert_eq!(desktop.selected_output_name(), Some("right"));
    assert!(!desktop.is_floating(dragged));
    assert_eq!(
        desktop.target(survivor),
        Some(LayoutRect::new((0, 0), (800, 600)))
    );
    assert_eq!(
        desktop.target(dragged),
        Some(LayoutRect::new((800, 0), (500, 700)))
    );
    assert_eq!(
        desktop.target(destination),
        Some(LayoutRect::new((1_300, 0), (500, 700)))
    );
    assert_eq!(desktop.focused(), Some(dragged));
}
