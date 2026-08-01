use smithay::{
    utils::{Logical, Rectangle},
    xwayland::xwm::Reorder,
};

use super::{UnmanagedX11, X11WindowId};

pub(super) fn requested_geometry(
    current: Rectangle<i32, Logical>,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (x.unwrap_or(current.loc.x), y.unwrap_or(current.loc.y)).into(),
        (
            width
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(current.size.w)
                .max(1),
            height
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(current.size.h)
                .max(1),
        )
            .into(),
    )
}

pub(super) fn reorder_requested(
    windows: &mut Vec<UnmanagedX11>,
    id: X11WindowId,
    reorder: Reorder,
) {
    let sibling = match reorder {
        Reorder::Above(window) | Reorder::Below(window) => Some(X11WindowId::new(window)),
        Reorder::Top | Reorder::Bottom => None,
    };
    let Some(from) = windows.iter().position(|window| window.id == id) else {
        return;
    };
    let window = windows.remove(from);
    let target = match reorder {
        Reorder::Top => 0,
        Reorder::Bottom => windows.len(),
        Reorder::Above(_) => sibling
            .and_then(|sibling| windows.iter().position(|window| window.id == sibling))
            .unwrap_or(windows.len()),
        Reorder::Below(_) => sibling
            .and_then(|sibling| windows.iter().position(|window| window.id == sibling))
            .map_or(windows.len(), |index| index + 1),
    };
    windows.insert(target, window);
}

pub(super) fn reorder_notified(
    windows: &mut Vec<UnmanagedX11>,
    id: X11WindowId,
    above: Option<X11WindowId>,
    above_is_managed: bool,
) -> bool {
    let Some(from) = windows.iter().position(|window| window.id == id) else {
        return false;
    };
    let previous = from;
    let window = windows.remove(from);
    let remaining = windows.iter().map(|window| window.id).collect::<Vec<_>>();
    let target = notified_target(&remaining, previous, above, above_is_managed);
    windows.insert(target, window);
    previous != target
}

fn notified_target(
    remaining: &[X11WindowId],
    previous: usize,
    above: Option<X11WindowId>,
    above_is_managed: bool,
) -> usize {
    match above {
        None => 0,
        Some(_) if above_is_managed => remaining.len(),
        Some(above) => remaining
            .iter()
            .position(|window| *window == above)
            .map_or(previous.min(remaining.len()), |index| index + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::{X11WindowId, notified_target};

    #[test]
    fn configure_notify_places_window_immediately_below_above_sibling() {
        let remaining = [X11WindowId::new(1), X11WindowId::new(2)];
        assert_eq!(
            notified_target(&remaining, 2, Some(X11WindowId::new(1)), false),
            1
        );
    }

    #[test]
    fn configure_notify_without_above_sibling_places_window_on_top() {
        assert_eq!(notified_target(&[X11WindowId::new(1)], 1, None, false), 0);
    }

    #[test]
    fn configure_notify_places_window_nearest_managed_sibling() {
        assert_eq!(
            notified_target(
                &[X11WindowId::new(1), X11WindowId::new(2)],
                0,
                Some(X11WindowId::new(3)),
                true,
            ),
            2
        );
    }
}
