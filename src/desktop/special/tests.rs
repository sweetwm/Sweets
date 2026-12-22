use super::*;
use crate::{
    desktop::{Direction, OutputDescriptor},
    layout::{LayoutKind, LayoutRect},
};
use sweets_config::SpecialViewAction;

#[test]
fn solo_cycles_root_families_and_repairs_minimize_removal_and_arrivals() {
    let mut desktop = desktop();
    let name = SpecialName::default();
    assert!(desktop.toggle_special_workspace(&name));
    let first = desktop.create_view(true).expect("first root");
    let second = desktop.create_view(true).expect("second root");
    let child = desktop.create_view(true).expect("dialog");
    assert!(desktop.set_view_parent(child, Some(first)));
    for id in [first, second, child] {
        assert!(desktop.map_view(id));
    }
    let membership = desktop.special_workspaces()[0].2.clone();
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.is_visible(first) && desktop.is_visible(child));
    assert!(!desktop.is_visible(second) && desktop.target(second).is_none());
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.is_visible(second));
    assert!(!desktop.is_visible(first) && !desktop.is_visible(child));
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Previous));
    assert!(desktop.set_minimized(first, true));
    assert!(desktop.is_visible(second) && !desktop.is_visible(child));
    let arrival = desktop.create_view(true).expect("arrival");
    assert!(desktop.map_view(arrival));
    assert!(!desktop.is_visible(arrival));
    assert_eq!(desktop.focused(), Some(second));
    assert!(desktop.remove_view(second));
    assert!(desktop.is_visible(arrival));
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::All));
    assert!(desktop.is_visible(arrival));
    assert_eq!(
        desktop.special_workspaces()[0].2,
        vec![first, child, arrival]
    );
    assert_eq!(membership, vec![first, second, child]);
}

#[test]
fn solo_memory_survives_hiding_but_toggle_and_all_restore_the_complete_collection() {
    let mut desktop = desktop();
    let name = SpecialName::default();
    assert!(desktop.toggle_special_workspace(&name));
    let first = desktop.create_view(true).expect("first");
    let second = desktop.create_view(true).expect("second");
    for id in [first, second] {
        assert!(desktop.map_view(id));
    }
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    desktop.hide_special_workspace();
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(!desktop.is_visible(first) && desktop.is_visible(second));
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.is_visible(first));
    assert!(desktop.toggle_special_workspace(&name));
    assert!(desktop.toggle_special_workspace(&name));
    assert!(desktop.is_visible(first) && desktop.is_visible(second));
    assert!(!desktop.select_special_workspace(&name, SpecialViewAction::All));
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.is_visible(first));
    assert!(desktop.reveal_special_view(second));
    assert!(desktop.is_visible(second) && !desktop.is_visible(first));
    assert!(desktop.set_minimized(first, true));
    assert!(desktop.set_minimized(second, true));
    assert!(!desktop.special_workspace_visible());
    assert!(!desktop.select_special_workspace(&name, SpecialViewAction::Next));
}

#[test]
fn a_tab_run_cycles_as_one_family_without_empty_slots_or_membership_changes() {
    let mut desktop = desktop();
    let name = SpecialName::default();
    assert!(desktop.toggle_special_workspace(&name));
    assert!(desktop.set_layout(LayoutKind::Columns));
    let tabs: [ViewId; 3] = std::array::from_fn(|_| {
        let id = desktop.create_view(false).expect("tile");
        assert!(desktop.map_view(id));
        id
    });
    assert!(desktop.focus(tabs[0]));
    let direction = if desktop.target(tabs[0]).expect("first tile").location.0
        > desktop.target(tabs[1]).expect("second tile").location.0
    {
        Direction::Left
    } else {
        Direction::Right
    };
    assert!(desktop.group_join(direction));
    let group = desktop.group_members(tabs[0]);
    assert_eq!(group.len(), 2);
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert_eq!(desktop.group_members(tabs[0]), group);
    assert!(desktop.group_shown(tabs[0]).is_some());
    let shown = desktop.group_shown(tabs[0]).expect("shown tab");
    assert_eq!(desktop.target(shown).expect("sole tile").size.0, 800);
    let dormant = group
        .iter()
        .copied()
        .find(|id| *id != shown)
        .expect("hidden tab");
    let dialog = desktop.create_view(true).expect("dormant tab dialog");
    assert!(desktop.set_view_parent(dialog, Some(dormant)));
    assert!(desktop.map_view(dialog));
    assert!(!desktop.is_visible(dialog));
    assert_ne!(desktop.focused(), Some(dialog));
    assert!(desktop.set_maximized(dialog, true));
    assert!(!desktop.is_visible(dialog));
    assert!(desktop.is_visible(shown));
    assert_eq!(
        desktop.cover_for_workspace(
            desktop
                .workspace_for_view(dialog)
                .expect("dialog workspace")
        ),
        None
    );
    desktop.replace_focus_debounce(std::time::Duration::from_secs(1));
    let before = desktop.focus_recency(dormant);
    desktop.reveal_special_view(dialog);
    assert!(desktop.focus(dialog));
    assert!(desktop.focus_recency(dormant) > before);
    assert!(desktop.is_visible(dialog));
    assert!(desktop.set_maximized(dialog, false));
    assert_eq!(desktop.group_shown(dormant), Some(dormant));
    let other = tabs
        .into_iter()
        .find(|id| !group.contains(id))
        .expect("other root");
    assert!(!desktop.is_visible(other) && desktop.target(other).is_none());
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.is_visible(other));
    assert_eq!(desktop.target(other).expect("sole tile").size.0, 800);
    assert_eq!(desktop.group_members(tabs[0]), group);
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::All));
    assert_eq!(desktop.group_members(tabs[0]), group);
    assert!(desktop.target(other).expect("restored slot").size.0 < 800);
}

#[test]
fn solo_shows_descendants_at_the_parent_depth_limit() {
    let mut desktop = desktop();
    let name = SpecialName::default();
    assert!(desktop.toggle_special_workspace(&name));
    let mut leaf = desktop.create_view(true).expect("root");
    assert!(desktop.map_view(leaf));
    for _ in 0..16 {
        let child = desktop.create_view(true).expect("descendant");
        assert!(desktop.set_view_parent(child, Some(leaf)));
        assert!(desktop.map_view(child));
        leaf = child;
    }
    let overflow = desktop.create_view(true).expect("separate root");
    assert!(!desktop.set_view_parent(overflow, Some(leaf)));
    assert!(desktop.map_view(overflow));

    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.is_visible(leaf));
    assert!(!desktop.is_visible(overflow));
}

#[test]
fn parent_validation_blocks_cycles_and_solo_keeps_an_unmapped_parent_child_hidden() {
    let mut desktop = desktop();
    let name = SpecialName::default();
    assert!(desktop.toggle_special_workspace(&name));
    let root = desktop.create_view(true).expect("root");
    let child = desktop.create_view(true).expect("child");
    assert!(desktop.set_view_parent(child, Some(root)));
    assert!(!desktop.set_view_parent(root, Some(child)));
    assert!(desktop.map_view(root));
    assert!(desktop.map_view(child));
    assert!(desktop.select_special_workspace(&name, SpecialViewAction::Next));
    assert!(desktop.is_visible(root) && desktop.is_visible(child));
    assert!(desktop.unmap_view(root));
    assert!(!desktop.is_visible(child));
    assert!(!desktop.special_workspace_visible());
}

fn desktop() -> DesktopState {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
        OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
    ]);
    desktop
}

#[test]
fn special_layout_ignores_panel_reservations_through_rehosting_and_output_resize() {
    let mut desktop = desktop();
    let base = desktop.create_view(false).expect("numbered view");
    assert!(desktop.map_view(base));
    let panel = LayoutRect::new((0, 40), (800, 560));
    assert!(desktop.set_output_work_areas(&[("left".to_owned(), panel)]));
    assert_eq!(desktop.target(base), Some(panel));
    assert!(desktop.toggle_special_workspace(&SpecialName::default()));
    let special = desktop.create_view(false).expect("special view");
    assert!(desktop.map_view(special));
    assert_eq!(desktop.target(special), desktop.output_bounds("left"));

    for area in [LayoutRect::new((0, 80), (800, 520)), panel] {
        assert!(desktop.set_output_work_areas(&[("left".to_owned(), area)]));
        assert_eq!(desktop.target(base), Some(area));
        assert_eq!(desktop.target(special), desktop.output_bounds("left"));
    }
    desktop.hide_special_workspace();
    let incoming = desktop.create_view(false).expect("incoming view");
    assert!(desktop.map_view(incoming));
    assert!(desktop.move_focused_to_special_workspace(&SpecialName::default()));
    assert_eq!(desktop.target(incoming).expect("hidden tile").location.1, 0);
    assert!(desktop.toggle_special_workspace(&SpecialName::default()));
    for id in [special, incoming] {
        let target = desktop.target(id).expect("special tile");
        assert_eq!(target.location.1, 0);
        assert_eq!(target.size.1, 600);
    }
    assert!(desktop.focus_output(Direction::Right));
    for id in [special, incoming] {
        assert_eq!(desktop.target(id).expect("rehosted tile").size.1, 700);
    }
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
        OutputDescriptor::test("right", LayoutRect::new((800, 0), (1200, 900))),
    ]);
    for id in [special, incoming] {
        assert_eq!(desktop.target(id).expect("resized tile").size.1, 900);
    }
}

#[test]
fn floating_special_windows_open_and_maximize_against_the_full_output() {
    let mut desktop = desktop();
    let panel = LayoutRect::new((0, 40), (800, 560));
    assert!(desktop.set_output_work_areas(&[("left".to_owned(), panel)]));
    assert!(desktop.toggle_special_workspace(&SpecialName::default()));
    let floating = desktop.create_view(true).expect("floating special view");
    assert!(desktop.map_view(floating));
    assert_eq!(
        desktop.target(floating),
        Some(LayoutRect::new((80, 60), (640, 480))),
    );
    assert!(desktop.set_maximized(floating, true));
    assert_eq!(desktop.target(floating), desktop.output_bounds("left"));
    assert!(desktop.set_output_work_areas(&[]));
    assert_eq!(desktop.target(floating), desktop.output_bounds("left"));
}

#[test]
fn visible_special_workspace_owns_new_windows_and_overlays_numbered_views() {
    let mut desktop = desktop();
    let base = desktop.create_view(false).expect("base view");
    assert!(desktop.map_view(base));
    assert!(desktop.toggle_special_workspace(&SpecialName::default()));

    let special = desktop.create_view(false).expect("special view");
    assert!(desktop.map_view(special));
    assert!(desktop.special_workspace_contains(special));
    assert!(desktop.is_visible(base));
    assert!(desktop.is_visible(special));
    assert_eq!(
        desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
        [special, base]
    );

    assert!(desktop.toggle_special_workspace(&SpecialName::default()));
    assert!(!desktop.special_workspace_visible());
    assert!(!desktop.is_visible(special));
    assert_eq!(desktop.focused(), Some(base));
}

#[test]
fn named_special_workspace_reports_live_occupancy_and_visibility() {
    let mut desktop = desktop();
    let notes = named("notes");
    assert!(desktop.special_workspace_is_empty(&notes));
    assert!(!desktop.special_workspace_named_visible(&notes));

    assert!(desktop.toggle_special_workspace(&notes));
    assert!(desktop.special_workspace_is_empty(&notes));
    assert!(desktop.special_workspace_named_visible(&notes));

    let view = desktop.create_view(false).expect("notes view");
    assert!(desktop.map_view(view));
    assert!(!desktop.special_workspace_is_empty(&notes));
    assert!(desktop.set_minimized(view, true));
    assert!(!desktop.special_workspace_is_empty(&notes));
    assert!(desktop.set_minimized(view, false));

    assert!(desktop.toggle_special_workspace(&notes));
    assert!(!desktop.special_workspace_named_visible(&notes));
    assert!(!desktop.special_workspace_is_empty(&notes));

    assert!(desktop.unmap_view(view));
    assert!(desktop.special_workspace_is_empty(&notes));
}

#[test]
fn hidden_special_workspace_persists_and_auto_hides_after_its_final_unmap() {
    let mut desktop = desktop();
    let base = desktop.create_view(false).expect("base view");
    assert!(desktop.map_view(base));
    let moved = desktop.create_view(false).expect("moved view");
    assert!(desktop.map_view(moved));
    assert!(desktop.move_focused_to_special_workspace(&SpecialName::default()));
    assert!(!desktop.special_workspace_visible());
    assert!(desktop.special_workspace_contains(moved));

    assert!(desktop.toggle_special_workspace(&SpecialName::default()));
    assert_eq!(desktop.focused(), Some(moved));
    assert!(desktop.set_layout(LayoutKind::Monocle));
    assert_eq!(desktop.layout_for_view(moved), Some(LayoutKind::Monocle));
    assert!(desktop.unmap_view(moved));
    assert!(!desktop.special_workspace_visible());
}

#[test]
fn urgent_special_view_does_not_mark_numbered_workspace() {
    let mut desktop = desktop();
    let base = desktop.create_view(false).expect("base view");
    assert!(desktop.map_view(base));
    let special = desktop.create_view(false).expect("special view");
    assert!(desktop.map_view(special));
    assert!(desktop.move_focused_to_special_workspace(&named("notes")));
    assert!(desktop.set_urgent(special));
    assert!(desktop.special_workspace_contains(special));
    assert!(
        !desktop
            .workspace_snapshot(1, None)
            .expect("workspace")
            .expect("one")
            .urgent
    );
}

#[test]
fn explicit_output_focus_rehosts_special_workspace_and_remembered_float_geometry() {
    let mut desktop = desktop();
    assert!(desktop.toggle_special_workspace(&SpecialName::default()));
    let floating = desktop.create_view(true).expect("floating view");
    assert!(desktop.map_view(floating));
    assert_eq!(desktop.output_name_for_view(floating), Some("left"));

    assert!(desktop.focus_output(Direction::Right));
    assert_eq!(desktop.output_name_for_view(floating), Some("right"));
    let target = desktop.target(floating).expect("floating target");
    assert!(target.location.0 >= 800);
    assert!(target.location.1 >= 0);
}

fn named(name: &str) -> SpecialName {
    SpecialName::parse(name).expect("name should be a plain identifier")
}

#[test]
fn refused_special_reveal_does_not_create_workspace() {
    let name = named("notes");
    let mut without_output = DesktopState::default();
    assert!(!without_output.toggle_special_workspace(&name));
    assert!(without_output.special_workspaces().is_empty());

    let mut desktop = desktop();
    assert!(desktop.set_overview_open(true));
    assert!(!desktop.toggle_special_workspace(&name));
    assert!(desktop.special_workspaces().is_empty());
    assert!(desktop.set_overview_open(false));
    assert!(desktop.toggle_special_workspace(&name));
    assert!(desktop.special_workspace_named_visible(&name));
}

#[test]
fn two_named_special_workspaces_hold_separate_windows_and_show_one_at_a_time() {
    let mut desktop = desktop();
    let base = desktop.create_view(false).expect("base view");
    assert!(desktop.map_view(base));

    let music = desktop.create_view(false).expect("music view");
    assert!(desktop.map_view(music));
    assert!(desktop.move_focused_to_special_workspace(&named("music")));
    let notes = desktop.create_view(false).expect("notes view");
    assert!(desktop.map_view(notes));
    assert!(desktop.move_focused_to_special_workspace(&named("notes")));

    // two names are two memberships: neither window is visible while both
    // overlays are hidden, and neither has an output
    assert!(!desktop.is_visible(music));
    assert!(!desktop.is_visible(notes));
    assert_eq!(desktop.output_name_for_view(music), None);

    assert!(desktop.toggle_special_workspace(&named("music")));
    assert!(desktop.is_visible(music));
    assert!(!desktop.is_visible(notes));
    assert_eq!(desktop.output_name_for_view(music), Some("left"));

    // showing the second hides the first in the same turn
    assert!(desktop.toggle_special_workspace(&named("notes")));
    assert!(!desktop.is_visible(music));
    assert!(desktop.is_visible(notes));
    assert_eq!(desktop.output_name_for_view(music), None);

    assert!(desktop.toggle_special_workspace(&named("notes")));
    assert!(!desktop.special_workspace_visible());
    assert!(desktop.is_visible(base));
    assert_eq!(desktop.focused(), Some(base));
}

#[test]
fn a_reload_retires_an_emptied_unnamed_workspace_without_orphaning_windows() {
    let mut desktop = desktop();
    let kept = desktop.create_view(false).expect("kept view");
    assert!(desktop.map_view(kept));
    assert!(desktop.move_focused_to_special_workspace(&named("music")));

    desktop.replace_special_names(&[named("notes")]);
    assert!(desktop.special_workspace_contains(kept));
    assert_eq!(
        desktop
            .special_workspaces()
            .into_iter()
            .map(|(name, _, _)| name)
            .collect::<Vec<_>>(),
        [named("music"), named("notes")]
    );

    assert!(desktop.unmap_view(kept));
    assert_eq!(
        desktop
            .special_workspaces()
            .into_iter()
            .map(|(name, _, _)| name)
            .collect::<Vec<_>>(),
        [named("music"), named("notes")]
    );
    assert!(desktop.map_view(kept));
    assert!(desktop.special_workspace_contains(kept));

    assert!(desktop.remove_view(kept));
    assert_eq!(
        desktop
            .special_workspaces()
            .into_iter()
            .map(|(name, _, _)| name)
            .collect::<Vec<_>>(),
        [named("notes")]
    );
}

#[test]
fn the_special_workspace_count_is_bounded() {
    let mut desktop = desktop();
    for index in 0..MAX_SPECIAL_WORKSPACES * 2 {
        let name = named(&format!("s{index}"));
        desktop.replace_special_names(std::slice::from_ref(&name));
        assert!(desktop.special_workspaces().len() <= MAX_SPECIAL_WORKSPACES);
    }
}

#[test]
fn workspace_change_hides_only_on_a_changed_host_and_preserves_members() {
    let config = sweets_config::load_source(
        std::path::Path::new("/test/special-navigation.lua"),
        b"sweets.special({ hide_on_workspace_change = true })",
    )
    .expect("special navigation config");
    for mode in [
        sweets_config::WorkspaceMode::Shared,
        sweets_config::WorkspaceMode::PerMonitor,
    ] {
        let mut desktop = desktop();
        desktop.replace_workspace_mode(mode);
        desktop.replace_workspace_count(4);
        desktop.replace_special_config(config.special());
        let name = SpecialName::default();
        let numbered = desktop.create_view(false).expect("numbered view");
        assert!(desktop.map_view(numbered));
        assert!(desktop.toggle_special_workspace(&name));
        let member = desktop.create_view(false).expect("special view");
        assert!(desktop.map_view(member));
        let current = desktop.workspace_on_output("left").expect("host workspace");
        assert!(!desktop.switch_workspace(current));
        assert!(desktop.special_workspace_visible());
        assert!(
            !desktop
                .switch_workspace(super::super::WorkspaceId::from_number(5).expect("workspace"))
        );
        assert!(desktop.special_workspace_visible());
        assert!(desktop.select_output_at((900.0, 100.0)));
        assert!(
            desktop.switch_workspace(super::super::WorkspaceId::from_number(3).expect("workspace"))
        );
        assert!(desktop.special_workspace_visible());
        assert!(desktop.select_output_at((100.0, 100.0)));
        assert!(!desktop.swap_workspace_with_adjacent_output(Direction::Right));
        assert!(desktop.special_workspace_visible());
        let target = desktop
            .relative_workspace(super::super::CycleDirection::Next, true, false)
            .expect("next workspace");
        assert!(desktop.switch_workspace(target));
        assert!(!desktop.special_workspace_visible());
        assert!(desktop.toggle_special_workspace(&name));
        assert!(desktop.is_visible(member));
        assert_eq!(desktop.focused(), Some(member));
        assert_eq!(desktop.special_workspaces()[0].2, vec![member]);
    }
}

#[test]
fn visible_special_workspace_does_not_block_another_output() {
    let mut desktop = desktop();
    let left = desktop.create_view(false).expect("left view");
    assert!(desktop.map_view(left));
    assert!(desktop.select_output_at((900.0, 100.0)));
    let right = desktop.create_view(false).expect("right view");
    assert!(desktop.map_view(right));
    assert!(desktop.select_output_at((100.0, 100.0)));
    assert!(desktop.toggle_special_workspace(&SpecialName::default()));
    let special = desktop.create_view(false).expect("special view");
    assert!(desktop.map_view(special));

    assert!(desktop.select_output_at((900.0, 100.0)));
    assert!(desktop.special_workspace_visible());
    assert!(!desktop.special_workspace_active());
    assert_eq!(desktop.special_workspace_output_name(), Some("left"));
    assert_eq!(desktop.focused(), Some(right));
    assert!(desktop.is_visible(special));
    assert!(desktop.is_visible(right));

    let opened = desktop.create_view(false).expect("new right view");
    assert!(desktop.map_view(opened));
    assert!(!desktop.special_workspace_contains(opened));
    assert_eq!(desktop.output_name_for_view(opened), Some("right"));

    assert!(desktop.select_output_at((100.0, 100.0)));
    assert!(desktop.special_workspace_active());
    assert_eq!(desktop.focused(), Some(special));
}
