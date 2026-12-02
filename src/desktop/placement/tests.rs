use crate::{
    desktop::{CycleDirection, DesktopState, Direction, OutputDescriptor, TiledMoveAnchor, ViewId},
    layout::LayoutRect,
};

#[test]
fn tiled_drag_covers_only_a_slot_that_other_tiles_will_reflow_into() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let first = desktop.create_view(false).expect("first view");
    assert!(desktop.map_view(first));
    assert!(!desktop.tiled_move_needs_vacated_cover(first));

    let second = desktop.create_view(false).expect("second view");
    assert!(desktop.map_view(second));
    assert!(desktop.tiled_move_needs_vacated_cover(first));
    assert!(desktop.tiled_move_needs_vacated_cover(second));

    assert!(desktop.set_view_floating(second, true, (500, 300)));
    assert!(!desktop.tiled_move_needs_vacated_cover(first));
    assert!(!desktop.tiled_move_needs_vacated_cover(second));
}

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
    assert!(desktop.update_tiled_move(&grab, (650, 120)));
    assert!(!desktop.is_floating(left));
    assert_eq!(
        desktop.target(left),
        Some(LayoutRect::new((500, -80), (500, 600)))
    );

    let finish = desktop.finish_tiled_move(&grab, (750.0, 300.0), None);
    let Some(finish) = finish else {
        panic!("same-workspace tiled move should finish");
    };
    assert!(!finish.workspace_changed);
    assert_eq!(
        finish.released_outer,
        LayoutRect::new((500, -80), (500, 600))
    );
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
fn tiled_drag_from_animated_presentation_moves_on_the_first_update() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let bottom_stack = desktop.create_view(false).unwrap_or(ViewId(0));
    let top_stack = desktop.create_view(false).unwrap_or(ViewId(0));
    let master = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(bottom_stack));
    assert!(desktop.map_view(top_stack));
    assert!(desktop.map_view(master));

    let logical = desktop
        .target(bottom_stack)
        .expect("stacked window must have a logical slot");
    let presented = LayoutRect::new(
        (
            logical.location.0.saturating_sub(120),
            logical.location.1.saturating_sub(35),
        ),
        logical.size,
    );
    let Some(grab) = desktop.begin_tiled_move_from_presentation(
        bottom_stack,
        TiledMoveAnchor::Preserve,
        presented,
    ) else {
        panic!("an animated stacked window must start a tiled move");
    };

    assert_eq!(grab.visual_origin, presented);
    assert_eq!(desktop.target(bottom_stack), Some(presented));
    assert!(desktop.update_tiled_move(&grab, (-8, 3)));
    assert_eq!(
        desktop.target(bottom_stack),
        Some(LayoutRect::new(
            (
                presented.location.0.saturating_sub(8),
                presented.location.1.saturating_add(3),
            ),
            presented.size,
        ))
    );
}

#[test]
fn reorder_ratio_measures_leading_edge_penetration() {
    for (ratio, penetration) in [(0.1, 50), (0.5, 250), (0.9, 450)] {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let right = desktop.create_view(false).unwrap_or(ViewId(0));
        let left = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(right));
        assert!(desktop.map_view(left));
        let Some(ratio) = sweets_config::ReorderRatio::new(ratio) else {
            panic!("test ratio must be valid");
        };
        let _changed = desktop.replace_reorder_ratio(ratio);

        let Some(grab) = desktop.begin_tiled_move(left, TiledMoveAnchor::Preserve) else {
            panic!("master should start a tiled move");
        };
        assert!(desktop.update_tiled_move(&grab, (penetration - 1, 0)));
        let center = 250_i32.saturating_add(penetration - 1);
        assert!(
            desktop
                .finish_tiled_move(&grab, (f64::from(center), 300.0), None)
                .is_some()
        );
        assert_eq!(
            desktop.target(left),
            Some(LayoutRect::new((0, 0), (500, 600))),
            "ratio {} must not reorder before {penetration}px penetration",
            ratio.value(),
        );

        let Some(grab) = desktop.begin_tiled_move(left, TiledMoveAnchor::Preserve) else {
            panic!("master should start a second tiled move");
        };
        assert!(desktop.update_tiled_move(&grab, (penetration, 0)));
        let center = 250_i32.saturating_add(penetration);
        assert!(
            desktop
                .finish_tiled_move(&grab, (f64::from(center), 300.0), None)
                .is_some()
        );
        assert_eq!(
            desktop.target(left),
            Some(LayoutRect::new((500, 0), (500, 600))),
            "ratio {} must reorder at {penetration}px penetration",
            ratio.value(),
        );
    }
}

#[test]
fn reorder_ratio_is_sampled_at_grab_start() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let right = desktop.create_view(false).unwrap_or(ViewId(0));
    let left = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(right));
    assert!(desktop.map_view(left));
    let Some(resistant) = sweets_config::ReorderRatio::new(0.9) else {
        panic!("0.9 must be a valid reorder ratio");
    };
    let Some(eager) = sweets_config::ReorderRatio::new(0.1) else {
        panic!("0.1 must be a valid reorder ratio");
    };
    assert!(desktop.replace_reorder_ratio(resistant));

    let Some(grab) = desktop.begin_tiled_move(left, TiledMoveAnchor::Preserve) else {
        panic!("master should start a tiled move");
    };
    assert!(desktop.replace_reorder_ratio(eager));
    assert!(desktop.update_tiled_move(&grab, (50, 0)));
    assert!(
        desktop
            .finish_tiled_move(&grab, (300.0, 300.0), None)
            .is_some()
    );
    assert_eq!(
        desktop.target(left),
        Some(LayoutRect::new((0, 0), (500, 600)))
    );

    let Some(grab) = desktop.begin_tiled_move(left, TiledMoveAnchor::Preserve) else {
        panic!("master should start a second tiled move");
    };
    assert!(desktop.update_tiled_move(&grab, (50, 0)));
    assert!(
        desktop
            .finish_tiled_move(&grab, (300.0, 300.0), None)
            .is_some()
    );
    assert_eq!(
        desktop.target(left),
        Some(LayoutRect::new((500, 0), (500, 600)))
    );
    assert_eq!(
        desktop.target(right),
        Some(LayoutRect::new((0, 0), (500, 600)))
    );

    let Some(grab) = desktop.begin_tiled_move(left, TiledMoveAnchor::Preserve) else {
        panic!("stack should start a reverse tiled move");
    };
    assert!(desktop.update_tiled_move(&grab, (-50, 0)));
    assert!(
        desktop
            .finish_tiled_move(&grab, (700.0, 300.0), None)
            .is_some()
    );
    assert_eq!(
        desktop.target(left),
        Some(LayoutRect::new((0, 0), (500, 600)))
    );
    assert_eq!(
        desktop.target(right),
        Some(LayoutRect::new((500, 0), (500, 600)))
    );
}

#[test]
fn generic_drop_zones_reorder_every_spatial_layout() {
    for layout in [
        crate::layout::LayoutKind::Tile,
        crate::layout::LayoutKind::Centered,
        crate::layout::LayoutKind::Grid,
        crate::layout::LayoutKind::Columns,
        crate::layout::LayoutKind::Dwindle,
    ] {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1200, 900)),
        )]);
        let oldest = desktop.create_view(false).unwrap_or(ViewId(0));
        let middle = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(oldest));
        assert!(desktop.map_view(middle));
        assert!(desktop.map_view(master));
        assert_eq!(
            desktop.set_layout(layout),
            layout != crate::layout::LayoutKind::Tile
        );

        let Some(grab) = desktop.begin_tiled_move(master, TiledMoveAnchor::Preserve) else {
            panic!("{layout:?} master should start a tiled move");
        };
        let Some(origin) = grab
            .slots
            .iter()
            .find_map(|(id, slot)| (*id == master).then_some(*slot))
        else {
            panic!("drag snapshot must include the master");
        };
        let Some(target) = grab
            .slots
            .iter()
            .find_map(|(id, slot)| (*id == oldest).then_some(*slot))
        else {
            panic!("drag snapshot must include the oldest tile");
        };
        let origin_center = center(origin);
        let target_center = center(target);
        assert!(desktop.update_tiled_move(
            &grab,
            (
                target_center.0.saturating_sub(origin_center.0),
                target_center.1.saturating_sub(origin_center.1),
            ),
        ));
        assert!(
            desktop
                .finish_tiled_move(
                    &grab,
                    (f64::from(target_center.0), f64::from(target_center.1)),
                    None,
                )
                .is_some()
        );
        let order = &desktop
            .workspace(grab.workspace)
            .expect("drag workspace must remain present")
            .tiled_order;
        assert_eq!(order, &[middle, oldest, master], "{layout:?}");
    }
}

#[test]
fn overlapping_layouts_use_explicit_drop_policy() {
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

    let Some(grab) = desktop.begin_tiled_move(master, TiledMoveAnchor::Preserve) else {
        panic!("deck master should start a tiled move");
    };
    let target = grab
        .slots
        .iter()
        .find_map(|(id, slot)| (*id == stack).then_some(*slot))
        .expect("deck snapshot must include its stack slot");
    let target_center = center(target);
    let origin_center = center(grab.visual_origin);
    assert!(desktop.update_tiled_move(
        &grab,
        (
            target_center.0.saturating_sub(origin_center.0),
            target_center.1.saturating_sub(origin_center.1),
        ),
    ));
    assert!(
        desktop
            .finish_tiled_move(
                &grab,
                (f64::from(target_center.0), f64::from(target_center.1)),
                None,
            )
            .is_some()
    );
    assert_eq!(
        desktop
            .workspace(grab.workspace)
            .expect("deck workspace must remain present")
            .tiled_order,
        [stack, master, oldest]
    );

    assert!(desktop.set_layout(crate::layout::LayoutKind::Monocle));
    let before = desktop
        .workspace(grab.workspace)
        .expect("monocle workspace must remain present")
        .tiled_order
        .clone();
    let Some(grab) = desktop.begin_tiled_move(oldest, TiledMoveAnchor::Preserve) else {
        panic!("focused monocle tile should start a tiled move");
    };
    assert!(desktop.update_tiled_move(&grab, (200, 100)));
    assert!(
        desktop
            .finish_tiled_move(&grab, (700.0, 400.0), None)
            .is_some()
    );
    assert_eq!(
        desktop
            .workspace(grab.workspace)
            .expect("monocle workspace must remain present")
            .tiled_order,
        before
    );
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

fn center(rect: LayoutRect) -> (i32, i32) {
    (
        rect.location.0.saturating_add(rect.size.0 / 2),
        rect.location.1.saturating_add(rect.size.1 / 2),
    )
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
    let finish = desktop.finish_tiled_move(&grab, (1_000.0, 300.0), None);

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

#[test]
fn tiled_drag_leaves_special_workspace_only_on_another_output() {
    for occupied in [false, true] {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        if occupied {
            assert!(desktop.focus_output(Direction::Right));
            let resident = desktop.create_view(false).expect("numbered resident");
            assert!(desktop.map_view(resident));
            assert!(desktop.focus_output(Direction::Left));
        }
        assert!(desktop.toggle_special_workspace(&sweets_config::SpecialName::default()));
        let survivor = desktop.create_view(false).expect("special resident");
        let dragged = desktop.create_view(false).expect("dragged view");
        assert!(desktop.map_view(survivor));
        assert!(desktop.map_view(dragged));
        let special = desktop
            .workspace_for_view(dragged)
            .expect("special workspace");
        assert!(special.is_special());

        let grab = desktop
            .begin_tiled_move(dragged, TiledMoveAnchor::Preserve)
            .expect("same-output grab");
        assert!(desktop.mark_move_overlay_moved(dragged));
        assert!(desktop.update_tiled_move(&grab, (400, 0)));
        let finish = desktop
            .finish_tiled_move(&grab, (600.0, 300.0), None)
            .expect("same-output drop");
        assert!(!finish.workspace_changed);
        assert_eq!(desktop.workspace_for_view(dragged), Some(special));
        assert_eq!(
            desktop.target(dragged).expect("reordered tile").location.0,
            400
        );

        let grab = desktop
            .begin_tiled_move(dragged, TiledMoveAnchor::Preserve)
            .expect("cross-output grab");
        assert!(desktop.mark_move_overlay_moved(dragged));
        assert!(desktop.update_tiled_move(&grab, (950, 0)));
        let point = (1550.0, 300.0);
        let expected = if occupied {
            LayoutRect::new((1300, 0), (500, 700))
        } else {
            LayoutRect::new((800, 0), (1000, 700))
        };
        assert_eq!(
            desktop.tiled_drop_hint(&grab, point, None),
            Some(("right".to_owned(), expected)),
            "occupied destination: {occupied}",
        );
        let finish = desktop
            .finish_tiled_move(&grab, point, None)
            .expect("cross-output drop");
        assert!(finish.workspace_changed);
        assert_eq!(desktop.target(dragged), Some(expected));
        assert_eq!(desktop.output_name_for_view(dragged), Some("right"));
        assert!(
            desktop
                .workspace_for_view(dragged)
                .expect("destination workspace")
                .numbered()
                .is_some()
        );
        assert!(!desktop.is_floating(dragged));
        assert_eq!(desktop.focused(), Some(dragged));
        assert_eq!(desktop.workspace_for_view(survivor), Some(special));
        assert_eq!(desktop.special_workspace_output_name(), Some("left"));
    }
}

#[test]
fn cross_output_drop_lands_where_the_prospective_layout_puts_it() {
    // the destination holds one window covering its whole work area, so every
    // drop point is inside that window's current slot. Only the prospective
    // two-tile layout distinguishes a master-side drop from a stack-side one.
    let drop_index = |drop_x: f64| {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        let dragged = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(dragged));

        assert!(desktop.focus_output(Direction::Right));
        let destination = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(destination));
        assert!(desktop.focus_output(Direction::Left));
        desktop.focus(dragged);

        let grab = desktop.begin_tiled_move(dragged, TiledMoveAnchor::Preserve);
        let grab = grab.expect("tiled grab");
        assert!(desktop.update_tiled_move(&grab, (900, 0)));
        assert!(
            desktop
                .finish_tiled_move(&grab, (drop_x, 350.0), None)
                .is_some_and(|finish| finish.workspace_changed)
        );
        assert_eq!(desktop.output_name_for_view(dragged), Some("right"));
        let dragged_target = desktop.target(dragged).expect("dragged target");
        let destination_target = desktop.target(destination).expect("destination target");
        (dragged_target, destination_target)
    };

    // dropped on the master side: the incoming window takes the master slot.
    let (dragged_target, destination_target) = drop_index(1_000.0);
    assert_eq!(dragged_target, LayoutRect::new((800, 0), (500, 700)));
    assert_eq!(destination_target, LayoutRect::new((1_300, 0), (500, 700)));

    // dropped on the stack side: the resident window keeps master.
    let (dragged_target, destination_target) = drop_index(1_600.0);
    assert_eq!(dragged_target, LayoutRect::new((1_300, 0), (500, 700)));
    assert_eq!(destination_target, LayoutRect::new((800, 0), (500, 700)));
}

/// every mapped view's presented rectangle, so a whole workspace can be
/// compared before and after a move.
fn layout_of(desktop: &DesktopState, views: &[ViewId]) -> Vec<Option<LayoutRect>> {
    views.iter().map(|id| desktop.target(*id)).collect()
}

fn mapped(desktop: &mut DesktopState, count: usize) -> Vec<ViewId> {
    (0..count)
        .filter_map(|_| {
            let id = desktop.create_view(false)?;
            desktop.map_view(id).then_some(id)
        })
        .collect()
}

fn two_outputs() -> DesktopState {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
        OutputDescriptor::test("right", LayoutRect::new((800, 0), (1_000, 800))),
    ]);
    desktop
}

#[test]
fn a_keyboard_output_move_returns_a_tile_to_the_slot_it_left() {
    // the report: a stack window moved to another monitor and back was given
    // the master slot instead of resuming its own place in the stack.
    let mut desktop = two_outputs();
    assert!(desktop.focus_output(Direction::Right));
    let views = mapped(&mut desktop, 4);
    if views.len() != 4 {
        return;
    }
    let before = layout_of(&desktop, &views);

    // a stack member: not the tile that owns the full height of the output.
    let Some(travelling) = views
        .iter()
        .copied()
        .find(|id| desktop.target(*id).is_some_and(|rect| rect.size.1 < 800))
    else {
        return;
    };

    assert!(desktop.move_view_to_output(travelling, Direction::Left));
    assert_eq!(desktop.output_name_for_view(travelling), Some("left"));
    assert!(desktop.move_view_to_output(travelling, Direction::Right));

    assert_eq!(desktop.output_name_for_view(travelling), Some("right"));
    assert_eq!(layout_of(&desktop, &views), before);
}

#[test]
fn a_first_keyboard_entry_enters_from_the_edge_it_crossed() {
    // a left-edge arrival belongs in the left stack, not the right-side master
    let mut desktop = two_outputs();
    assert!(desktop.focus_output(Direction::Right));
    let resident = mapped(&mut desktop, 3);
    if resident.len() != 3 {
        return;
    }
    // left -> top -> right.
    assert!(desktop.cycle_master_position(CycleDirection::Next));
    assert!(desktop.cycle_master_position(CycleDirection::Next));
    let Some(master) = resident
        .iter()
        .copied()
        .find(|id| desktop.target(*id).is_some_and(|rect| rect.size.1 == 800))
    else {
        return;
    };
    let master_rect = desktop.target(master);

    assert!(desktop.focus_output(Direction::Left));
    let arriving = mapped(&mut desktop, 1);
    let [arriving] = arriving.as_slice() else {
        return;
    };
    assert!(desktop.move_view_to_output(*arriving, Direction::Right));

    assert_eq!(desktop.output_name_for_view(*arriving), Some("right"));
    // the resident master keeps the right half; the arrival joins the column
    // on the left, which is the edge it crossed.
    assert_eq!(desktop.target(master), master_rect);
    assert!(
        desktop
            .target(*arriving)
            .is_some_and(|rect| rect.location.0 < 1_300 && rect.size.1 < 800)
    );
}

#[test]
fn an_arrival_across_a_full_width_master_joins_the_stack() {
    // a master at the bottom spans the whole width, so it touches the left edge exactly as the
    // stack above it does.
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 900))),
        OutputDescriptor::test("right", LayoutRect::new((800, 0), (1_000, 600))),
    ]);
    assert!(desktop.focus_output(Direction::Right));
    let resident = mapped(&mut desktop, 3);
    if resident.len() != 3 {
        return;
    }
    // left -> Top -> Right -> Bottom.
    for _ in 0..3 {
        assert!(desktop.cycle_master_position(CycleDirection::Next));
    }
    let Some(master) = resident
        .iter()
        .copied()
        .find(|id| desktop.target(*id).is_some_and(|rect| rect.size.0 == 1_000))
    else {
        return;
    };
    let master_rect = desktop.target(master);

    assert!(desktop.focus_output(Direction::Left));
    let arriving = mapped(&mut desktop, 1);
    let [arriving] = arriving.as_slice() else {
        return;
    };
    // full height on the taller output, so its centre sits in the master band.
    assert_eq!(
        desktop.target(*arriving),
        Some(LayoutRect::new((0, 0), (800, 900)))
    );
    assert!(desktop.move_view_to_output(*arriving, Direction::Right));

    assert_eq!(desktop.output_name_for_view(*arriving), Some("right"));
    // the resident keeps the full-width master row along the bottom, and the
    // arrival joins the stack row above it at the edge it crossed.
    assert_eq!(desktop.target(master), master_rect);
    assert!(
        desktop
            .target(*arriving)
            .is_some_and(|rect| rect.size.0 < 1_000 && rect.location.0 == 800)
    );
}

#[test]
fn a_move_grab_is_dragging_only_once_it_has_travelled() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let view = desktop.create_view(false).expect("view");
    assert!(desktop.map_view(view));

    assert!(desktop.begin_move_overlay(view));
    assert_eq!(desktop.move_overlay(), Some(view));
    assert_eq!(desktop.dragged_view(), None);

    assert!(desktop.mark_move_overlay_moved(view));
    assert_eq!(desktop.dragged_view(), Some(view));
    // only the first motion is the transition; later ones change nothing
    assert!(!desktop.mark_move_overlay_moved(view));
    assert_eq!(desktop.dragged_view(), Some(view));

    assert!(desktop.clear_move_overlay(view));
    assert_eq!(desktop.dragged_view(), None);
    // a grab that has ended cannot be marked back into dragging
    assert!(!desktop.mark_move_overlay_moved(view));
    assert_eq!(desktop.dragged_view(), None);
}

#[test]
fn insert_hint_names_the_slot_the_drop_lands_in() {
    let hint_then_drop = |delta: (i32, i32), point: (f64, f64)| {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (1000, 600))),
            OutputDescriptor::test("right", LayoutRect::new((1000, 0), (1000, 700))),
        ]);
        let views = (0..3)
            .map(|_| {
                let id = desktop.create_view(false).expect("view");
                assert!(desktop.map_view(id));
                id
            })
            .collect::<Vec<_>>();
        assert!(desktop.focus_output(Direction::Right));
        let resident = desktop.create_view(false).expect("resident");
        assert!(desktop.map_view(resident));
        assert!(desktop.focus_output(Direction::Left));
        // new windows enter as master, so the first one is the bottom of the stack
        let dragged = views[0];
        assert_eq!(
            desktop.target(dragged),
            Some(LayoutRect::new((500, 300), (500, 300)))
        );
        desktop.focus(dragged);

        let grab = desktop
            .begin_tiled_move(dragged, TiledMoveAnchor::Preserve)
            .expect("tiled grab");
        assert!(desktop.update_tiled_move(&grab, delta));
        assert!(desktop.mark_move_overlay_moved(dragged));
        let hint = desktop.tiled_drop_hint(&grab, point, None);
        assert!(desktop.finish_tiled_move(&grab, point, None).is_some());
        let landed = desktop
            .output_name_for_view(dragged)
            .map(str::to_owned)
            .zip(desktop.target(dragged));
        (hint, landed)
    };

    for (delta, point) in [
        // up past the stack slot above
        ((0, -250), (750.0, 200.0)),
        // across into the master
        ((-450, 0), (300.0, 450.0)),
        // not far enough to cross anything
        ((3, 0), (760.0, 450.0)),
        // onto the other output, on the master side and the stack side
        ((500, 0), (1_200.0, 350.0)),
        ((1_100, 0), (1_800.0, 350.0)),
    ] {
        let (hint, landed) = hint_then_drop(delta, point);
        assert!(hint.is_some(), "a drag at {point:?} resolves a hint");
        assert_eq!(hint, landed, "the hint at {point:?} is where it landed");
    }
}

#[test]
fn move_placement_toggles_preserve_geometry_and_cancel_without_changing_mode() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let id = desktop.create_view(false).expect("view");
    desktop.map_view(id);
    let mut grab = desktop
        .begin_tiled_move(id, TiledMoveAnchor::Preserve)
        .expect("move");
    desktop.enable_move_placement(&mut grab);
    desktop.update_tiled_move(&grab, (120, 50));
    let carried = desktop.target(id);
    for _ in 0..5 {
        assert!(grab.toggle_drop_intent());
        assert_eq!(desktop.target(id), carried);
        assert!(!desktop.is_floating(id));
    }
    desktop.cancel_tiled_move(&grab);
    assert!(!desktop.is_floating(id));
    assert!(desktop.move_overlay().is_none());
    assert!(desktop.move_drop_visual(&grab).is_none());
}

#[test]
fn floating_move_tiles_at_its_hint_instead_of_its_remembered_slot() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let first = desktop.create_view(false).expect("first");
    desktop.map_view(first);
    let second = desktop.create_view(false).expect("second");
    desktop.map_view(second);
    desktop.set_view_floating(first, true, (400, 300));
    let origin = desktop.begin_floating_grab(first).expect("floating move");
    desktop.begin_move_overlay(first);
    let mut grab = desktop
        .floating_move_drop(first, origin)
        .expect("drop context");
    assert!(grab.toggle_drop_intent());
    desktop.mark_move_overlay_moved(first);
    let point = (900.0, 300.0);
    let hint = desktop.tiled_drop_hint(&grab, point, None).expect("hint").1;
    desktop.finish_tiled_move(&grab, point, None).expect("drop");
    assert!(!desktop.is_floating(first));
    assert_eq!(desktop.target(first), Some(hint));
    assert!(
        desktop.target(first).expect("target").location.0
            > desktop.target(second).expect("peer").location.0
    );
    assert!(desktop.move_overlay().is_none());
}

#[test]
fn tiled_move_floats_on_destination_and_retired_context_cannot_drop_again() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (1000, 600))),
        OutputDescriptor::test("right", LayoutRect::new((1000, 0), (800, 600))),
    ]);
    let id = desktop.create_view(false).expect("view");
    desktop.map_view(id);
    let mut grab = desktop
        .begin_tiled_move(id, TiledMoveAnchor::Preserve)
        .expect("move");
    desktop.enable_move_placement(&mut grab);
    desktop.update_tiled_move(&grab, (1000, 0));
    assert!(grab.toggle_drop_intent());
    let released = desktop.target(id).expect("carried target");
    let finish = desktop
        .finish_move_as_floating(&grab, (1400.0, 300.0).into(), None)
        .expect("drop");
    assert!(finish.workspace_changed);
    assert!(desktop.is_floating(id));
    assert_eq!(desktop.output_name_for_view(id), Some("right"));
    assert_eq!(desktop.target(id), Some(released));
    assert!(desktop.move_overlay().is_none());
    assert!(
        desktop
            .finish_move_as_floating(&grab, (100.0, 100.0).into(), Some(finish.released_outer))
            .is_none()
    );
}

#[test]
fn floating_drop_constrains_size_and_stays_reachable_on_its_source_output() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let id = desktop.create_view(false).expect("view");
    desktop.map_view(id);
    desktop.set_size_hints(
        id,
        crate::desktop::WindowSizeHints {
            maximum: Some((320, 240)),
            ..Default::default()
        },
    );
    let mut grab = desktop
        .begin_tiled_move(id, TiledMoveAnchor::CenterAt((10.0, 10.0)))
        .expect("move");
    desktop.enable_move_placement(&mut grab);
    grab.toggle_drop_intent();
    let finish = desktop
        .finish_move_as_floating(&grab, (10.0, 10.0).into(), None)
        .expect("drop");
    assert!(!finish.workspace_changed);
    assert!(desktop.is_floating(id));
    let border = desktop.border_width(id).saturating_mul(2);
    let outer = (320 + border, 240 + border);
    assert_eq!(
        desktop.target(id),
        Some(LayoutRect::new((32 - outer.0, 32 - outer.1), outer))
    );
}
