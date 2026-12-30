use crate::{
    desktop::{DesktopState, OutputDescriptor, ViewId, WorkspaceId},
    layout::LayoutRect,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use sweets_config::{OpeningPolicy, ScratchpadAction as Action, ScratchpadName, ViewIdentity};

fn setup() -> (DesktopState, sweets_config::Config, ScratchpadName) {
    let config = sweets_config::load_source(
        Path::new("/test/scratchpad.lua"),
        br#"
        sweets.scratchpad("terminal", {command={"foot"}, match={app_id="scratch-terminal"}})
    "#,
    )
    .expect("valid tool definition");
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 800)),
    )]);
    desktop.replace_scratchpads(config.scratchpads());
    (
        desktop,
        config,
        ScratchpadName::parse("terminal").expect("valid name"),
    )
}

fn claim(desktop: &mut DesktopState) -> ViewId {
    let root = desktop.create_view(false).expect("view ID");
    assert!(desktop.claim_scratchpad(
        root,
        &ViewIdentity::xdg(Some("scratch-terminal".into()), None, false, false),
        &OpeningPolicy::default(),
        None
    ));
    root
}

fn attach(desktop: &mut DesktopState) -> ViewId {
    let root = claim(desktop);
    desktop.prepare_scratchpad_map(root);
    desktop.map_view_with_focus(root, desktop.auto_focus_on_map(root));
    root
}

#[test]
fn named_tool_reserves_startup_and_retains_window_through_visibility_and_release() {
    let (mut desktop, _, name) = setup();
    let ordinary = desktop.create_view(false).expect("ordinary view");
    desktop.map_view(ordinary);
    let now = Instant::now();
    let launch = desktop
        .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
        .launch;
    assert!(launch.is_some());
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .launch
            .is_none()
    );
    let root = attach(&mut desktop);
    assert!(desktop.is_visible(root));
    assert_eq!(desktop.focused(), Some(root));
    assert!(desktop.is_visible(ordinary));
    let new = desktop.create_view(false).expect("new ordinary view");
    assert!(!desktop.is_scratchpad(new));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Toggle, now, Duration::ZERO)
            .changed
    );
    assert!(!desktop.is_visible(root));
    assert!(desktop.is_mapped(root));
    assert!(!desktop.is_minimized(root));
    assert_eq!(desktop.focused(), Some(ordinary));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .changed
    );
    assert!(
        desktop
            .request_scratchpad(&name, Action::Release, now, Duration::ZERO)
            .changed
    );
    assert!(!desktop.is_scratchpad(root));
    assert!(desktop.is_visible(root) && desktop.is_floating(root));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .launch
            .is_some()
    );
}

#[test]
fn pending_toggle_failure_expiry_and_context_changes_never_reuse_old_authority() {
    let (mut desktop, _, name) = setup();
    let now = Instant::now();
    let launch = desktop
        .request_scratchpad(&name, Action::Show, now, Duration::from_secs(1))
        .launch
        .expect("launch");
    assert!(desktop.scratchpad_launches_need_expiry(now + Duration::from_secs(2)));
    desktop.expire_scratchpad_launches(now + Duration::from_secs(2));
    assert!(!desktop.scratchpad_launches_need_expiry(now + Duration::from_secs(2)));
    let next = desktop
        .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
        .launch
        .expect("retry");
    desktop.fail_scratchpad_launch(&name, launch.generation);
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .launch
            .is_none()
    );
    desktop.fail_scratchpad_launch(&name, next.generation);
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .launch
            .is_some()
    );
    desktop.switch_workspace(WorkspaceId::from_number(2).expect("workspace"));
    let root = attach(&mut desktop);
    assert!(!desktop.is_visible(root));
    assert_ne!(desktop.focused(), Some(root));
}

#[test]
fn renewed_summon_rehosts_first_map_and_remembers_opening_placement() {
    let (mut desktop, _, name) = setup();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("test", LayoutRect::new((0, 0), (1000, 800))),
        OutputDescriptor::test("right", LayoutRect::new((1000, 120), (1200, 900))),
    ]);
    let now = Instant::now();
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .launch
            .is_some()
    );
    let root = claim(&mut desktop);
    let initial = desktop
        .view(root)
        .and_then(|view| view.floating_geometry)
        .expect("opening geometry");

    assert!(desktop.focus_output_named("right"));
    let renewal = desktop.request_scratchpad(&name, Action::Show, now, Duration::ZERO);
    assert!(renewal.changed && renewal.launch.is_none());
    desktop.prepare_scratchpad_map(root);
    desktop.map_view_with_focus(root, desktop.auto_focus_on_map(root));
    assert_eq!(desktop.focused(), Some(root));
    assert_eq!(
        desktop.target(root),
        Some(LayoutRect::new(
            (initial.location.0 + 1000, initial.location.1 + 120),
            initial.size
        ))
    );

    assert!(desktop.focus_output_named("test"));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .changed
    );
    assert_eq!(desktop.target(root), Some(initial));
}

#[test]
fn accepted_removal_preserves_a_recoverable_retired_tool_and_cancels_launch_claims() {
    let (mut desktop, config, name) = setup();
    let now = Instant::now();
    desktop.request_scratchpad(&name, Action::Show, now, Duration::from_secs(10));
    let root = attach(&mut desktop);
    desktop.replace_scratchpads(&[]);
    assert!(desktop.is_mapped(root) && !desktop.is_visible(root));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .changed
    );
    assert!(
        desktop
            .request_scratchpad(&name, Action::Release, now, Duration::ZERO)
            .changed
    );
    assert!(
        !desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .changed
    );
    desktop.replace_scratchpads(config.scratchpads());
    desktop.request_scratchpad(&name, Action::Show, now, Duration::from_secs(10));
    desktop.replace_scratchpads(&[]);
    let late = desktop.create_view(false).expect("late view");
    assert!(!desktop.claim_scratchpad(
        late,
        &ViewIdentity::xdg(Some("scratch-terminal".into()), None, false, false),
        &OpeningPolicy::default(),
        None
    ));
}

#[test]
fn withdrawal_retires_membership_and_stale_process_failure_cannot_detach_a_root() {
    let (mut desktop, _, name) = setup();
    let now = Instant::now();
    let launch = desktop
        .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
        .launch
        .expect("launch");
    let root = attach(&mut desktop);
    desktop.fail_scratchpad_launch(&name, launch.generation);
    assert!(desktop.is_scratchpad(root));
    assert!(desktop.unmap_view(root));
    assert!(!desktop.is_scratchpad(root));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .launch
            .is_some()
    );
    assert!(!desktop.is_minimized(root));
}

#[test]
fn outputless_withdrawal_releases_surviving_children_without_revealing_them() {
    let (mut desktop, _, name) = setup();
    let host = WorkspaceId::shared(2);
    assert!(desktop.switch_workspace(host));
    let root = attach(&mut desktop);
    let workspace = desktop.workspace_for_view(root).expect("root membership");
    let child = desktop
        .create_view_on_workspace_ref(true, workspace)
        .expect("child");
    desktop.set_view_parent(child, Some(root));
    desktop.map_view_with_focus(child, false);
    desktop.sync_outputs(Vec::new());
    assert!(desktop.unmap_view(root));
    assert!(!desktop.is_scratchpad(root) && !desktop.is_scratchpad(child));
    assert!(desktop.is_minimized(child));
    assert_eq!(desktop.workspace_for_view(child), Some(host.into()));
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 800)),
    )]);
    assert_eq!(desktop.restore_last_minimized(), Some(child));
    assert!(desktop.is_visible(child));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10))
            .launch
            .is_some()
    );
}

#[test]
fn hidden_scratchpad_release_uses_an_enabled_workspace_after_shrink() {
    for remove_root in [true, false] {
        for outputless in [false, true] {
            let (mut desktop, _, name) = setup();
            let host = WorkspaceId::shared(5);
            assert!(desktop.switch_workspace(host));
            let root = attach(&mut desktop);
            let workspace = desktop.workspace_for_view(root).expect("tool workspace");
            let child = desktop
                .create_view_on_workspace_ref(true, workspace)
                .expect("child");
            assert!(desktop.set_view_parent(child, Some(root)));
            assert!(desktop.map_view_with_focus(child, false));
            desktop.request_scratchpad(&name, Action::Hide, Instant::now(), Duration::ZERO);
            assert!(desktop.replace_workspace_count(3));
            if outputless {
                desktop.sync_outputs(Vec::new());
            }

            if remove_root {
                assert!(desktop.remove_view(root));
            } else {
                assert!(desktop.set_view_parent(child, None));
                assert!(desktop.is_scratchpad(root));
            }

            let target = WorkspaceId::shared(if outputless { 1 } else { 3 });
            assert_eq!(desktop.workspace_for_view(child), Some(target.into()));
            assert!(desktop.is_minimized(child) && desktop.is_floating(child));
            assert!(!desktop.is_visible(child));
        }
    }
}

#[test]
fn a_workspace_round_trip_in_one_turn_cannot_revive_a_pending_summon() {
    let (mut desktop, _, name) = setup();
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    assert!(desktop.switch_workspace(WorkspaceId::from_number(2).expect("workspace")));
    assert!(desktop.switch_workspace(WorkspaceId::from_number(1).expect("workspace")));
    let root = attach(&mut desktop);
    assert!(!desktop.is_visible(root));
    assert_ne!(desktop.focused(), Some(root));
}

#[test]
fn an_output_round_trip_in_one_turn_cannot_revive_a_pending_summon() {
    let (mut desktop, _, name) = setup();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("test", LayoutRect::new((0, 0), (1000, 800))),
        OutputDescriptor::test("other", LayoutRect::new((1000, 0), (1000, 800))),
    ]);
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    assert!(desktop.select_output_named("other"));
    assert!(desktop.select_output_named("test"));
    let root = attach(&mut desktop);
    assert!(!desktop.is_visible(root));
    assert_ne!(desktop.focused(), Some(root));
}

#[test]
fn family_focus_dismissal_ignores_children_and_reload_until_a_real_focus_departure() {
    let (mut desktop, _, name) = setup();
    let base = desktop.create_view(false).expect("base");
    desktop.map_view(base);
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    let root = attach(&mut desktop);
    let workspace = desktop.workspace_for_view(root).expect("collection");
    let child = desktop
        .create_view_on_workspace_ref(true, workspace)
        .expect("child");
    desktop.set_view_parent(child, Some(root));
    desktop.map_view(child);
    let config = sweets_config::load_source(Path::new("/focus.lua"), br#"
      sweets.scratchpad("terminal", {command={"foot"},match={app_id="scratch-terminal"},hide_on_focus_loss=true})
    "#).expect("focus loss config");
    desktop.scratchpads_losing_keyboard_focus(child);
    desktop.replace_scratchpads(config.scratchpads());
    assert!(desktop.is_visible(root));
    assert!(desktop.scratchpads_losing_keyboard_focus(root).is_empty());
    assert_eq!(
        desktop.scratchpads_losing_keyboard_focus(base),
        vec![name.clone()]
    );
    desktop.request_scratchpad(&name, Action::Hide, Instant::now(), Duration::ZERO);
    assert!(!desktop.is_visible(root) && !desktop.is_visible(child));
    assert!(desktop.is_mapped(child) && !desktop.is_minimized(child));
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::ZERO);
    desktop.focus(child);
    desktop.focus(base);
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::ZERO);
    assert_eq!(desktop.focused(), Some(child));
}

#[test]
fn output_moves_keep_membership_and_restore_each_outputs_edited_geometry() {
    let (mut desktop, _, name) = setup();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("test", LayoutRect::new((0, 0), (1000, 800))),
        OutputDescriptor::test("right", LayoutRect::new((1000, 0), (1200, 900))),
    ]);
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    let root = attach(&mut desktop);
    let first = LayoutRect::new((100, 80), (600, 300));
    desktop.set_floating(root, Some(first));
    assert_eq!(desktop.move_view_to_output_name(root, "right"), Some(true));
    assert!(desktop.is_scratchpad(root));
    let second = LayoutRect::new((1250, 100), (700, 450));
    desktop.set_floating(root, Some(second));
    assert_eq!(desktop.move_view_to_output_name(root, "test"), Some(true));
    assert_eq!(desktop.target(root), Some(first));
    assert_eq!(desktop.move_view_to_output_name(root, "right"), Some(true));
    assert_eq!(desktop.target(root), Some(second));
    desktop.focus(root);
    assert!(desktop.set_fullscreen(root, None, true));
    desktop.request_scratchpad(&name, Action::Hide, Instant::now(), Duration::ZERO);
    assert!(!desktop.is_fullscreen(root));
    // A late fullscreen buffer cannot replace the hidden floating placement.
    assert!(!desktop.sync_floating_committed_size(root, (1200, 900)));
    desktop.focus_output_named("test");
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::ZERO);
    assert_eq!(desktop.target(root), Some(first));
}

#[test]
fn covering_tool_keeps_dialog_visible_and_hiding_leaves_an_unrelated_cover_unchanged() {
    let (mut desktop, _, name) = setup();
    let base = desktop.create_view(false).expect("base");
    desktop.map_view(base);
    desktop.set_fullscreen(base, None, true);
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    let root = attach(&mut desktop);
    assert!(desktop.is_fullscreen(base) && desktop.is_visible(root));
    desktop.set_fullscreen(root, None, true);
    assert!(!desktop.is_visible(base));
    let workspace = desktop.workspace_for_view(root).expect("collection");
    let child = desktop
        .create_view_on_workspace_ref(true, workspace)
        .expect("child");
    desktop.set_view_parent(child, Some(root));
    desktop.map_view(child);
    assert!(desktop.is_visible(child));
    assert!(desktop.focus(child));
    let stack = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
    assert!(stack.iter().position(|id| *id == child) < stack.iter().position(|id| *id == root));
    desktop.set_minimized(child, true);
    assert!(!desktop.is_visible(root) && !desktop.is_minimized(child));
    assert!(!desktop.is_fullscreen(root) && desktop.is_fullscreen(base));
    assert!(desktop.is_visible(base));
}

#[test]
fn named_families_and_ordinary_floats_share_raise_order_and_lowering() {
    let (mut desktop, _, terminal) = setup();
    let config = sweets_config::load_source(
        Path::new("/two.lua"),
        br#"
      sweets.scratchpad("terminal", {command={"foot"},match={app_id="scratch-terminal"}})
      sweets.scratchpad("notes", {command={"foot"},match={app_id="scratch-notes"}})
    "#,
    )
    .expect("two tools");
    desktop.replace_scratchpads(config.scratchpads());
    desktop.request_scratchpad(
        &terminal,
        Action::Show,
        Instant::now(),
        Duration::from_secs(10),
    );
    let first = attach(&mut desktop);
    let notes = ScratchpadName::parse("notes").expect("name");
    desktop.request_scratchpad(
        &notes,
        Action::Show,
        Instant::now(),
        Duration::from_secs(10),
    );
    let second = desktop.create_view(false).expect("second");
    assert!(desktop.claim_scratchpad(
        second,
        &ViewIdentity::xdg(Some("scratch-notes".into()), None, false, false),
        &OpeningPolicy::default(),
        None
    ));
    desktop.prepare_scratchpad_map(second);
    desktop.map_view(second);
    assert_eq!(desktop.stacking_top_to_bottom().next(), Some(second));
    desktop.focus(first);
    assert_eq!(desktop.stacking_top_to_bottom().next(), Some(first));
    let ordinary = desktop.create_view(true).expect("ordinary float");
    desktop.map_view(ordinary);
    assert_eq!(desktop.stacking_top_to_bottom().next(), Some(ordinary));
    desktop.focus(second);
    assert_eq!(desktop.stacking_top_to_bottom().next(), Some(second));
    let proposal = desktop
        .plan_floating_stack_move(crate::desktop::FloatingStackDirection::Lower)
        .expect("lower is admitted")
        .expect("other peers");
    desktop.apply_floating_stack_move(proposal);
    assert_eq!(desktop.stacking_top_to_bottom().next(), Some(ordinary));
    assert!(desktop.is_scratchpad(first) && desktop.is_scratchpad(second));
}

#[test]
fn child_reparenting_and_unparenting_preserve_the_independent_root() {
    let (mut desktop, _, name) = setup();
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    let root = attach(&mut desktop);
    let ordinary = desktop.create_view(true).expect("ordinary parent");
    desktop.map_view(ordinary);
    let workspace = desktop.workspace_for_view(root).expect("tool workspace");
    let child = desktop
        .create_view_on_workspace_ref(true, workspace)
        .expect("child");
    desktop.set_view_parent(child, Some(root));
    desktop.map_view(child);
    desktop.set_fullscreen(child, None, true);
    desktop.set_view_parent(child, Some(ordinary));
    assert!(desktop.set_dialog_parent(child, ordinary));
    assert!(!desktop.is_scratchpad(child) && !desktop.is_fullscreen(child));
    assert!(desktop.is_scratchpad(root) && desktop.is_visible(root));
    desktop.set_view_parent(child, Some(root));
    desktop.set_dialog_parent(child, root);
    desktop.request_scratchpad(&name, Action::Hide, Instant::now(), Duration::ZERO);
    desktop.set_view_parent(child, None);
    assert!(!desktop.is_scratchpad(child) && desktop.is_minimized(child));
    assert!(desktop.is_scratchpad(root) && !desktop.is_visible(root));
}

#[test]
fn late_root_claim_adopts_only_actual_descendants_already_mapped() {
    let (mut desktop, _, name) = setup();
    let root = desktop.create_view(false).expect("pending root");
    let child = desktop.create_view(true).expect("mapped child");
    let other = desktop.create_view(true).expect("unrelated");
    desktop.set_view_parent(child, Some(root));
    desktop.map_view(child);
    desktop.map_view(other);
    assert!(desktop.claim_scratchpad(
        root,
        &ViewIdentity::xdg(Some("scratch-terminal".into()), None, false, false),
        &OpeningPolicy::default(),
        None
    ));
    assert!(desktop.is_scratchpad(child) && !desktop.is_visible(child));
    assert!(!desktop.is_scratchpad(other) && desktop.is_visible(other));
    desktop.prepare_scratchpad_map(root);
    desktop.map_view_with_focus(root, false);
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::ZERO);
    assert!(desktop.is_visible(root) && desktop.is_visible(child));
}

#[test]
fn shown_family_retargets_cover_and_recovery_bounds_when_a_panel_changes_work_area() {
    let (mut desktop, _, name) = setup();
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    let root = attach(&mut desktop);
    desktop.set_floating(root, Some(LayoutRect::new((100, 20), (300, 200))));
    desktop.set_maximized(root, true);
    let area = LayoutRect::new((0, 400), (1000, 400));
    assert!(desktop.set_output_work_areas(&[("test".into(), area)]));
    assert_eq!(desktop.target(root), Some(area));
    desktop.set_maximized(root, false);
    assert_eq!(
        desktop.target(root),
        Some(LayoutRect::new((100, 232), (300, 200)))
    );
}

#[test]
fn explicit_ordinary_activation_exits_both_tool_and_numbered_covers() {
    let (mut desktop, _, name) = setup();
    let base = desktop.create_view(false).expect("base cover");
    let other = desktop.create_view(true).expect("activation target");
    desktop.map_view(base);
    desktop.map_view(other);
    desktop.set_fullscreen(base, None, true);
    desktop.request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10));
    let root = attach(&mut desktop);
    desktop.set_fullscreen(root, None, true);
    assert!(!desktop.is_visible(other));
    assert!(desktop.exit_cover_over(other));
    assert!(!desktop.is_fullscreen(root) && !desktop.is_fullscreen(base));
    assert!(desktop.focus(other));
    assert!(desktop.is_scratchpad(root) && desktop.is_visible(root));
}
