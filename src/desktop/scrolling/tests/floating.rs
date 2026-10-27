use super::{OUTPUT, open, rect, strip_desktop_with};

fn is_contained(slot: crate::layout::LayoutRect) -> bool {
    slot.location.0 >= OUTPUT.location.0
        && slot.location.1 >= OUTPUT.location.1
        && slot.location.0 + slot.size.0 <= OUTPUT.location.0 + OUTPUT.size.0
        && slot.location.1 + slot.size.1 <= OUTPUT.location.1 + OUTPUT.size.1
}

#[test]
fn returning_the_focused_floating_window_reveals_its_restored_column() {
    for direction in ["right", "left", "down", "up"] {
        for focus in ["fit", "center", "center_on_overflow"] {
            let mut desktop =
                strip_desktop_with(&format!("direction = '{direction}', focus = '{focus}'"));
            let views = (0..5).map(|_| open(&mut desktop)).collect::<Vec<_>>();
            let last = views[4];
            let order = desktop.tiled_order();
            assert!(desktop.toggle_focused_floating((200, 100)));
            assert!(desktop.toggle_focused_floating((200, 100)));
            assert_eq!(desktop.tiled_order(), order);
            assert_eq!(desktop.focused(), Some(last));
            assert!(is_contained(rect(&desktop, last)), "{direction}, {focus}");
            assert!(
                !desktop.reveal_view(last),
                "the toggle must finish the reveal"
            );
        }
    }
}

#[test]
fn returning_an_unfocused_window_keeps_the_selected_column_in_place() {
    let mut desktop = strip_desktop_with("focus = 'center'");
    let views = (0..5).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    let last = views[4];
    assert!(desktop.set_view_floating(last, true, (200, 100)));
    assert!(desktop.focus_and_reveal(views[0]));
    let shown = rect(&desktop, views[0]);
    assert!(desktop.set_view_floating(last, false, (200, 100)));
    assert_eq!(desktop.focused(), Some(views[0]));
    assert_eq!(rect(&desktop, views[0]), shown);
    assert!(!desktop.is_visible(last));
}

#[test]
fn returning_all_floating_windows_reveals_focus_after_the_complete_retile() {
    for focused in [0, 2, 4] {
        let mut desktop = strip_desktop_with("focus = 'center'");
        let views = (0..5).map(|_| open(&mut desktop)).collect::<Vec<_>>();
        desktop.focus_and_reveal(views[focused]);
        assert_eq!(desktop.toggle_all_floating(&[]), Some((true, 5)));
        assert_eq!(desktop.toggle_all_floating(&[]), Some((false, 5)));
        assert_eq!(desktop.focused(), Some(views[focused]));
        assert!(is_contained(rect(&desktop, views[focused])));
        assert!(!desktop.reveal_view(views[focused]));
    }
}
