use std::{path::Path, time::Duration};

use super::state::OverviewTransition;
use crate::{
    animation::TransitionGeneration,
    desktop::{
        WorkspaceId,
        overview::{OverviewTile, TileProjection},
    },
    layout::LayoutRect,
};
use smithay::utils::Rectangle;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn transition(
    showing: bool,
    previous: Option<&OverviewTransition>,
    selected: usize,
) -> OverviewTransition {
    build_transition(showing, previous, selected, None)
}

fn build_transition(
    showing: bool,
    previous: Option<&OverviewTransition>,
    selected: usize,
    drive: Option<super::OverviewDrive>,
) -> OverviewTransition {
    let spec = sweets_config::load_source(
        Path::new("/test/overview.lua"),
        b"sweets.animations({ enabled = true, overview = { duration = 100, curve = {0,0,1,1} } })",
    )
    .expect("valid spec")
    .animations()
    .overview();
    let outputs = vec![
        ("A".to_owned(), LayoutRect::new((-800, 0), (800, 600))),
        ("B".to_owned(), LayoutRect::new((0, 0), (1000, 700))),
    ];
    let mut grid = Vec::new();
    for (name, bounds) in &outputs {
        for index in 0..2 {
            grid.push(OverviewTile {
                output_name: name.clone(),
                workspace: WorkspaceId::from_number(index as u8 + 1).expect("workspace"),
                selected: index == selected,
                views: Vec::new(),
                projection: TileProjection::fitted(
                    *bounds,
                    Rectangle::new((30 + index as i32 * 420, 30).into(), (380, 260).into()),
                    *bounds,
                    1.0,
                ),
            });
        }
    }
    OverviewTransition::new(
        TransitionGeneration::FIRST.next(),
        spec,
        super::OverviewIntent {
            showing,
            source_open: !showing,
            drive,
            target: None,
            source: None,
            motion: Default::default(),
            freeze_zoom: false,
        },
        grid,
        outputs,
        previous,
    )
}

#[test]
fn driven_camera_reverses_and_holds_endpoints_without_idle_pacing() {
    for showing in [true, false] {
        let mut zoom = build_transition(
            showing,
            None,
            0,
            Some(super::OverviewDrive {
                generation: TransitionGeneration::FIRST.next(),
                position: 0.0,
            }),
        );
        zoom.prepare("A", ms(0));
        zoom.accept("A");
        assert!(!zoom.paces("A"));
        for (index, position) in [0.7, 0.3, 1.0].into_iter().enumerate() {
            assert!(zoom.drive(position));
            assert!(zoom.paces("A"));
            zoom.prepare("A", ms(10 + index as u64 * 10));
            assert!(zoom.accept("A"));
            let expected = if showing { position } else { 1.0 - position };
            assert!((zoom.progress("A", false) - expected).abs() < 1e-10);
            assert!(!zoom.paces("A"));
            assert!(zoom.owns_output("A"));
            assert!(!zoom.prepare("A", ms(1000 + index as u64 * 10)));
            assert!(zoom.paces("B"));
            assert!(!zoom.completed());
        }
        zoom.prepare("B", ms(100_000));
        zoom.accept("B");
        assert!(!zoom.paces("B"));
        assert!(!zoom.completed());
    }
}

#[test]
fn driven_release_rebases_from_each_outputs_accepted_progress() {
    let mut driven = build_transition(
        true,
        None,
        0,
        Some(super::OverviewDrive {
            generation: TransitionGeneration::FIRST.next(),
            position: 0.4,
        }),
    );
    driven.prepare("A", ms(10));
    driven.accept("A");
    driven.drive(0.2);
    driven.prepare("B", ms(20));
    driven.accept("B");
    let accepted = driven.tiles(false);
    driven.drive(0.9);
    driven.prepare("A", ms(30));
    assert_ne!(driven.tiles(true), accepted);
    let mut returning = transition(false, Some(&driven), 0);
    assert_eq!(returning.tiles(false), accepted);
    returning.prepare("A", ms(30));
    returning.accept("A");
    returning.prepare("A", ms(80));
    assert!((returning.progress("A", true) - 0.2).abs() < 1e-6);
    assert!((returning.progress("B", false) - 0.2).abs() < 1e-6);
}

#[test]
fn slow_output_keeps_ownership_after_fast_output_accepts_endpoint() {
    let mut zoom = transition(true, None, 0);
    assert!(zoom.prepare("A", ms(0)));
    assert!(zoom.accept("A"));
    assert!(zoom.prepare("B", ms(40)));
    assert!((zoom.progress("B", true) - 0.4).abs() < 1e-6);
    assert_eq!(zoom.progress("B", false), 0.0);
    assert!(zoom.accept("B"));
    assert!(zoom.prepare("A", ms(100)));
    assert!(zoom.accept("A"));
    assert!(!zoom.paces("A"));
    assert!(zoom.paces("B"));
    assert!(!zoom.completed());
    assert!((zoom.progress("B", false) - 0.4).abs() < 1e-6);
    assert!(zoom.prepare("B", ms(140)));
    assert!(zoom.accept("B"));
    assert!(zoom.completed());
}

#[test]
fn reversal_uses_each_outputs_accepted_camera_instead_of_pending_scene() {
    let mut opening = transition(true, None, 0);
    opening.prepare("A", ms(0));
    opening.accept("A");
    opening.prepare("A", ms(40));
    opening.accept("A");
    opening.prepare("B", ms(20));
    opening.accept("B");
    let accepted = opening.tiles(false);
    opening.prepare("A", ms(90));
    opening.prepare("B", ms(95));
    assert_ne!(opening.tiles(true), accepted);
    let mut closing = transition(false, Some(&opening), 0);
    assert_eq!(closing.tiles(false), accepted);
    closing.prepare("A", ms(95));
    closing.accept("A");
    closing.prepare("A", ms(145));
    assert!((closing.progress("A", true) - 0.2).abs() < 1e-6);
    assert!((closing.progress("B", false) - 0.2).abs() < 1e-6);
}

#[test]
fn retargeting_changes_the_destination_without_changing_the_first_transform() {
    let mut opening = transition(true, None, 0);
    opening.prepare("A", ms(0));
    opening.accept("A");
    opening.prepare("A", ms(40));
    opening.accept("A");
    let accepted = opening.tiles(false);
    let mut closing = transition(false, Some(&opening), 1);
    let rebased = closing.tiles(false);
    assert_eq!(
        accepted.iter().map(|t| t.projection).collect::<Vec<_>>(),
        rebased.iter().map(|t| t.projection).collect::<Vec<_>>()
    );
    closing.prepare("A", ms(40));
    closing.accept("A");
    closing.prepare("A", ms(140));
    closing.accept("A");
    let destination = closing
        .tiles(false)
        .into_iter()
        .find(|t| t.output_name == "A" && t.selected)
        .expect("selected");
    assert!((destination.projection.scale - 1.0).abs() < 1e-10);
    assert_eq!(destination.projection.origin, (-800.0, 0.0).into());
}

#[test]
fn failed_preparation_never_advances_accepted_state_or_reversal_origin() {
    let mut zoom = transition(false, None, 0);
    zoom.prepare("A", ms(0));
    zoom.accept("A");
    let before = zoom.tiles(false);
    zoom.prepare("A", ms(100));
    assert_eq!(zoom.tiles(false), before);
    assert_ne!(zoom.tiles(true), before);
    let reversed = transition(true, Some(&zoom), 0);
    assert_eq!(reversed.tiles(false), before);
    assert!(!zoom.accept("unknown"));
    assert!(zoom.paces("B"));
}

#[test]
fn accepting_one_output_does_not_consume_the_other_prepared_sample() {
    let mut zoom = transition(true, None, 0);
    zoom.prepare("A", ms(0));
    zoom.accept("A");
    zoom.prepare("A", ms(40));
    zoom.prepare("B", ms(60));
    zoom.accept("A");
    assert!((zoom.progress("B", true) - 0.6).abs() < 1e-6);
    assert_eq!(zoom.progress("B", false), 0.0);
    zoom.accept("B");
    assert!((zoom.progress("B", false) - 0.6).abs() < 1e-6);
    assert!(!zoom.prepare("B", ms(59)));
    assert!(!zoom.accept("B"));
}

#[test]
fn retargeting_retains_outgoing_effects_before_blending_the_new_destination() {
    let mut opening = transition(true, None, 0);
    opening.prepare("A", ms(0));
    opening.accept("A");
    opening.prepare("A", ms(40));
    opening.accept("A");
    let first = WorkspaceId::from_number(1).expect("first");
    let second = WorkspaceId::from_number(2).expect("second");
    let outgoing = opening.effect_strength("A", first, false);
    assert!((outgoing - 0.6).abs() < 1e-6);
    let mut closing = transition(false, Some(&opening), 1);
    assert_eq!(closing.effect_strength("A", first, false), outgoing);
    assert_eq!(closing.effect_strength("A", second, false), 0.0);
    closing.prepare("A", ms(40));
    closing.accept("A");
    closing.prepare("A", ms(90));
    closing.accept("A");
    assert!((closing.effect_strength("A", first, false) - 0.3).abs() < 1e-6);
    assert!((closing.effect_strength("A", second, false) - 0.5).abs() < 1e-6);
}

fn configured_shell() -> crate::shell::ShellState {
    use crate::desktop::{OutputDescriptor, OutputIdentity};
    let config = sweets_config::load_source(
        Path::new("/test/overview-shell.lua"),
        b"sweets.animations({enabled=true,overview={duration=100,curve={0,0,1,1}}})",
    )
    .expect("config");
    let mut shell = crate::shell::ShellState::new(&config);
    shell.sync_output_topology(vec![OutputDescriptor::new(
        OutputIdentity::new("A", "", "", ""),
        "A".to_owned(),
        LayoutRect::new((0, 0), (800, 600)),
    )]);
    shell.set_overview_output_scales(vec![("A".to_owned(), 1.0)]);
    shell
}

fn shell() -> crate::shell::ShellState {
    let mut shell = configured_shell();
    assert!(shell.set_overview_open(!shell.overview_open(), None));
    assert!(shell.prepare_overview_frame("A", ms(0)));
    shell.accept_overview_frame("A");
    shell
}

#[test]
fn disabling_only_overview_settles_and_reports_a_visible_change() {
    let mut shell = shell();
    let config = sweets_config::load_source(
        Path::new("/test/disabled.lua"),
        b"sweets.animations({enabled=true,overview={enabled=false}})",
    )
    .expect("config");
    assert!(shell.replace_animations_config(config.animations()));
    assert!(shell.presentation.overview.is_none());
    assert!(shell.presentation.pending_overview.is_none());
    assert!(shell.overview_open());
}

#[test]
fn lock_discards_active_and_pending_camera_ownership() {
    let mut shell = shell();
    shell.queue_overview_transition(false);
    shell.close_overview_for_lock();
    assert!(!shell.overview_open());
    assert!(shell.presentation.overview.is_none());
    assert!(shell.presentation.pending_overview.is_none());
    assert!(!shell.overview_presented());
}

#[test]
fn a_capture_without_a_staged_change_leaves_no_rebase_intent() {
    let mut shell = shell();
    shell.capture_resize_presentation();
    assert!(shell.presentation.pending_overview.is_none());
    shell.stage_resize_transaction();
    assert!(shell.presentation.pending_overview.is_none());
    assert!(shell.presentation.overview.is_some());
}

#[test]
fn coalesced_toggles_keep_the_presented_source_before_any_camera_handoff() {
    for source_open in [false, true] {
        let mut shell = configured_shell();
        shell.desktop.set_overview_open(source_open);
        shell.capture_resize_presentation();
        shell.desktop.set_overview_open(!source_open);
        shell.queue_overview_transition(!source_open);
        shell.desktop.set_overview_open(source_open);
        shell.queue_overview_transition(source_open);
        shell.handoff_overview_transition();
        assert!(
            shell.presentation.overview.is_none(),
            "coalescing invented an unpresented source endpoint"
        );
        assert!(shell.presentation.pending_overview.is_none());
        assert_eq!(shell.overview_open(), source_open);
    }
}

#[test]
fn direct_viewport_input_preserves_an_interrupted_zoom() {
    let generation = TransitionGeneration::FIRST.next();
    let mut opening = build_transition(
        true,
        None,
        0,
        Some(super::OverviewDrive {
            generation,
            position: 0.4,
        }),
    );
    for output in ["A", "B"] {
        opening.prepare(output, ms(0));
        opening.accept(output);
    }
    let config = sweets_config::load_source(
        Path::new("/overview.lua"),
        b"sweets.animations({enabled=true,overview={duration=100,curve={0,0,1,1}}})",
    )
    .expect("config");
    let mut grid = opening.grid.clone();
    for tile in grid.iter_mut().filter(|tile| tile.output_name == "A") {
        tile.projection.origin.y -= 100.0;
        tile.projection.tile.loc.y -= 100;
    }
    let mut viewport = OverviewTransition::new(
        generation.next(),
        config.animations().overview(),
        super::OverviewIntent {
            showing: true,
            source_open: true,
            drive: None,
            target: None,
            source: None,
            motion: super::OverviewMotion::Viewport { direct: true },
            freeze_zoom: false,
        },
        grid,
        vec![
            ("A".to_owned(), LayoutRect::new((-800, 0), (800, 600))),
            ("B".to_owned(), LayoutRect::new((0, 0), (1000, 700))),
        ],
        Some(&opening),
    );
    assert!(viewport.prepare("A", ms(10)));
    assert!(
        (viewport.progress("A", true) - 0.4).abs() < 1e-9,
        "finger travel completed the zoom"
    );
    viewport.accept("A");
    assert!(viewport.paces("A"));
    viewport.prepare("A", ms(110));
    viewport.accept("A");
    assert_eq!(viewport.progress("A", false), 1.0);
    assert!(!viewport.paces("A"));
}

#[test]
fn camera_adds_only_shown_members_even_when_their_workspace_is_hidden() {
    for showing in [true, false] {
        let mut shell = crate::shell::ShellState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 700));
        shell
            .desktop
            .sync_outputs(vec![crate::desktop::OutputDescriptor::new(
                crate::desktop::OutputIdentity::new("only", "", "", ""),
                "only".to_owned(),
                bounds,
            )]);
        shell.set_overview_output_scales(vec![("only".to_owned(), 1.0)]);
        let first = shell.desktop.create_view(false).expect("workspace");
        assert!(shell.desktop.map_view(first));
        assert!(shell.desktop.group_toggle());
        let mut members = vec![first];
        for _ in 0..2 {
            let member = shell.desktop.create_view(false).expect("workspace");
            let group = shell
                .desktop
                .resolve_opening_group(member, Default::default());
            assert!(group.is_some());
            shell.desktop.stage_opening_group(member, group);
            assert!(shell.desktop.map_view(member));
            members.push(member);
        }
        let minimized = shell.desktop.create_view(false).expect("workspace");
        assert!(shell.desktop.map_view(minimized));
        assert!(shell.desktop.set_minimized(minimized, true));
        let shown = shell.desktop.group_shown(first).expect("shown tab");
        assert!(
            shell
                .desktop
                .switch_workspace(WorkspaceId::from_number(2).expect("two"))
        );
        let peer = shell.desktop.create_view(false).expect("workspace");
        assert!(shell.desktop.map_view(peer));
        assert!(
            shell
                .desktop
                .switch_workspace(WorkspaceId::from_number(1).expect("one"))
        );
        shell.desktop.set_overview_open(true);
        let grid = shell.overview_grid();
        let spec = sweets_config::Config::default().animations().overview();
        shell.presentation.overview = Some(OverviewTransition::new(
            TransitionGeneration::FIRST.next(),
            spec,
            super::OverviewIntent {
                showing,
                source_open: !showing,
                drive: None,
                target: None,
                source: None,
                motion: Default::default(),
                freeze_zoom: false,
            },
            grid,
            vec![("only".to_owned(), bounds)],
            None,
        ));
        shell.desktop.set_overview_open(showing);
        let order = shell.visual_presentation_order();
        assert!(order.contains(&shown));
        assert!(
            order.contains(&peer),
            "closing must retain the other workspace"
        );
        assert!(members.iter().all(|id| *id == shown || !order.contains(id)));
        assert!(!order.contains(&minimized));
    }
}
