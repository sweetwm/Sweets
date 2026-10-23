use sweets_config::{RuleLength, RulePosition, WindowAnchor};

use crate::layout::LayoutRect;

pub(crate) fn resolve_length(value: RuleLength, extent: i32) -> i32 {
    let value = if value.is_fraction() {
        value.value() * f64::from(extent.max(1))
    } else {
        value.value()
    };
    value.floor().clamp(1.0, f64::from(i32::MAX)) as i32
}

fn resolve_offset(value: RuleLength, extent: i32) -> i32 {
    let value = if value.is_fraction() {
        value.value() * f64::from(extent.max(1))
    } else {
        value.value()
    };
    value.floor().clamp(0.0, f64::from(i32::MAX)) as i32
}

pub(crate) fn position_geometry(
    bounds: LayoutRect,
    output_bounds: Option<LayoutRect>,
    size: (i32, i32),
    position: RulePosition,
    pointer: Option<(f64, f64)>,
) -> LayoutRect {
    let location = match position {
        RulePosition::Anchor(anchor) => anchor_location(bounds, size, anchor),
        RulePosition::Coordinates(x, y) => (
            bounds
                .location
                .0
                .saturating_add(resolve_length(x, bounds.size.0)),
            bounds
                .location
                .1
                .saturating_add(resolve_length(y, bounds.size.1)),
        ),
        RulePosition::AnchoredOffset(anchor, x, y) => {
            let base = anchor_location(bounds, size, anchor);
            let x = resolve_offset(x, bounds.size.0);
            let y = resolve_offset(y, bounds.size.1);
            let dx = match anchor {
                WindowAnchor::TopRight | WindowAnchor::Right | WindowAnchor::BottomRight => -x,
                _ => x,
            };
            let dy = match anchor {
                WindowAnchor::BottomLeft | WindowAnchor::Bottom | WindowAnchor::BottomRight => -y,
                _ => y,
            };
            (base.0.saturating_add(dx), base.1.saturating_add(dy))
        }
        RulePosition::Pointer => match (pointer, output_bounds) {
            (Some((x, y)), Some(output))
                if x >= f64::from(output.location.0)
                    && y >= f64::from(output.location.1)
                    && x < f64::from(output.location.0.saturating_add(output.size.0))
                    && y < f64::from(output.location.1.saturating_add(output.size.1)) =>
            {
                (
                    (x - f64::from(size.0) / 2.0).round() as i32,
                    (y - f64::from(size.1) / 2.0).round() as i32,
                )
            }
            (None, _) => {
                tracing::debug!("pointer placement fell back to center: no input pointer position");
                anchor_location(bounds, size, WindowAnchor::Center)
            }
            _ => {
                tracing::debug!(
                    "pointer placement fell back to center: pointer is outside target output"
                );
                anchor_location(bounds, size, WindowAnchor::Center)
            }
        },
    };
    LayoutRect::new(location, size)
}

fn anchor_location(bounds: LayoutRect, size: (i32, i32), anchor: WindowAnchor) -> (i32, i32) {
    let left = bounds.location.0;
    let center_x = left.saturating_add((bounds.size.0 - size.0) / 2);
    let right = left.saturating_add(bounds.size.0 - size.0);
    let top = bounds.location.1;
    let center_y = top.saturating_add((bounds.size.1 - size.1) / 2);
    let bottom = top.saturating_add(bounds.size.1 - size.1);
    match anchor {
        WindowAnchor::Center => (center_x, center_y),
        WindowAnchor::TopLeft => (left, top),
        WindowAnchor::Top => (center_x, top),
        WindowAnchor::TopRight => (right, top),
        WindowAnchor::Left => (left, center_y),
        WindowAnchor::Right => (right, center_y),
        WindowAnchor::BottomLeft => (left, bottom),
        WindowAnchor::Bottom => (center_x, bottom),
        WindowAnchor::BottomRight => (right, bottom),
    }
}

pub(crate) fn clamp_contained(geometry: LayoutRect, bounds: LayoutRect) -> LayoutRect {
    let bounds_size = (bounds.size.0.max(1), bounds.size.1.max(1));
    let size = (
        geometry.size.0.max(1).min(bounds_size.0),
        geometry.size.1.max(1).min(bounds_size.1),
    );
    let maximum = (
        bounds.location.0.saturating_add(bounds_size.0 - size.0),
        bounds.location.1.saturating_add(bounds_size.1 - size.1),
    );
    LayoutRect::new(
        (
            geometry.location.0.clamp(bounds.location.0, maximum.0),
            geometry.location.1.clamp(bounds.location.1, maximum.1),
        ),
        size,
    )
}
