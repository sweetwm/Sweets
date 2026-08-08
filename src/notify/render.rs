use pangocairo::{
    cairo::{Context, Format, ImageSurface, Operator},
    pango::{self, EllipsizeMode, FontDescription, Layout, Weight, WrapMode},
};
use smithay::utils::Size;

use super::worker::{OutputSpec, RenderedBar};

const PADDING: i32 = 10;
const ACCENT_WIDTH: i32 = 4;
const TEXT_GAP: i32 = 4;
const MAX_BUFFER_BYTES: usize = 64 * 1024 * 1024;
const MAX_RASTER_SCALE: i32 = 4;
const MIN_FONT_PIXELS: f64 = 6.0;
const MAX_FONT_PIXELS: f64 = 72.0;

pub(super) fn render_bar(
    message: &str,
    style: &sweets_config::NotifyConfig,
    output: OutputSpec,
) -> Result<RenderedBar, String> {
    if output.size.w <= 0 || output.size.h <= 0 || !output.scale.is_finite() || output.scale <= 0.0
    {
        return Err(format!(
            "output {} has invalid notification geometry",
            output.name
        ));
    }
    let raster_scale = output.scale.ceil().clamp(1.0, f64::from(MAX_RASTER_SCALE)) as i32;
    let pixel_width = output
        .size
        .w
        .checked_mul(raster_scale)
        .ok_or_else(|| format!("output {} notification width overflowed", output.name))?;
    let maximum_height = maximum_bar_height(output.size.h)
        .checked_mul(raster_scale)
        .ok_or_else(|| format!("output {} notification height overflowed", output.name))?;
    let padding = PADDING * raster_scale;
    let gap = TEXT_GAP * raster_scale;
    let text_width = pixel_width
        .saturating_sub((PADDING * 2 + ACCENT_WIDTH) * raster_scale)
        .max(1);

    let measure_surface = ImageSurface::create(Format::ARgb32, 1, 1)
        .map_err(|error| format!("creating notification measurement surface: {error}"))?;
    let measure = Context::new(&measure_surface)
        .map_err(|error| format!("creating notification measurement context: {error}"))?;
    let font = scaled_font(style.font(), raster_scale);
    let mut title_font = font.clone();
    title_font.set_weight(Weight::Bold);
    let title = layout(
        &measure,
        "Sweets configuration error",
        &title_font,
        text_width,
    );
    let hint = layout(
        &measure,
        "Fix the configuration to clear this bar · MOD+Shift+E dismisses it",
        &font,
        text_width,
    );
    let title_height = title.pixel_size().1.max(1);
    let hint_height = hint.pixel_size().1.max(1);
    let fixed_height = padding * 2 + title_height + hint_height + gap * 2;
    let message_height = maximum_height
        .saturating_sub(fixed_height)
        .max(raster_scale);
    let message_layout = layout(&measure, message, &font, text_width);
    message_layout.set_height(message_height.saturating_mul(pango::SCALE));
    message_layout.set_ellipsize(EllipsizeMode::End);
    let measured_message_height = message_layout.pixel_size().1.clamp(1, message_height);
    let pixel_height = (fixed_height + measured_message_height)
        .min(maximum_height)
        .max(1);
    validate_allocation(pixel_width, pixel_height, &output.name)?;

    drop(message_layout);
    drop(hint);
    drop(title);
    drop(measure);
    drop(measure_surface);

    let surface = ImageSurface::create(Format::ARgb32, pixel_width, pixel_height)
        .map_err(|error| format!("creating notification surface for {}: {error}", output.name))?;
    {
        let context = Context::new(&surface).map_err(|error| {
            format!("creating notification context for {}: {error}", output.name)
        })?;
        context.set_operator(Operator::Source);
        set_source(&context, style.background().channels(), 1.0);
        context
            .paint()
            .map_err(|error| format!("painting notification background: {error}"))?;
        set_source(&context, style.accent().channels(), 1.0);
        context.rectangle(
            0.0,
            0.0,
            f64::from(ACCENT_WIDTH * raster_scale),
            f64::from(pixel_height),
        );
        context
            .fill()
            .map_err(|error| format!("painting notification accent: {error}"))?;
        context.set_operator(Operator::Over);

        let x = f64::from((ACCENT_WIDTH + PADDING) * raster_scale);
        let mut y = f64::from(padding);
        let title = layout(
            &context,
            "Sweets configuration error",
            &title_font,
            text_width,
        );
        context.move_to(x, y);
        set_source(&context, style.text().channels(), 1.0);
        pangocairo::functions::show_layout(&context, &title);
        y += f64::from(title_height + gap);

        let message_layout = layout(&context, message, &font, text_width);
        message_layout.set_height(message_height.saturating_mul(pango::SCALE));
        message_layout.set_ellipsize(EllipsizeMode::End);
        context.move_to(x, y);
        pangocairo::functions::show_layout(&context, &message_layout);
        y += f64::from(measured_message_height + gap);

        let hint = layout(
            &context,
            "Fix the configuration to clear this bar · MOD+Shift+E dismisses it",
            &font,
            text_width,
        );
        context.move_to(x, y);
        set_source(&context, style.text().channels(), 0.65);
        pangocairo::functions::show_layout(&context, &hint);
    }
    surface.flush();
    let pixels = surface
        .take_data()
        .map_err(|error| format!("reading notification pixels for {}: {error}", output.name))?
        .to_vec();

    Ok(RenderedBar {
        output_name: output.name,
        location: output.location,
        pixel_size: Size::from((pixel_width, pixel_height)),
        buffer_scale: raster_scale,
        pixels,
    })
}

fn layout(context: &Context, text: &str, font: &FontDescription, width: i32) -> Layout {
    let layout = pangocairo::functions::create_layout(context);
    layout.set_font_description(Some(font));
    layout.set_width(width.saturating_mul(pango::SCALE));
    layout.set_wrap(WrapMode::WordChar);
    layout.set_text(text);
    layout
}

fn scaled_font(description: &str, raster_scale: i32) -> FontDescription {
    let mut font = FontDescription::from_string(description);
    let logical_size = if font.size() > 0 {
        f64::from(font.size()) / f64::from(pango::SCALE)
    } else {
        10.0
    }
    .clamp(MIN_FONT_PIXELS, MAX_FONT_PIXELS);
    font.set_absolute_size(logical_size * f64::from(raster_scale) * f64::from(pango::SCALE));
    font
}

fn maximum_bar_height(output_height: i32) -> i32 {
    let preferred = output_height.saturating_mul(2) / 3;
    preferred.clamp(1, 1024).min(output_height)
}

fn validate_allocation(width: i32, height: i32, output_name: &str) -> Result<(), String> {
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

fn set_source(context: &Context, channels: [u8; 4], alpha: f64) {
    let channel = |value| f64::from(value) / 255.0;
    context.set_source_rgba(
        channel(channels[0]),
        channel(channels[1]),
        channel(channels[2]),
        channel(channels[3]) * alpha,
    );
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Point, Size};

    use super::{MAX_BUFFER_BYTES, render_bar};
    use crate::notify::worker::OutputSpec;

    #[test]
    fn rasterizes_a_fractional_scale_bar_within_the_allocation_bound() {
        let rendered = render_bar(
            "invalid.lua:3: expected '}'",
            &sweets_config::NotifyConfig::default(),
            OutputSpec {
                name: "test".to_owned(),
                location: Point::from((100, 200)),
                size: Size::from((1280, 720)),
                scale: 1.5,
            },
        )
        .expect("ordinary notification should rasterize");

        assert_eq!(rendered.buffer_scale, 2);
        assert_eq!(rendered.pixel_size.w, 2560);
        assert!(rendered.pixel_size.h > 0 && rendered.pixel_size.h <= 1440);
        assert_eq!(
            rendered.pixels.len(),
            (rendered.pixel_size.w * rendered.pixel_size.h * 4) as usize
        );
        assert!(rendered.pixels.len() <= MAX_BUFFER_BYTES);
    }
}
