use pangocairo::cairo::Context;
use smithay::utils::{Logical, Rectangle, Size};
use sweets_config::RecentWindowsConfig;

use crate::notify::SwitcherRow;

pub(super) fn measure(
    enabled: bool,
    output: Size<i32, Logical>,
    list: i32,
    scale: i32,
) -> (i32, i32, Option<Size<i32, Logical>>) {
    if !enabled || output.w < 480 || output.h < 200 {
        return (list, list, None);
    }
    let preview = Size::from((
        (output.w / 3).min(360) * scale,
        (output.h / 3).min(240) * scale,
    ));
    let padding = super::PANEL_PADDING * scale;
    let list = list.min(output.w * scale * 9 / 10 - preview.w - padding);
    (list + preview.w + padding, list, Some(preview))
}

pub(super) fn paint(
    context: &Context,
    row: Option<&SwitcherRow>,
    area: Rectangle<i32, Logical>,
    style: &RecentWindowsConfig,
) -> Result<(), String> {
    let edge = area.size.w.min(area.size.h) / 2;
    let x = area.loc.x + (area.size.w - edge) / 2;
    let y = area.loc.y + (area.size.h - edge) / 2;
    if let Some(icon) = row.and_then(|row| row.icon.as_ref()) {
        return super::icon::paint(context, icon, x, y, edge);
    }
    super::set_source(context, style.secondary().channels(), 1.0);
    context.set_line_width(f64::from(edge.max(1)) / 24.0);
    context.rectangle(
        f64::from(x),
        f64::from(y),
        f64::from(edge),
        f64::from(edge * 3 / 4),
    );
    context.move_to(f64::from(x), f64::from(y + edge / 6));
    context.line_to(f64::from(x + edge), f64::from(y + edge / 6));
    context
        .stroke()
        .map_err(|error| format!("drawing switcher fallback: {error}"))
}
