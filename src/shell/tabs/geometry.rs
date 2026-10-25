use crate::{
    desktop::{TabBar, TabDrop, TabDropSide, ViewId},
    layout::LayoutRect,
};

pub(super) fn drop_position(
    bounds: LayoutRect,
    x: f64,
    live: &[ViewId],
    members: impl Iterator<Item = (ViewId, LayoutRect)>,
) -> Option<(TabDrop, i32)> {
    let mut previous = None;
    for (member, rect) in members.filter(|(member, _)| live.contains(member)) {
        if x < f64::from(rect.location.0) + f64::from(rect.size.0) / 2.0 {
            let previous_right = previous.map_or(bounds.location.0, |(_, right)| right);
            return Some((
                TabDrop {
                    member,
                    side: TabDropSide::Before,
                },
                previous_right + (rect.location.0 - previous_right) / 2,
            ));
        }
        previous = Some((member, rect.location.0 + rect.size.0));
    }
    previous.map(|(member, right)| {
        (
            TabDrop {
                member,
                side: TabDropSide::After,
            },
            right,
        )
    })
}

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

pub(super) fn tab_content_rectangle(bar: &TabBar, outer: LayoutRect, index: usize) -> LayoutRect {
    tab_rectangle(bar, outer, index).inset(i32::from(bar.config.border_width()))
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

    #[test]
    fn outlines_leave_tab_edges_unchanged_and_keep_a_label_interior() {
        let mut bar = bar(4, 6);
        for width in [0, 1, 6, 64] {
            bar.config = sweets_config::load_source(
                std::path::Path::new("/test/tabs.lua"),
                format!("sweets.tabs({{spacing=6,border={{width={width}}}}})").as_bytes(),
            )
            .expect("config")
            .tabs();
            for height in [1, 2, 24] {
                bar.height = height;
                for available in [0, 1, 4, 9, 1280] {
                    let outer = LayoutRect::new((10, 40), (available, 100));
                    for index in 0..bar.members.len() {
                        let button = tab_rectangle(&bar, outer, index);
                        let content = tab_content_rectangle(&bar, outer, index);
                        assert!(content.location.0 >= button.location.0);
                        assert!(content.location.1 >= button.location.1);
                        assert!(
                            content.location.0 + content.size.0
                                <= button.location.0 + button.size.0
                        );
                        assert!(
                            content.location.1 + content.size.1
                                <= button.location.1 + button.size.1
                        );
                        if button.size.0 > 0 {
                            assert!(content.size.0 > 0 && content.size.1 > 0);
                        }
                        if width == 0 {
                            assert_eq!(content, button);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_removed_tabs_retained_region_resolves_to_a_surviving_boundary() {
        let bar = bar(3, 6);
        let outer = LayoutRect::new((10, 28), (1280, 100));
        let bounds = bar_rectangle(&bar, outer);
        for removed in 0..3 {
            let retained = tab_rectangle(&bar, outer, removed);
            let x = f64::from(retained.location.0) + f64::from(retained.size.0) / 2.0 - 1.0;
            let candidates = bar
                .members
                .iter()
                .enumerate()
                .map(|(index, member)| (*member, tab_rectangle(&bar, outer, index)));
            let live = bar
                .members
                .iter()
                .copied()
                .enumerate()
                .filter(|(index, _)| *index != removed)
                .map(|(_, member)| member)
                .collect::<Vec<_>>();
            let (target, edge) =
                drop_position(bounds, x, &live, candidates).expect("surviving group");
            assert_ne!(target.member, bar.members[removed]);
            let expected = if removed == 2 {
                TabDrop {
                    member: bar.members[1],
                    side: TabDropSide::After,
                }
            } else {
                TabDrop {
                    member: bar.members[removed + 1],
                    side: TabDropSide::Before,
                }
            };
            assert_eq!(target, expected);
            assert!((bounds.location.0..=bounds.location.0 + bounds.size.0).contains(&edge));
        }
        assert_eq!(drop_position(bounds, 100.0, &[], std::iter::empty()), None);
    }
}
