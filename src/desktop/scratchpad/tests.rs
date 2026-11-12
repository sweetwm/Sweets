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

fn attach(desktop: &mut DesktopState) -> ViewId {
    let root = desktop.create_view(false).expect("view ID");
    assert!(desktop.claim_scratchpad(
        root,
        &ViewIdentity::xdg(Some("scratch-terminal".into()), None, false, false),
        &OpeningPolicy::default(),
        None
    ));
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
    let (_, launch) = desktop.request_scratchpad(&name, Action::Show, now, Duration::from_secs(10));
    assert!(launch.is_some());
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .1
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
            .0
    );
    assert!(!desktop.is_visible(root));
    assert!(desktop.is_mapped(root));
    assert!(!desktop.is_minimized(root));
    assert_eq!(desktop.focused(), Some(ordinary));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .0
    );
    assert!(
        desktop
            .request_scratchpad(&name, Action::Release, now, Duration::ZERO)
            .0
    );
    assert!(!desktop.is_scratchpad(root));
    assert!(desktop.is_visible(root) && desktop.is_floating(root));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .1
            .is_some()
    );
}

#[test]
fn pending_toggle_failure_expiry_and_context_changes_never_reuse_old_authority() {
    let (mut desktop, _, name) = setup();
    let now = Instant::now();
    let launch = desktop
        .request_scratchpad(&name, Action::Show, now, Duration::from_secs(1))
        .1
        .expect("launch");
    desktop.expire_scratchpad_launches(now + Duration::from_secs(2));
    let next = desktop
        .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
        .1
        .expect("retry");
    desktop.fail_scratchpad_launch(&name, launch.generation);
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .1
            .is_none()
    );
    desktop.fail_scratchpad_launch(&name, next.generation);
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .1
            .is_some()
    );
    desktop.switch_workspace(WorkspaceId::from_number(2).expect("workspace"));
    let root = attach(&mut desktop);
    assert!(!desktop.is_visible(root));
    assert_ne!(desktop.focused(), Some(root));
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
            .0
    );
    assert!(
        desktop
            .request_scratchpad(&name, Action::Release, now, Duration::ZERO)
            .0
    );
    assert!(
        !desktop
            .request_scratchpad(&name, Action::Show, now, Duration::ZERO)
            .0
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
        .1
        .expect("launch");
    let root = attach(&mut desktop);
    desktop.fail_scratchpad_launch(&name, launch.generation);
    assert!(desktop.is_scratchpad(root));
    assert!(desktop.unmap_view(root));
    assert!(!desktop.is_scratchpad(root));
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, now, Duration::from_secs(10))
            .1
            .is_some()
    );
    assert!(!desktop.is_minimized(root));
}

#[test]
fn outputless_withdrawal_releases_surviving_children_without_revealing_them() {
    let (mut desktop, _, name) = setup();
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
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 800)),
    )]);
    assert!(
        desktop
            .request_scratchpad(&name, Action::Show, Instant::now(), Duration::from_secs(10))
            .1
            .is_some()
    );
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
