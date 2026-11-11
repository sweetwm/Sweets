use pangocairo::cairo::Context;
use smithay::utils::{Logical, Rectangle, Size};
use sweets_config::RecentWindowsConfig;

use crate::notify::SwitcherRow;

pub(super) fn fit_inside_panel(
    area: Rectangle<i32, Logical>,
    panel: Size<i32, Logical>,
    radius: i32,
    scale: i32,
) -> Option<Rectangle<i32, Logical>> {
    if radius == 0 {
        return Some(area);
    }
    let radius = f64::from(radius).min(f64::from(panel.w.min(panel.h)) / 2.0);
    // the inset square lies inside the corner arc, clear of its antialiasing fringe
    let inset =
        (radius * (1.0 - std::f64::consts::FRAC_1_SQRT_2) / f64::from(scale)).ceil() as i32 + 1;
    let inset = inset * scale;
    area.intersection(Rectangle::new(
        (inset, inset).into(),
        (panel.w - inset * 2, panel.h - inset * 2).into(),
    ))
}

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
    super::super::set_source(context, style.secondary().channels(), 1.0);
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
