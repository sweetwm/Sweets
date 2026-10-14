use crate::{
    desktop::{OutputDescriptor, OutputIdentity},
    layout::LayoutRect,
    shell::ShellState,
};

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
