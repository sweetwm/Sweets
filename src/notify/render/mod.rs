mod request;
use pangocairo::{
    cairo::{Context, Format, ImageSurface, Operator},
    pango::Layout,
};
use smithay::utils::Size;

use super::{
    ConfigErrorBarContent,
    worker::{OutputSpec, RenderedOverlay},
};

use self::layout::{
    ACCENT_WIDTH, BADGE_HORIZONTAL_PADDING, MeasuredBar, PADDING, PANEL_PADDING, ROW_GAP, measure,
};

const MAX_BUFFER_BYTES: usize = 64 * 1024 * 1024;
const MAX_RASTER_SCALE: i32 = 4;

mod bindings;
pub(super) mod layout;
mod mode;
mod switcher;
mod tabs;
pub(crate) use tabs::render_tabs;

pub(crate) use bindings::render_bindings;
pub(crate) use mode::{logical_extent, render_indicator, render_quit_notice};
pub(crate) use switcher::render_switcher;

pub(super) fn render_bar(
    content: &ConfigErrorBarContent,
    style: &sweets_config::NotifyConfig,
    output: OutputSpec,
) -> Result<RenderedOverlay, String> {
    validate_output(&output)?;
    let raster_scale = output.scale.ceil().clamp(1.0, f64::from(MAX_RASTER_SCALE)) as i32;
    let pixel_width = output
        .size
        .w
        .checked_mul(raster_scale)
        .ok_or_else(|| format!("output {} notification width overflowed", output.name))?;
    let maximum_height = maximum_bar_height(output.size.h)
        .checked_mul(raster_scale)
        .ok_or_else(|| format!("output {} notification height overflowed", output.name))?;
    let mut measured = measure(content, style, pixel_width, maximum_height, raster_scale)?;
    let height = logical_extent(measured.pixel_height, raster_scale);
    // whole logical rows keep bottom placement flush at fractional output scales
    measured.pixel_height = height * raster_scale;
    validate_allocation(pixel_width, measured.pixel_height, &output.name)?;

    let surface = ImageSurface::create(Format::ARgb32, pixel_width, measured.pixel_height)
        .map_err(|error| format!("creating notification surface for {}: {error}", output.name))?;
    let context = Context::new(&surface)
        .map_err(|error| format!("creating notification context for {}: {error}", output.name))?;
    paint(&context, &measured, style)?;
    drop(context);
    surface.flush();
    let pixels = surface
        .take_data()
        .map_err(|error| format!("reading notification pixels for {}: {error}", output.name))?
        .to_vec();

    let offset = match style.position() {
        sweets_config::NotifyPosition::Top => 0,
        sweets_config::NotifyPosition::Bottom => (output.size.h - height).max(0),
    };
    Ok(RenderedOverlay {
        output_name: output.name,
        location: output.location + smithay::utils::Point::from((0, offset)),
        pixel_size: Size::from((pixel_width, measured.pixel_height)),
        buffer_scale: raster_scale,
        pixels,
    })
}

fn paint(
    context: &Context,
    measured: &MeasuredBar,
    style: &sweets_config::NotifyConfig,
) -> Result<(), String> {
    context.set_operator(Operator::Source);
    set_source(context, style.background().channels(), 1.0);
    context
        .paint()
        .map_err(|error| format!("painting notification background: {error}"))?;
    set_source(context, style.accent().channels(), 1.0);
    context.rectangle(
        0.0,
        0.0,
        f64::from(ACCENT_WIDTH * measured.scale),
        f64::from(measured.pixel_height),
    );
    context
        .fill()
        .map_err(|error| format!("painting notification accent: {error}"))?;
    context.set_operator(Operator::Over);

    let x = measured.text_x;
    let mut y = PADDING * measured.scale;
    let title_height = measured.title.pixel_size().1.max(1);
    show(
        context,
        &measured.title,
        x,
        y + (measured.title_row_height - title_height) / 2,
        style.text().channels(),
        1.0,
    );
    let badge_x = x + measured.text_width - measured.badge_box_width;
    let hint_height = measured.hint.pixel_size().1.max(1);
    show(
        context,
        &measured.hint,
        measured.hint_x,
        y + (measured.title_row_height - hint_height) / 2,
        style.text().channels(),
        0.62,
    );
    paint_badge(context, measured, style, badge_x, y)?;
    y += measured.title_row_height;

    if let Some(source) = &measured.source {
        y += ROW_GAP * measured.scale;
        show(context, source, x, y, style.text().channels(), 0.95);
        y += source.pixel_size().1.max(1);
    }

    y += ROW_GAP * measured.scale;
    let panel_height = measured.message_height + PANEL_PADDING * 2 * measured.scale;
    paint_message_panel(context, measured, style, x, y, panel_height)?;
    show(
        context,
        &measured.message,
        x + PANEL_PADDING * measured.scale,
        y + PANEL_PADDING * measured.scale,
        style.text().channels(),
        1.0,
    );
    y += panel_height;

    if let Some(path) = &measured.path {
        y += ROW_GAP * measured.scale;
        show(context, path, x, y, style.text().channels(), 0.68);
    }

    Ok(())
}

fn paint_badge(
    context: &Context,
    measured: &MeasuredBar,
    style: &sweets_config::NotifyConfig,
    x: i32,
    y: i32,
) -> Result<(), String> {
    let box_y = y + (measured.title_row_height - measured.badge_box_height) / 2;
    set_source(context, style.accent().channels(), 0.18);
    context.rectangle(
        f64::from(x),
        f64::from(box_y),
        f64::from(measured.badge_box_width),
        f64::from(measured.badge_box_height),
    );
    context
        .fill()
        .map_err(|error| format!("painting notification badge: {error}"))?;
    let badge_height = measured.badge.pixel_size().1.max(1);
    show(
        context,
        &measured.badge,
        x + BADGE_HORIZONTAL_PADDING * measured.scale,
        box_y + (measured.badge_box_height - badge_height) / 2,
        style.text().channels(),
        0.95,
    );
    Ok(())
}

fn paint_message_panel(
    context: &Context,
    measured: &MeasuredBar,
    style: &sweets_config::NotifyConfig,
    x: i32,
    y: i32,
    height: i32,
) -> Result<(), String> {
    set_source(context, style.accent().channels(), 0.12);
    context.rectangle(
        f64::from(x),
        f64::from(y),
        f64::from(measured.text_width),
        f64::from(height),
    );
    context
        .fill()
        .map_err(|error| format!("painting notification message panel: {error}"))?;
    set_source(context, style.accent().channels(), 0.5);
    context.set_line_width(f64::from(measured.scale));
    let inset = f64::from(measured.scale) / 2.0;
    context.rectangle(
        f64::from(x) + inset,
        f64::from(y) + inset,
        f64::from(measured.text_width - measured.scale).max(0.0),
        f64::from(height - measured.scale).max(0.0),
    );
    context
        .stroke()
        .map_err(|error| format!("stroking notification message panel: {error}"))?;
    Ok(())
}

pub(super) fn show(context: &Context, layout: &Layout, x: i32, y: i32, color: [u8; 4], alpha: f64) {
    context.move_to(f64::from(x), f64::from(y));
    set_source(context, color, alpha);
    pangocairo::functions::show_layout(context, layout);
}

pub(super) fn validate_output(output: &OutputSpec) -> Result<(), String> {
    if output.size.w <= 0 || output.size.h <= 0 || !output.scale.is_finite() || output.scale <= 0.0
    {
        return Err(format!(
            "output {} has invalid notification geometry",
            output.name
        ));
    }
    Ok(())
}

fn maximum_bar_height(output_height: i32) -> i32 {
    let preferred = output_height.saturating_mul(2) / 3;
    preferred.clamp(1, 1024).min(output_height)
}

pub(super) fn validate_allocation(
    width: i32,
    height: i32,
    output_name: &str,
) -> Result<(), String> {
    let bytes = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| format!("output {output_name} notification allocation overflowed"))?;
    if bytes > MAX_BUFFER_BYTES {
        return Err(format!(
            "output {output_name} notification buffer exceeds {} MiB",
            MAX_BUFFER_BYTES / 1024 / 1024
        ));
    }
    Ok(())
}

pub(super) fn set_source(context: &Context, channels: [u8; 4], alpha: f64) {
    let channel = |value| f64::from(value) / 255.0;
    context.set_source_rgba(
        channel(channels[0]),
        channel(channels[1]),
        channel(channels[2]),
        channel(channels[3]) * alpha,
    );
}

#[cfg(test)]
mod tests;
