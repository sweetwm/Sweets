use pangocairo::cairo::{Context, Operator};
use smithay::utils::{Logical, Rectangle, Size};
use sweets_config::RecentWindowsConfig;

use super::super::{set_source, show};
use super::{
    ICON_GAP, MeasuredPanel, MeasuredRow, PANEL_PADDING, ROW_GAP, ROW_PADDING_X,
    SELECTED_SECONDARY_ALPHA, icon, preview,
};
use crate::notify::{SwitcherContent, SwitcherRow};

pub(super) fn paint(
    context: &Context,
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    panel: &MeasuredPanel,
) -> Result<(), String> {
    background(
        context,
        style,
        (panel.width, panel.height).into(),
        panel.scale,
    )?;

    let mut y = PANEL_PADDING * panel.scale;
    for index in panel.visible.clone() {
        paint_row(
            context,
            style,
            &content.rows[index],
            &panel.rows[index],
            RowGeometry {
                y,
                width: panel.list_width - PANEL_PADDING * 2 * panel.scale,
                height: panel.row_height,
                icon_edge: panel.icon_edge,
                scale: panel.scale,
            },
            index == content.selected,
        )?;
        y += panel.row_height + ROW_GAP * panel.scale;
    }
    if let Some(area) = panel.preview {
        preview::paint(context, content.rows.get(content.selected), area, style)?;
    }
    Ok(())
}

pub(super) fn background(
    context: &Context,
    style: &RecentWindowsConfig,
    size: Size<i32, Logical>,
    scale: i32,
) -> Result<(), String> {
    rounded_rectangle(
        context,
        Rectangle::from_size(size),
        style.corner_radius() * scale,
    );
    context.clip();
    context.set_operator(Operator::Source);
    set_source(context, style.background().channels(), 1.0);
    context
        .paint()
        .map_err(|error| format!("painting the switcher background: {error}"))?;
    context.set_operator(Operator::Over);

    Ok(())
}

struct RowGeometry {
    y: i32,
    width: i32,
    height: i32,
    icon_edge: i32,
    scale: i32,
}

fn paint_row(
    context: &Context,
    style: &RecentWindowsConfig,
    row: &SwitcherRow,
    measured: &MeasuredRow,
    geometry: RowGeometry,
    selected: bool,
) -> Result<(), String> {
    let x = PANEL_PADDING * geometry.scale;
    if selected {
        set_source(context, style.selection().channels(), 1.0);
        rounded_rectangle(
            context,
            Rectangle::new(
                (x, geometry.y).into(),
                (geometry.width, geometry.height).into(),
            ),
            style.selection_corner_radius() * geometry.scale,
        );
        context
            .fill()
            .map_err(|error| format!("painting the switcher selection: {error}"))?;
    }

    let mut text_x = x + ROW_PADDING_X * geometry.scale;
    if geometry.icon_edge > 0 {
        if let Some(image) = row.icon.as_ref() {
            icon::paint(
                context,
                image,
                text_x,
                geometry.y + (geometry.height - geometry.icon_edge) / 2,
                geometry.icon_edge,
            )?;
        }
        text_x += geometry.icon_edge + ICON_GAP * geometry.scale;
    }

    let title_height = measured.title.pixel_size().1.max(1);
    let app_height = measured
        .app_id
        .as_ref()
        .map_or(0, |layout| layout.pixel_size().1.max(1));
    let mut text_y = geometry.y + (geometry.height - title_height - app_height) / 2;
    show(
        context,
        &measured.title,
        text_x,
        text_y,
        style.text().channels(),
        1.0,
    );
    text_y += title_height;
    if let Some(app_id) = measured.app_id.as_ref() {
        let (colour, alpha) = if selected {
            (style.text().channels(), SELECTED_SECONDARY_ALPHA)
        } else {
            (style.secondary().channels(), 1.0)
        };
        show(context, app_id, text_x, text_y, colour, alpha);
    }
    Ok(())
}

pub(super) fn rounded_rectangle(context: &Context, rect: Rectangle<i32, Logical>, radius: i32) {
    let radius = f64::from(radius).min(f64::from(rect.size.w.min(rect.size.h)) / 2.0);
    let (x, y) = (f64::from(rect.loc.x), f64::from(rect.loc.y));
    let (w, h) = (f64::from(rect.size.w), f64::from(rect.size.h));
    context.new_path();
    if radius <= 0.0 {
        context.rectangle(x, y, w, h);
        return;
    }
    use std::f64::consts::{FRAC_PI_2, PI};
    for (cx, cy, angle) in [
        (x + w - radius, y + radius, -FRAC_PI_2),
        (x + w - radius, y + h - radius, 0.0),
        (x + radius, y + h - radius, FRAC_PI_2),
        (x + radius, y + radius, PI),
    ] {
        context.arc(cx, cy, radius, angle, angle + FRAC_PI_2);
    }
    context.close_path();
}
