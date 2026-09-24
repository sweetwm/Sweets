use super::{
    DesktopState, OutputDescriptor, OutputOverrides, ViewId, WorkspaceId, WorkspaceOverrides,
};
use crate::layout::{
    LayoutBorder, LayoutEdges, LayoutGaps, LayoutKind, LayoutRect, LayoutStyleOverrides, StyleLayer,
};

fn output(name: &str, x: i32) -> OutputDescriptor {
    OutputDescriptor::test(name, LayoutRect::new((x, 0), (800, 600)))
}

fn workspace(number: u8) -> WorkspaceId {
    WorkspaceId::from_number(number).unwrap_or(super::DEFAULT_WORKSPACE)
}

fn gaps(inner: i32, outer: i32) -> StyleLayer {
    StyleLayer::default().with_gaps(Some(inner), Some(LayoutEdges::uniform(outer)), None)
}

fn layout_of(desktop: &DesktopState, id: WorkspaceId) -> Option<LayoutKind> {
    desktop
        .workspace(id.into())
        .map(|workspace| workspace.layout)
}

#[test]
fn a_workspace_takes_the_values_of_whichever_output_it_is_on() {
    let mut desktop = DesktopState::default();
    desktop.update_layout_config(
        None,
        None,
        None,
        Some(LayoutGaps::uniform(8, 8, false)),
        Some(LayoutBorder {
            width: 0,
            smart: false,
        }),
        None,
    );
    desktop.replace_output_overrides(OutputOverrides::test(&[("left", gaps(0, 0), None)]));
    desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
    let view = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(view));
    assert_eq!(desktop.output_name_for_view(view), Some("left"));
    assert_eq!(
        desktop.target(view),
        Some(LayoutRect::new((0, 0), (800, 600)))
    );

    // unplugging carries the workspace to an output with no override of its own
    desktop.sync_outputs(vec![output("right", 800)]);
    assert_eq!(desktop.output_name_for_view(view), Some("right"));
    assert_eq!(
        desktop.target(view),
        Some(LayoutRect::new((808, 8), (784, 584)))
    );

    // and a workspace override wins over the output it lands on
    desktop.replace_workspace_overrides(WorkspaceOverrides::test(&[(1, gaps(0, 20), None)]));
    assert_eq!(
        desktop.target(view),
        Some(LayoutRect::new((820, 20), (760, 560)))
    );
}

#[test]
fn the_chain_is_global_output_workspace_layout_and_a_rule_beats_all_four() {
    let mut desktop = DesktopState::default();
    desktop.update_layout_config(
        None,
        None,
        None,
        None,
        Some(LayoutBorder {
            width: 1,
            smart: false,
        }),
        Some(LayoutStyleOverrides::with_border_widths(&[(
            LayoutKind::Tile,
            2,
        )])),
    );
    let radius = sweets_config::CornerRadius::uniform(5);
    desktop.replace_output_overrides(OutputOverrides::test(&[(
        "left",
        StyleLayer::default().with_border_width(6),
        None,
    )]));
    desktop.sync_outputs(vec![output("left", 0)]);
    let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
    let floating = desktop.create_view(true).unwrap_or(ViewId(0));
    assert!(desktop.map_view(tiled));
    assert!(desktop.map_view(floating));

    // the layout level reaches tiled windows only
    assert_eq!(desktop.border_width(tiled), 2);
    assert_eq!(desktop.border_width(floating), 6);
    assert_eq!(desktop.style_corner_radius(floating), None);

    desktop.replace_workspace_overrides(WorkspaceOverrides::test(&[(
        1,
        StyleLayer::default()
            .with_border_width(4)
            .with_corner_radius(radius),
        None,
    )]));
    assert_eq!(desktop.border_width(tiled), 2);
    assert_eq!(desktop.border_width(floating), 4);
    assert_eq!(desktop.style_corner_radius(tiled), Some(radius));
    assert_eq!(desktop.style_corner_radius(floating), Some(radius));

    assert!(desktop.set_rule_border_width(tiled, Some(9)));
    assert_eq!(desktop.border_width(tiled), 9);

    desktop.replace_output_overrides(OutputOverrides::default());
    desktop.replace_workspace_overrides(WorkspaceOverrides::default());
    assert_eq!(desktop.border_width(floating), 1);
}

#[test]
fn an_output_strut_replaces_the_global_one_and_never_compounds() {
    let mut desktop = DesktopState::default();
    desktop.replace_struts(LayoutEdges::new(0, 0, 48, 0));
    let panel = OutputOverrides::test(&[(
        "left",
        StyleLayer::default(),
        Some(LayoutEdges::new(40, 0, 0, 0)),
    )]);
    assert!(!desktop.replace_output_overrides(panel.clone()));
    desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
    let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
    assert!(desktop.map_view(tiled));
    assert_eq!(
        desktop.target(tiled),
        Some(LayoutRect::new((0, 40), (800, 560)))
    );
    assert!(!desktop.replace_output_overrides(panel));
    assert!(!desktop.replace_struts(LayoutEdges::new(0, 0, 48, 0)));

    let reserved = LayoutRect::new((0, 30), (800, 570));
    assert!(desktop.set_output_work_areas(&[("left".to_owned(), reserved)]));
    assert_eq!(
        desktop.target(tiled),
        Some(LayoutRect::new((0, 70), (800, 530)))
    );
    assert!(!desktop.set_output_work_areas(&[("left".to_owned(), reserved)]));

    // removing the output level grows the area back to the global margin
    assert!(desktop.replace_output_overrides(OutputOverrides::default()));
    assert_eq!(
        desktop.target(tiled),
        Some(LayoutRect::new((48, 30), (752, 570)))
    );
    let other = desktop
        .outputs
        .iter()
        .find(|output| output.name == "right")
        .map(|output| output.work_area);
    assert_eq!(other, Some(LayoutRect::new((848, 0), (752, 600))));
}

#[test]
fn workspace_name_reload_updates_each_per_monitor_instance_without_retile() {
    let mut desktop = DesktopState::new(
        LayoutKind::Tile,
        crate::layout::MasterRatio::default(),
        crate::layout::MasterPosition::default(),
        LayoutGaps::default(),
        LayoutBorder::default(),
        sweets_config::WorkspaceMode::PerMonitor,
    );
    desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
    for (name, expected_change) in [("web", false), ("code", false)] {
        let source = format!("sweets.workspace(2, {{ name = \"{name}\" }})");
        let config = sweets_config::load_source(
            std::path::Path::new("/test/workspace-name.lua"),
            source.as_bytes(),
        )
        .expect("valid workspace name");
        assert_eq!(
            desktop.replace_workspace_overrides(WorkspaceOverrides::from_rules(
                config.workspace_rules()
            )),
            expected_change,
            "a name-only reload has no layout work",
        );
        let named = desktop
            .workspace_snapshots()
            .into_iter()
            .filter(|workspace| workspace.id.number() == 2)
            .collect::<Vec<_>>();
        assert_eq!(named.len(), 2);
        assert!(named.iter().all(|workspace| workspace.name == name));
    }
}

#[test]
fn a_workspace_layout_seeds_and_reloads_but_never_replaces_a_runtime_choice() {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![output("left", 0)]);
    desktop.replace_workspace_overrides(WorkspaceOverrides::test(&[(
        3,
        StyleLayer::default(),
        Some(LayoutKind::Monocle),
    )]));
    assert_eq!(layout_of(&desktop, workspace(3)), Some(LayoutKind::Monocle));
    assert_eq!(layout_of(&desktop, workspace(1)), Some(LayoutKind::Tile));

    // a new default reaches every workspace that names no layout of its own
    desktop.update_layout_config(Some(LayoutKind::Grid), None, None, None, None, None);
    assert_eq!(layout_of(&desktop, workspace(3)), Some(LayoutKind::Monocle));
    assert_eq!(layout_of(&desktop, workspace(1)), Some(LayoutKind::Grid));

    assert!(desktop.switch_workspace(workspace(3)));
    assert!(desktop.set_layout(LayoutKind::Dwindle));
    desktop.replace_workspace_overrides(WorkspaceOverrides::test(&[(
        3,
        StyleLayer::default(),
        Some(LayoutKind::Columns),
    )]));
    assert_eq!(layout_of(&desktop, workspace(3)), Some(LayoutKind::Dwindle));

    // a per-monitor workspace is created in its configured layout
    let mut per_monitor = DesktopState::new(
        LayoutKind::Tile,
        crate::layout::MasterRatio::default(),
        crate::layout::MasterPosition::default(),
        LayoutGaps::default(),
        LayoutBorder::default(),
        sweets_config::WorkspaceMode::PerMonitor,
    );
    per_monitor.replace_workspace_overrides(WorkspaceOverrides::test(&[(
        3,
        StyleLayer::default(),
        Some(LayoutKind::Monocle),
    )]));
    per_monitor.sync_outputs(vec![output("left", 0)]);
    let left = per_monitor.outputs.first().map(|output| output.id);
    let scoped = left.map(|left| WorkspaceId::for_output(3, left));
    assert_eq!(
        scoped.and_then(|id| layout_of(&per_monitor, id)),
        Some(LayoutKind::Monocle)
    );
}
