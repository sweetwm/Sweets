use crate::{
    desktop::{OutputDescriptor, OutputIdentity},
    layout::LayoutRect,
    shell::ShellState,
};

#[test]
fn clipped_square_outlines_keep_one_outer_ring_and_a_separate_viewport_crop() {
    let config = sweets_config::load_source(
        std::path::Path::new("overview.lua"),
        b"sweets.overview({ style = 'scrolling', corner_radius = 0, selected_width = 4 })",
    )
    .expect("valid config")
    .overview();
    let bounds = LayoutRect::new((0, 0), (1280, 720));
    let mut shell = ShellState::default();
    shell.desktop.sync_outputs(vec![OutputDescriptor::new(
        OutputIdentity::new("only", "", "", ""),
        "only".to_owned(),
        bounds,
    )]);
    for selected in [true, false] {
        let mut tile = shell.desktop.overview_tiles("only", 1.0, config).remove(0);
        tile.selected = selected;
        tile.projection.tile.loc.y = -180;
        tile.projection.origin.y = -180.0;
        let clip = smithay::utils::Rectangle::new(bounds.location.into(), bounds.size.into());
        tile.projection.viewport = Some(clip);
        let rings = super::OverviewVisuals::default()
            .elements(
                std::slice::from_ref(&tile),
                config,
                &shell.desktop,
                Default::default(),
                &[],
                Some((640.0, 50.0).into()),
            )
            .into_iter()
            .filter_map(|element| match element {
                crate::shell::SceneElement::Border(fill)
                    if fill.kind == crate::shell::SceneFillKind::Ring =>
                {
                    Some(fill)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(rings.len(), 1);
        for ring in rings {
            assert_eq!(ring.geometry, ring.shape);
            assert!(ring.shape.contains_rect(ring.content));
            assert!(ring.shape.size.w > ring.content.size.w);
            assert_eq!(ring.fill.stops()[0][3], if selected { 1.0 } else { 0.5 });
            assert_eq!(ring.clip, Some(clip));
            assert!(ring.shape.loc.y < 0);
        }
    }
}

#[test]
fn held_tiles_on_a_removed_output_reanchor_their_surviving_views() {
    let mut shell = ShellState::default();
    let output = |name: &str, bounds| {
        OutputDescriptor::new(
            OutputIdentity::new(name, "", "", ""),
            name.to_owned(),
            bounds,
        )
    };
    shell.desktop.sync_outputs(vec![
        output("left", LayoutRect::new((0, 0), (1280, 720))),
        output("right", LayoutRect::new((1280, 0), (1280, 720))),
    ]);
    shell.set_overview_output_scales(vec![("left".to_owned(), 1.0), ("right".to_owned(), 1.0)]);
    shell.desktop.select_output_named("right");
    let view = shell.desktop.create_view(false).expect("output exists");
    shell.desktop.map_view(view);
    shell.desktop.set_overview_open(true);
    let source = shell
        .current_overview_presentation()
        .expect("overview is open");
    assert!(
        source
            .iter()
            .any(|tile| tile.output_name == "right" && tile.views.contains(&view))
    );
    shell
        .desktop
        .sync_outputs(vec![output("left", LayoutRect::new((0, 0), (1280, 720)))]);
    shell.set_overview_output_scales(vec![("left".to_owned(), 1.0)]);
    let reanchored = shell.reanchor_overview(&source);
    assert!(reanchored.iter().all(|tile| tile.output_name == "left"));
    assert_eq!(
        reanchored
            .iter()
            .filter(|tile| tile.views.contains(&view))
            .count(),
        1
    );
}

mod spill {
    use smithay::utils::{Point, Rectangle};

    use crate::{
        desktop::{
            WorkspaceId,
            overview::{OverviewTile, TileProjection},
        },
        layout::LayoutRect,
    };

    use super::super::spill;

    fn tile() -> OverviewTile {
        OverviewTile {
            output_name: "left".to_owned(),
            workspace: WorkspaceId::from_number(1).expect("workspace 1"),
            projection: TileProjection {
                viewport: None,
                source: LayoutRect::new((0, 0), (800, 600)),
                tile: Rectangle::new((20, 20).into(), (750, 550).into()),
                origin: (22.25, 22.75).into(),
                scale: 0.95,
                output_scale: 1.0,
            },
            selected: true,
            views: Vec::new(),
        }
    }

    #[test]
    fn spill_keeps_the_camera_mapping_when_preparation_extends_the_source() {
        let tile = tile();
        let outputs = [
            ("left", tile.projection.source, 1.0),
            ("right", LayoutRect::new((800, 0), (600, 600)), 1.5),
        ];
        let parts = spill::pieces(
            &tile,
            Rectangle::new((-40, 100).into(), (1000, 300).into()),
            &outputs,
        );
        assert!(parts.iter().any(|part| part.output_name == "right"));
        for part in parts {
            for point in [Point::from((-40.0, 100.0)), Point::from((960.0, 400.0))] {
                let before = tile.projection.forward(point);
                let after = part.projection.forward(point);
                assert!((before.x - after.x).abs() < 1e-9 && (before.y - after.y).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn spill_crops_partition_the_outside_without_double_blending() {
        let tile = tile();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let outputs = [
                ("left", tile.projection.source, 1.0),
                ("right", LayoutRect::new((800, 0), (600, 600)), scale),
            ];
            let parts = spill::pieces(
                &tile,
                Rectangle::new((-100, -100).into(), (1600, 900).into()),
                &outputs,
            );
            for (name, bounds, scale) in outputs {
                let tile_bounds = tile.projection.tile_logical(tile.projection.source);
                let origin = Point::from(bounds.location).to_f64();
                let first = (tile_bounds.loc - origin).to_physical_precise_round(scale);
                let last = (tile_bounds.loc + tile_bounds.size.to_point() - origin)
                    .to_physical_precise_round(scale);
                let inside = Rectangle::new(first, (last - first).to_size());
                let viewport = Rectangle::from_size(
                    Point::from(bounds.size)
                        .to_physical_precise_round(scale)
                        .to_size(),
                );
                let crops = parts
                    .iter()
                    .filter(|part| part.output_name == name)
                    .map(|part| part.projection.tile)
                    .collect::<Vec<_>>();
                let mut area = inside
                    .intersection(viewport)
                    .map_or(0, |rect| rect.size.w * rect.size.h);
                for (index, crop) in crops.iter().enumerate() {
                    assert!(viewport.contains_rect(*crop) && !inside.overlaps(*crop));
                    assert!(
                        crops
                            .iter()
                            .skip(index + 1)
                            .all(|other| !crop.overlaps(*other))
                    );
                    area += crop.size.w * crop.size.h;
                }
                assert_eq!(area, viewport.size.w * viewport.size.h);
            }
        }
    }
}

#[test]
fn wheel_carry_and_retargeting_keep_requested_and_accepted_viewports_distinct() {
    use smithay::{
        backend::input::{Axis, AxisSource, InputTime},
        input::pointer::AxisFrame,
    };
    use std::{path::Path, time::Duration};
    let config = sweets_config::load_source(
        Path::new("/overview.lua"),
        b"sweets.general({workspace_count=5}); sweets.overview({style='scrolling'})",
    )
    .expect("config");
    let mut shell = ShellState::new(&config);
    let bounds = LayoutRect::new((0, 0), (800, 600));
    shell.sync_output_topology(vec![OutputDescriptor::new(
        OutputIdentity::new("A", "", "", ""),
        "A".to_owned(),
        bounds,
    )]);
    shell.set_overview_output_scales(vec![("A".to_owned(), 1.0)]);
    shell.set_overview_open(!shell.overview_open(), None);
    let source = shell.presented_overview().expect("open");
    for delta in [40, 40] {
        let frame = AxisFrame::new(InputTime::from_millis(0))
            .source(AxisSource::Wheel)
            .v120(Axis::Vertical, delta);
        assert!(shell.overview_axis((400.0, 300.0).into(), &frame));
        assert_eq!(shell.presented_overview(), Some(source.clone()));
    }
    for (tick, delta, expected) in [(1, 40, 1.0), (2, 300, 3.0), (3, -40, 3.0), (4, -80, 2.0)] {
        let frame = AxisFrame::new(InputTime::from_millis(tick))
            .source(AxisSource::Wheel)
            .v120(Axis::Vertical, delta);
        shell.overview_axis((400.0, 300.0).into(), &frame);
        let requested = shell.overview_grid();
        let (position, _) = super::viewport::metrics(&requested, "A", bounds).expect("strip");
        assert!(
            (position - expected).abs() < 0.005,
            "{position} != {expected}"
        );
        assert!(requested[0].selected, "browsing changed selection");
    }
    assert_eq!(shell.presented_overview(), Some(source));
    assert!(shell.prepare_overview_frame("A", Duration::from_millis(10)));
    assert!(shell.accept_overview_frame("A"));
    let accepted = shell.presented_overview().expect("settled");
    let (position, _) = super::viewport::metrics(&accepted, "A", bounds).expect("strip");
    assert!((position - 2.0).abs() < 0.005);
    assert!(
        !shell.overview_paces_output("A"),
        "accepted immediate travel kept pacing"
    );
}
