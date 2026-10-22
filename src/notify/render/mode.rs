use pangocairo::{
    cairo::{Context, Format, ImageSurface, Operator},
    pango::{EllipsizeMode, Weight},
};
use smithay::utils::{Logical, Point, Size};
use sweets_config::ModeIndicatorConfig;

use super::{
    layout::{scaled_font, single_line_layout, weighted_resized_font},
    set_source, show, validate_allocation, validate_output,
};
use crate::notify::{
    ModeIndicatorContent,
    worker::{IndicatorOutputSpec, OutputSpec, RenderedOverlay},
};

const HORIZONTAL_PADDING: i32 = 14;
const VERTICAL_PADDING: i32 = 7;
const ACCENT_WIDTH: i32 = 3;
const ACCENT_GAP: i32 = 9;
/// share of an output's logical width the pill may occupy before its name is
/// ellipsized, so a long mode name cannot span the screen
const MAX_WIDTH_SHARE: i32 = 3;
const MAX_RASTER_SCALE: i32 = 4;

/// rasterizes the binding-mode pill against an unoccupied output edge
pub(crate) fn render_indicator(
    content: &ModeIndicatorContent,
    style: &ModeIndicatorConfig,
    output: IndicatorOutputSpec,
) -> Result<RenderedOverlay, String> {
    validate_output(&output.output)?;
    render_indicator_in_area(content, style, output.available())
}

fn render_indicator_in_area(
    content: &ModeIndicatorContent,
    style: &ModeIndicatorConfig,
    output: OutputSpec,
) -> Result<RenderedOverlay, String> {
    let raster_scale = output.scale.ceil().clamp(1.0, f64::from(MAX_RASTER_SCALE)) as i32;
    let maximum_text_width = output
        .size
        .w
        .saturating_mul(raster_scale)
        .saturating_div(MAX_WIDTH_SHARE)
        .max(1);

    let measure_surface = ImageSurface::create(Format::ARgb32, 1, 1)
        .map_err(|error| format!("creating mode-indicator measurement surface: {error}"))?;
    let measure_context = Context::new(&measure_surface)
        .map_err(|error| format!("creating mode-indicator measurement context: {error}"))?;
    let font = weighted_resized_font(&scaled_font(style.font(), raster_scale), Weight::Bold, 1.0);
    let name = single_line_layout(
        &measure_context,
        &content.name,
        &font,
        maximum_text_width,
        EllipsizeMode::End,
    );
    let (text_width, text_height) = name.pixel_size();
    drop(measure_context);

    let pixel_width = text_width
        .max(1)
        .saturating_add((HORIZONTAL_PADDING * 2 + ACCENT_WIDTH + ACCENT_GAP) * raster_scale);
    let pixel_height = text_height
        .max(1)
        .saturating_add(VERTICAL_PADDING * 2 * raster_scale);
    validate_allocation(pixel_width, pixel_height, &output.name)?;

    let surface =
        ImageSurface::create(Format::ARgb32, pixel_width, pixel_height).map_err(|error| {
            format!(
                "creating mode-indicator surface for {}: {error}",
                output.name
            )
        })?;
    let context = Context::new(&surface).map_err(|error| {
        format!(
            "creating mode-indicator context for {}: {error}",
            output.name
        )
    })?;
    context.set_operator(Operator::Source);
    set_source(&context, style.background().channels(), 1.0);
    context
        .paint()
        .map_err(|error| format!("painting the mode indicator: {error}"))?;
    set_source(&context, style.accent().channels(), 1.0);
    context.rectangle(
        0.0,
        0.0,
        f64::from(ACCENT_WIDTH * raster_scale),
        f64::from(pixel_height),
    );
    context
        .fill()
        .map_err(|error| format!("painting the mode-indicator accent: {error}"))?;
    context.set_operator(Operator::Over);
    show(
        &context,
        &name,
        (ACCENT_WIDTH + ACCENT_GAP + HORIZONTAL_PADDING) * raster_scale,
        (pixel_height - text_height.max(1)) / 2,
        style.text().channels(),
        1.0,
    );
    drop(context);
    surface.flush();
    let pixels = surface
        .take_data()
        .map_err(|error| format!("reading mode-indicator pixels for {}: {error}", output.name))?
        .to_vec();

    let logical = Size::<i32, Logical>::from((
        logical_extent(pixel_width, raster_scale),
        logical_extent(pixel_height, raster_scale),
    ));
    Ok(RenderedOverlay {
        output_name: output.name,
        location: place(style, output.location, output.size, logical),
        pixel_size: Size::from((pixel_width, pixel_height)),
        buffer_scale: raster_scale,
        pixels,
    })
}

/// centers the quit notice in the area left by the error bar
pub(crate) fn render_quit_notice(
    content: &ModeIndicatorContent,
    style: &ModeIndicatorConfig,
    output: IndicatorOutputSpec,
) -> Result<RenderedOverlay, String> {
    validate_output(&output.output)?;
    let output = output.available();
    let origin = output.location;
    let size = output.size;
    let mut rendered = render_indicator_in_area(content, style, output)?;
    let width = logical_extent(rendered.pixel_size.w, rendered.buffer_scale);
    let height = logical_extent(rendered.pixel_size.h, rendered.buffer_scale);
    let x = (size.w - width).max(0) / 2;
    let y = (size.h - height).max(0) / 2;
    rendered.location = origin + Point::from((x, y));
    Ok(rendered)
}

/// rounds a physical extent up into its logical one. The raster scale is at
/// least one, so the division is always defined
pub(crate) fn logical_extent(pixels: i32, raster_scale: i32) -> i32 {
    let scale = raster_scale.max(1);
    (pixels.saturating_add(scale - 1)) / scale
}

/// anchors the pill inside its output, clamped so a margin or an error bar
/// larger than the output cannot push it off screen
fn place(
    style: &ModeIndicatorConfig,
    origin: Point<i32, Logical>,
    output: Size<i32, Logical>,
    indicator: Size<i32, Logical>,
) -> Point<i32, Logical> {
    let position = style.position();
    let margin = style.margin();
    let free_width = (output.w - indicator.w).max(0);
    let x = (free_width as f64 * position.horizontal_bias()).round() as i32;
    let y = if position.is_top() {
        margin
    } else {
        output.h - indicator.h - margin
    };
    let y = y.clamp(0, (output.h - indicator.h).max(0));
    origin + Point::from((x.clamp(0, free_width), y))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use smithay::utils::{Point, Size};

    use super::place;

    fn style(source: &str) -> sweets_config::ModeIndicatorConfig {
        sweets_config::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
            .expect("test indicator configuration should load")
            .mode_indicator()
            .clone()
    }

    #[test]
    fn placement_anchors_each_corner_and_clears_the_config_error_bar() {
        let output = Size::from((1000, 800));
        let indicator = Size::from((200, 40));
        let origin = Point::from((1920, 0));

        let top_center = style("sweets.mode_indicator({ position = \"top_center\", margin = 10 })");
        assert_eq!(
            place(&top_center, origin, output, indicator),
            origin + Point::from((400, 10))
        );
        // a live error bar owns the top edge, so the pill sits under it
        assert_eq!(
            place(
                &top_center,
                origin + Point::from((0, 120)),
                Size::from((1000, 680)),
                indicator
            ),
            origin + Point::from((400, 130))
        );

        let bottom_right =
            style("sweets.mode_indicator({ position = \"bottom_right\", margin = 10 })");
        assert_eq!(
            place(
                &bottom_right,
                origin + Point::from((0, 120)),
                Size::from((1000, 680)),
                indicator
            ),
            origin + Point::from((800, 750))
        );

        let top_left = style("sweets.mode_indicator({ position = \"top_left\", margin = 0 })");
        assert_eq!(place(&top_left, origin, output, indicator), origin);
    }

    #[test]
    fn an_oversized_margin_or_bar_keeps_the_indicator_on_its_output() {
        let output = Size::from((1000, 800));
        let indicator = Size::from((1400, 900));
        let origin = Point::from((0, 0));

        let top = style("sweets.mode_indicator({ position = \"top_center\", margin = 512 })");
        assert_eq!(place(&top, origin, output, indicator), origin);

        let bottom = style("sweets.mode_indicator({ position = \"bottom_center\", margin = 512 })");
        assert_eq!(place(&bottom, origin, output, indicator), origin);
    }
}
