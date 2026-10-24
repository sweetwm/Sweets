use super::{open, policy, rect, strip_desktop_with};
use crate::desktop::{ColumnSide, ColumnSizing, CycleDirection};

#[test]
fn member_presets_and_reset_preserve_column_focus_and_siblings_in_every_direction() {
    for direction in ["right", "left", "down", "up"] {
        let fields = format!("direction='{direction}', member_sizes={{0.25, 0.5, 9000}}");
        let mut desktop = strip_desktop_with(&fields);
        let first = open(&mut desktop);
        let second = open(&mut desktop);
        assert!(desktop.consume_or_expel(ColumnSide::Left));
        let third = open(&mut desktop);
        assert!(desktop.consume_or_expel(ColumnSide::Left));
        let axes = desktop.strip_axes(desktop.workspace_for_view(third).expect("mapped workspace"));
        let span = if axes.horizontal() { 600 } else { 1000 };
        let size =
            |desktop: &crate::desktop::DesktopState, id| axes.across_size(rect(desktop, id).size);
        let widths = [first, second, third].map(|id| axes.along_size(rect(&desktop, id).size));
        let cycle = ColumnSizing::CycleMember(CycleDirection::Next);
        assert!(desktop.size_column(cycle));
        assert!((size(&desktop, third) - span / 2).abs() <= 1);
        assert_eq!(size(&desktop, first), size(&desktop, second));
        assert_eq!(desktop.focused(), Some(third));
        assert_eq!(
            [first, second, third].map(|id| axes.along_size(rect(&desktop, id).size)),
            widths
        );
        assert!(desktop.size_column(cycle));
        let minimum = 2 * desktop.border_width(first) + 1;
        assert!((size(&desktop, third) - (span - 2 * minimum)).abs() <= 1);
        assert!(size(&desktop, first) >= minimum && size(&desktop, second) >= minimum);
        assert_eq!(
            [first, second, third]
                .map(|id| size(&desktop, id))
                .iter()
                .sum::<i32>(),
            span
        );
        assert!(desktop.size_column(ColumnSizing::ResetMember));
        let before = [first, second, third].map(|id| rect(&desktop, id));
        assert!(!desktop.replace_scrolling(policy(&format!(
            "direction='{direction}',member_sizes={{0.4,0.6}}"
        ))));
        assert_eq!([first, second, third].map(|id| rect(&desktop, id)), before);
        assert_eq!(desktop.view(first).expect("first").column_weight, 1000);
        assert_eq!(desktop.view(second).expect("second").column_weight, 1000);
        assert_eq!(desktop.view(third).expect("third").column_weight, 1000);
        assert!(!desktop.size_column(ColumnSizing::ResetMember));
        assert!(desktop.group_toggle());
        assert!(!desktop.size_column(cycle));
        assert!(!desktop.size_column(ColumnSizing::ResetMember));
        assert!(desktop.group_toggle());
        assert_eq!([first, second, third].map(|id| rect(&desktop, id)), before);
    }
}
