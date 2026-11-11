use pangocairo::cairo::Context;
use smithay::utils::Rectangle;
use sweets_config::RecentWindowsConfig;

use super::super::super::{set_source, show};
use super::super::{
    icon,
    paint::{background, rounded_rectangle},
    preview,
};
use super::Panel;
use crate::notify::SwitcherContent;

pub(super) fn paint(
    context: &Context,
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    panel: &Panel,
) -> Result<(), String> {
    background(context, style, panel.size.upscale(panel.scale), panel.scale)?;
    for index in panel.geometry.visible.clone() {
        tile(context, content, style, panel, index)?;
    }
    indicators(context, content.rows.len(), style, panel)?;
    if let Some(caption) = panel.captions.rows.get(content.selected) {
        let x = panel.geometry.padding * panel.scale;
        let y = panel.caption_y * panel.scale;
        show(context, &caption.title, x, y, style.text().channels(), 1.0);
        show(
            context,
            &caption.app,
            x,
            y + caption.title.pixel_size().1,
            style.secondary().channels(),
            1.0,
        );
    }
    if let Some(area) = panel.preview {
        preview::paint(context, content.rows.get(content.selected), area, style)?;
    }
    Ok(())
}

fn tile(
    context: &Context,
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    panel: &Panel,
    index: usize,
) -> Result<(), String> {
    // the visible range is bounded by the roster used to measure this panel
    let row = &content.rows[index];
    let x = panel.geometry.tile_x(index) * panel.scale;
    let y = panel.geometry.padding * panel.scale;
    let width = panel.geometry.tile_width * panel.scale;
    let height = panel.tile_height * panel.scale;
    let area = Rectangle::new((x, y).into(), (width, height).into());
    if index == content.selected {
        rounded_rectangle(context, area, style.selection_corner_radius() * panel.scale);
        set_source(context, style.selection().channels(), 1.0);
        context
            .fill()
            .map_err(|error| format!("painting icon-strip selection: {error}"))?;
    }
    if panel.icon_edge > 0
        && let Some(image) = &row.icon
    {
        let edge = panel.icon_edge * panel.scale;
        return icon::paint(
            context,
            image,
            x + (width - edge) / 2,
            y + (height - edge) / 2,
            edge,
        );
    }
    let label = &panel.labels[index];
    context
        .save()
        .map_err(|error| format!("saving icon-strip label clip: {error}"))?;
    context.rectangle(
        f64::from(x),
        f64::from(y),
        f64::from(width),
        f64::from(height),
    );
    context.clip();
    show(
        context,
        label,
        x + (width - label.width() / pangocairo::pango::SCALE) / 2,
        y + (height - label.pixel_size().1) / 2,
        style.text().channels(),
        1.0,
    );
    context
        .restore()
        .map_err(|error| format!("restoring icon-strip label clip: {error}"))
}

fn indicators(
    context: &Context,
    count: usize,
    style: &RecentWindowsConfig,
    panel: &Panel,
) -> Result<(), String> {
    if panel.geometry.gutter < 4 {
        return Ok(());
    }
    set_source(context, style.secondary().channels(), 1.0);
    context.set_line_width(f64::from(2 * panel.scale));
    let y = f64::from((panel.geometry.padding + panel.tile_height / 2) * panel.scale);
    let left = (panel.geometry.padding + panel.geometry.gutter / 2) * panel.scale;
    for (show, x, direction) in [
        (panel.geometry.visible.start > 0, left, -1),
        (
            panel.geometry.visible.end < count,
            panel.size.w * panel.scale - left,
            1,
        ),
    ] {
        if show {
            let x = f64::from(x);
            let dx = f64::from(3 * panel.scale * direction);
            let dy = f64::from(4 * panel.scale);
            context.move_to(x - dx, y - dy);
            context.line_to(x + dx, y);
            context.line_to(x - dx, y + dy);
        }
    }
    context
        .stroke()
        .map_err(|error| format!("painting icon-strip overflow markers: {error}"))
}
