use smithay::utils::Point;

use super::grid;
use crate::{
    desktop::{DesktopState, OutputDescriptor},
    layout::LayoutRect,
};

#[test]
fn grid_is_bounded_disjoint_and_invertible_at_fractional_scale() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for count in 1..=10 {
            let bounds = LayoutRect::new((1920, 30), (2560, 1440));
            let area = LayoutRect::new((1920, 70), (2560, 1400));
            let sources = vec![LayoutRect::new((0, 0), (1920, 1080)); count];
            let tiles = grid(
                area,
                bounds,
                scale,
                &sources,
                sweets_config::OverviewConfig::default(),
            );
            assert_eq!(tiles.len(), count);
            for (index, projection) in tiles.iter().enumerate() {
                assert!(projection.scale <= 0.5);
                let tile = projection.tile_logical(bounds);
                assert!(tile.loc.x >= 1920.0 && tile.loc.y >= 70.0 - 0.5 / scale);
                assert!(tile.loc.x + tile.size.w <= 4480.0 + 0.5 / scale);
                assert!(tile.loc.y + tile.size.h <= 1470.0 + 0.5 / scale);
                for other in tiles.iter().skip(index + 1) {
                    assert!(!projection.tile.overlaps(other.tile));
                }
                let point = Point::from((1234.25, 767.75));
                let restored = projection.inverse(projection.forward(point));
                assert!((restored.x - point.x).abs() < 0.000001);
                assert!((restored.y - point.y).abs() < 0.000001);
            }
        }
    }
}

#[test]
fn held_projection_keeps_its_physical_picture_after_scale_and_origin_changes() {
    let bounds = LayoutRect::new((1280, 0), (1280, 720));
    let original = grid(
        bounds,
        bounds,
        1.0,
        &[LayoutRect::new((1280, 0), (640, 360)); 3],
        sweets_config::OverviewConfig::default(),
    )[0];
    let changed_bounds = LayoutRect::new((0, 120), (853, 480));
    let changed = original.reanchored(changed_bounds, 1.5);
    let point = Point::from((1500.0, 200.0));
    let before = (original.forward(point) - Point::from(bounds.location).to_f64())
        .upscale(original.output_scale);
    let after = (changed.forward(point) - Point::from(changed_bounds.location).to_f64())
        .upscale(changed.output_scale);
    assert!((before.x - after.x).abs() < 0.000001 && (before.y - after.y).abs() < 0.000001);
}

#[test]
fn projected_callback_visibility_matches_the_source_viewport_clip() {
    let bounds = LayoutRect::new((0, 0), (1280, 720));
    let projection = grid(
        bounds,
        bounds,
        1.5,
        &[bounds],
        sweets_config::OverviewConfig::default(),
    )[0];
    let outside = smithay::utils::Rectangle::new((1290, 300).into(), (100, 100).into());
    let visible = projection.visibility(outside);
    assert_eq!(visible.size.w, 0);
    assert_eq!(visible.size.h, 0);
    let partial = smithay::utils::Rectangle::new((1200, 640).into(), (160, 160).into());
    assert_eq!(projection.visibility(partial).size, (40, 40).into());
}

#[test]
fn blank_tile_margins_do_not_hit_the_source_workspace() {
    let bounds = LayoutRect::new((0, 0), (1280, 720));
    let projection = grid(
        bounds,
        bounds,
        1.0,
        &[LayoutRect::new((0, 0), (640, 360))],
        sweets_config::OverviewConfig::default(),
    )[0];
    let margin = Point::from((350.0, 300.0));
    assert!(projection.tile_logical(bounds).contains(margin));
    assert!(projection.inverse_visible(margin).is_none());
    assert_eq!(
        projection.inverse_visible(Point::from((640.0, 360.0))),
        Some(Point::from((320.0, 180.0)))
    );
}

#[test]
fn overview_widens_visibility_without_retiling_or_changing_selection() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (1280, 720))),
        OutputDescriptor::test("right", LayoutRect::new((1280, 0), (1280, 720))),
    ]);
    let view = desktop.create_view(false).expect("an output is available");
    assert!(desktop.map_view(view));
    let workspace = desktop
        .workspace_for_view(view)
        .expect("mapped view has workspace");
    let selected = desktop.selected_workspace_id();
    let target = desktop.target(view);
    assert!(desktop.set_overview_open(true));
    assert_eq!(desktop.selected_workspace_id(), selected);
    assert_eq!(desktop.target(view), target);
    let tiles = desktop.overview_tiles("left", 1.0, sweets_config::OverviewConfig::default());
    assert!(
        tiles
            .iter()
            .any(|tile| Some(tile.workspace) == workspace.numbered())
    );
    assert!(desktop.is_visible(view));
}

#[test]
fn hidden_workspaces_keep_geometry_and_belong_to_exactly_one_output() {
    for mode in [
        sweets_config::WorkspaceMode::Shared,
        sweets_config::WorkspaceMode::PerMonitor,
    ] {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (1280, 720))),
            OutputDescriptor::test("right", LayoutRect::new((1280, 0), (1920, 1080))),
        ]);
        desktop.replace_workspace_mode(mode);
        desktop.select_output_named("right");
        let view = desktop.create_view(false).expect("an output is available");
        desktop.map_view(view);
        let workspace = desktop.workspace_for_view(view).expect("mapped workspace");
        let bounds = desktop.target(view);
        desktop.switch_workspace(super::super::WorkspaceId::from_number(3).expect("workspace 3"));
        assert!(!desktop.is_visible(view));
        desktop.select_output_named("left");
        desktop.set_overview_open(true);
        assert!(desktop.is_visible(view));
        assert_eq!(desktop.target(view), bounds);
        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        let left = desktop.overview_tiles("left", 1.0, sweets_config::OverviewConfig::default());
        let right = desktop.overview_tiles("right", 1.5, sweets_config::OverviewConfig::default());
        assert!(
            !left
                .iter()
                .any(|tile| Some(tile.workspace) == workspace.numbered())
        );
        assert!(
            right
                .iter()
                .any(|tile| Some(tile.workspace) == workspace.numbered())
        );
        let empty = super::super::WorkspaceId::from_number(10).expect("workspace 10");
        assert!(
            left.iter()
                .any(|tile| tile.workspace.number() == empty.number())
        );
        assert!(
            right
                .iter()
                .any(|tile| tile.workspace.number() == empty.number())
        );
        desktop.set_overview_open(false);
        assert!(!desktop.is_visible(view));
    }
}

#[test]
fn unowned_populated_workspace_is_drawn_once_and_empty_home_is_released() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (1280, 720))),
        OutputDescriptor::test("right", LayoutRect::new((1280, 0), (1280, 720))),
    ]);
    desktop.select_output_named("left");
    let view = desktop.create_view(false).expect("output is available");
    desktop.map_view(view);
    let workspace = desktop.workspace_for_view(view).expect("mapped workspace");
    desktop.switch_workspace(super::super::WorkspaceId::from_number(3).expect("workspace 3"));
    desktop
        .workspace_mut(workspace)
        .expect("workspace exists")
        .home_output = None;
    desktop.select_output_named("right");
    desktop.set_overview_open(true);
    let tiles = |desktop: &DesktopState, output| {
        desktop.overview_tiles(output, 1.0, sweets_config::OverviewConfig::default())
    };
    assert!(
        !tiles(&desktop, "left")
            .iter()
            .any(|tile| tile.views.contains(&view))
    );
    assert!(
        tiles(&desktop, "right")
            .iter()
            .any(|tile| tile.views.contains(&view))
    );
    desktop.remove_view(view);
    assert!(
        tiles(&desktop, "left")
            .iter()
            .any(|tile| Some(tile.workspace) == workspace.numbered())
    );
    assert!(
        tiles(&desktop, "right")
            .iter()
            .any(|tile| Some(tile.workspace) == workspace.numbered())
    );
}

#[test]
fn reused_empty_workspace_projects_a_drop_in_its_new_output_coordinates() {
    use crate::desktop::{TiledMoveAnchor, WorkspaceId};

    for style in ["grid", "scrolling"] {
        let config = sweets_config::load_source(
            std::path::Path::new("overview.lua"),
            format!("sweets.overview({{ style = '{style}', empty = 'one' }})").as_bytes(),
        )
        .expect("valid config")
        .overview();
        let left = LayoutRect::new((0, 0), (1280, 720));
        let right = LayoutRect::new((1280, 0), (1920, 1080));
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", left),
            OutputDescriptor::test("right", right),
        ]);
        desktop.replace_workspace_mode(sweets_config::WorkspaceMode::Shared);
        let spare = WorkspaceId::from_number(3).expect("workspace 3");
        desktop.select_output_named("right");
        desktop.switch_workspace(spare);
        desktop.switch_workspace(WorkspaceId::from_number(2).expect("workspace 2"));
        desktop.select_output_named("left");
        let view = desktop.create_view(false).expect("output available");
        desktop.map_view(view);
        desktop.set_overview_open(true);
        let grab = desktop
            .begin_tiled_move(view, TiledMoveAnchor::Preserve)
            .expect("tiled move");
        let point = desktop
            .projected_move_point("left", spare, (2240.0, 540.0))
            .expect("projected destination");
        desktop.finish_tiled_move(&grab, point, None).expect("drop");
        let tile = desktop
            .overview_tiles("left", 1.0, config)
            .into_iter()
            .find(|tile| tile.views.contains(&view))
            .expect("destination tile");
        let target = desktop.target(view).expect("dropped target");
        let visible = tile.projection.visibility(smithay::utils::Rectangle::new(
            target.location.into(),
            target.size.into(),
        ));
        assert!(
            visible.size.w > 0 && visible.size.h > 0,
            "{style}: {tile:?}"
        );
        assert_eq!(tile.projection.source, left);
    }
}

#[test]
fn one_empty_tile_respects_output_ownership_and_selected_empty_priority() {
    let config = sweets_config::load_source(
        std::path::Path::new("overview.lua"),
        b"sweets.overview({ empty = 'one' })",
    )
    .expect("valid config")
    .overview();
    for mode in [
        sweets_config::WorkspaceMode::Shared,
        sweets_config::WorkspaceMode::PerMonitor,
    ] {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (1280, 720))),
            OutputDescriptor::test("right", LayoutRect::new((1280, 0), (1280, 720))),
        ]);
        desktop.replace_workspace_mode(mode);
        desktop.replace_workspace_count(5);
        desktop.select_output_named("left");
        let first = desktop.create_view(false).expect("output available");
        desktop.map_view(first);
        desktop.select_output_named("right");
        let peer = desktop.create_view(false).expect("output available");
        desktop.map_view(peer);
        desktop.select_output_named("left");
        desktop.set_overview_open(true);
        let numbers = |desktop: &DesktopState, output| {
            desktop
                .overview_tiles(output, 1.5, config)
                .into_iter()
                .map(|tile| tile.workspace.number())
                .collect::<Vec<_>>()
        };
        let spare = if mode == sweets_config::WorkspaceMode::Shared {
            3
        } else {
            2
        };
        assert_eq!(numbers(&desktop, "left"), [1, spare]);
        assert_eq!(
            numbers(&desktop, "right"),
            [
                if mode == sweets_config::WorkspaceMode::Shared {
                    2
                } else {
                    1
                },
                spare
            ]
        );
        assert!(
            desktop.move_view_to_workspace(
                first,
                desktop
                    .resolve_view_workspace_move(
                        first,
                        super::super::WorkspaceId::from_number(spare).expect("spare workspace"),
                        None
                    )
                    .expect("destination"),
            )
        );
        assert_eq!(numbers(&desktop, "left"), [1, spare]);
        let fill = desktop
            .create_view(false)
            .expect("selected empty output available");
        desktop.map_view(fill);
        assert_eq!(numbers(&desktop, "left"), [1, spare, spare + 1]);
        desktop.switch_workspace(super::super::WorkspaceId::from_number(5).expect("workspace 5"));
        assert_eq!(numbers(&desktop, "left"), [1, spare, 5]);
        assert!(desktop.is_visible(first));
        assert!(desktop.is_visible(peer));
    }
}

#[test]
fn connected_pin_excludes_peer_tiles_and_projected_drops() {
    let config = sweets_config::load_source(
        std::path::Path::new("overview.lua"),
        br#"
            sweets.overview({ empty = "one" })
            sweets.workspace(2, { monitor = "left" })
        "#,
    )
    .expect("valid config");
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", LayoutRect::new((0, 0), (1280, 720))),
        OutputDescriptor::test("right", LayoutRect::new((1280, 0), (1280, 720))),
    ]);
    desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor);
    desktop.select_output_named("right");
    desktop.switch_workspace(super::super::WorkspaceId::from_number(1).expect("workspace 1"));
    let view = desktop.create_view(false).expect("right output");
    assert!(desktop.map_view(view));
    let tiles = |desktop: &DesktopState| desktop.overview_tiles("right", 1.5, config.overview());
    let peer = desktop
        .workspace_identity(2, Some("right"))
        .expect("right output")
        .expect("right workspace 2");
    assert_eq!(peer.number(), 2);
    let numbers = |desktop: &DesktopState| {
        tiles(desktop)
            .iter()
            .map(|tile| tile.workspace.number())
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers(&desktop), [1, 2]);

    desktop.replace_workspace_rules(config.workspace_rules());
    assert_eq!(numbers(&desktop), [1, 3]);
    assert!(
        desktop
            .projected_move_point("right", peer, (1920.0, 360.0))
            .is_none()
    );
    let owner = desktop
        .workspace_identity(2, Some("left"))
        .expect("left output")
        .expect("left workspace 2");
    assert!(
        desktop
            .overview_tiles("left", 1.0, config.overview())
            .iter()
            .any(|tile| tile.workspace == owner)
    );
    assert!(
        desktop
            .projected_move_point("left", owner, (640.0, 360.0))
            .is_some()
    );

    desktop.replace_workspace_rules(&[]);
    assert_eq!(numbers(&desktop), [1, 2]);
    assert!(
        desktop
            .projected_move_point("right", peer, (1920.0, 360.0))
            .is_some()
    );
}

#[test]
fn one_empty_tile_reuses_vacancies_without_exceeding_the_workspace_count() {
    let config = sweets_config::load_source(
        std::path::Path::new("overview.lua"),
        b"sweets.overview({ empty = 'one' })",
    )
    .expect("valid config")
    .overview();
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "only",
        LayoutRect::new((0, 0), (1280, 720)),
    )]);
    desktop.replace_workspace_count(3);
    let mut views = Vec::new();
    for number in 1..=3 {
        desktop
            .switch_workspace(super::super::WorkspaceId::from_number(number).expect("workspace"));
        let view = desktop.create_view(false).expect("output available");
        desktop.map_view(view);
        views.push(view);
    }
    desktop.set_overview_open(true);
    let tiles = desktop.overview_tiles("only", 1.0, config);
    assert_eq!(tiles.len(), 3);
    assert!(tiles.iter().all(|tile| !tile.views.is_empty()));
    desktop.remove_view(views[0]);
    desktop.remove_view(views[1]);
    let numbers = desktop
        .overview_tiles("only", 1.0, config)
        .into_iter()
        .map(|tile| tile.workspace.number())
        .collect::<Vec<_>>();
    assert_eq!(numbers, [1, 3]);
}

#[test]
fn scrolling_keeps_full_slots_and_clips_hits_without_refitting() {
    let bounds = LayoutRect::new((1280, 30), (1280, 720));
    let work = LayoutRect::new((1280, 70), (1280, 680));
    let source = LayoutRect::new((0, 0), (1920, 1080));
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let single =
            super::strip::strip(work, bounds, scale, &[source], Default::default(), 0.0)[0];
        for count in [3, 10] {
            let tiles = super::strip::strip(
                work,
                bounds,
                scale,
                &vec![source; count],
                Default::default(),
                0.0,
            );
            assert_eq!(tiles[0], single, "workspace count changed the preview");
            let partial = tiles[1];
            let point = partial.forward(Point::from((960.0, 540.0)));
            assert!(
                partial.inverse_visible(point).is_none(),
                "off-viewport content accepted a hit"
            );
            assert_eq!(partial.scale, single.scale, "clipping refitted the source");
            let last = super::strip::strip(
                work,
                bounds,
                scale,
                &vec![source; count],
                Default::default(),
                999.0,
            );
            assert_eq!(
                last[count - 1].tile,
                single.tile,
                "end clamp missed the last centre"
            );
        }
    }
}
