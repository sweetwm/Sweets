use crate::{desktop::TabBar, layout::LayoutRect};

pub(super) fn bar_rectangle(bar: &TabBar, outer: LayoutRect) -> LayoutRect {
    LayoutRect::new(
        (
            outer.location.0,
            outer.location.1 - i32::from(bar.height) - i32::from(bar.gap),
        ),
        (outer.size.0.max(0), i32::from(bar.height)),
    )
}

pub(super) fn tab_rectangle(bar: &TabBar, outer: LayoutRect, index: usize) -> LayoutRect {
    let bounds = bar_rectangle(bar, outer);
    let width = i64::from(bounds.size.0);
    let count = bar.members.len().max(1) as i64;
    let spacing = if count > 1 {
        i64::from(bar.config.spacing()).min((width - count).max(0) / (count - 1))
    } else {
        0
    };
    let available = width - spacing * (count - 1);
    let index = index as i64;
    // derive each edge before physical rounding, including the spacing between tabs
    let left = (available * index / count + spacing * index) as i32;
    let right = (available * (index + 1) / count + spacing * index) as i32;
    LayoutRect::new(
        (bounds.location.0 + left, bounds.location.1),
        (right - left, bounds.size.1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{DesktopState, OutputDescriptor, OutputIdentity, ViewId};

    fn bar(count: usize, spacing: u16) -> TabBar {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/tabs.lua"),
            format!("sweets.tabs({{spacing={spacing}}})").as_bytes(),
        )
        .expect("config");
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::new(
            OutputIdentity::new("test", "", "", ""),
            "test".to_owned(),
            LayoutRect::new((0, 0), (1280, 720)),
        )]);
        desktop.replace_tabs(config.tabs());
        let view = desktop.create_view(false).expect("workspace");
        desktop.map_view(view);
        desktop.group_toggle();
        let mut bar = desktop.tab_bar(view).expect("bar");
        bar.members = (0..count).map(|id| ViewId::for_test(id as u64)).collect();
        bar
    }

    #[test]
    fn spacing_preserves_outer_edges_and_keeps_narrow_tabs_inside_the_bar() {
        for count in [1, 2, 3, 4, 64] {
            for spacing in [0, 1, 6, 64] {
                let bar = bar(count, spacing);
                for width in (0..70).chain([1279, 1280, i32::MAX]) {
                    let outer = LayoutRect::new((0, 28), (width, 100));
                    let rectangles = (0..count)
                        .map(|index| tab_rectangle(&bar, outer, index))
                        .collect::<Vec<_>>();
                    let effective = if count > 1 {
                        i64::from(spacing)
                            .min((i64::from(width) - count as i64).max(0) / (count as i64 - 1))
                    } else {
                        0
                    };
                    assert_eq!(rectangles.first().expect("first").location.0, 0);
                    let last = rectangles.last().expect("last");
                    assert_eq!(last.location.0 + last.size.0, width);
                    for rect in &rectangles {
                        assert!(rect.location.0 >= 0 && rect.size.0 >= 0);
                        assert!(rect.location.0 + rect.size.0 <= width);
                        if width >= count as i32 {
                            assert!(rect.size.0 > 0);
                        }
                    }
                    for pair in rectangles.windows(2) {
                        assert_eq!(
                            i64::from(pair[1].location.0 - pair[0].location.0 - pair[0].size.0),
                            effective
                        );
                        assert!((pair[0].size.0 - pair[1].size.0).abs() <= 1);
                    }
                }
            }
        }
        let bar = bar(3, 6);
        let outer = LayoutRect::new((10, 28), (101, 100));
        assert_eq!(
            tab_rectangle(&bar, outer, 0),
            LayoutRect::new((10, 0), (29, 24))
        );
        assert_eq!(
            tab_rectangle(&bar, outer, 1),
            LayoutRect::new((45, 0), (30, 24))
        );
        assert_eq!(
            tab_rectangle(&bar, outer, 2),
            LayoutRect::new((81, 0), (30, 24))
        );
    }
}
