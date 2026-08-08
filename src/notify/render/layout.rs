use pangocairo::{
    cairo::{Context, Format, ImageSurface},
    pango::{self, EllipsizeMode, FontDescription, Layout, Weight, WrapMode},
};

use crate::notify::ConfigErrorBarContent;

pub(super) const PADDING: i32 = 12;
pub(super) const ACCENT_WIDTH: i32 = 4;
pub(super) const ROW_GAP: i32 = 6;
const TITLE_BADGE_GAP: i32 = 12;
pub(super) const PANEL_PADDING: i32 = 8;
pub(super) const BADGE_HORIZONTAL_PADDING: i32 = 7;
const BADGE_VERTICAL_PADDING: i32 = 3;
const MAX_MESSAGE_LINES: i32 = 5;
const MIN_FONT_PIXELS: f64 = 6.0;
const MAX_FONT_PIXELS: f64 = 72.0;

pub(super) struct MeasuredBar {
    pub(super) pixel_height: i32,
    pub(super) scale: i32,
    pub(super) text_x: i32,
    pub(super) text_width: i32,
    pub(super) title: Layout,
    pub(super) badge: Layout,
    pub(super) source: Option<Layout>,
    pub(super) message: Layout,
    pub(super) path: Option<Layout>,
    pub(super) hint: Layout,
    pub(super) title_row_height: i32,
    pub(super) badge_box_width: i32,
    pub(super) badge_box_height: i32,
    pub(super) message_height: i32,
}

pub(super) fn measure(
    content: &ConfigErrorBarContent,
    style: &sweets_config::NotifyConfig,
    pixel_width: i32,
    maximum_height: i32,
    scale: i32,
) -> Result<MeasuredBar, String> {
    let surface = ImageSurface::create(Format::ARgb32, 1, 1)
        .map_err(|error| format!("creating notification measurement surface: {error}"))?;
    let context = Context::new(&surface)
        .map_err(|error| format!("creating notification measurement context: {error}"))?;
    let text_x = (ACCENT_WIDTH + PADDING) * scale;
    let text_width = pixel_width
        .saturating_sub((PADDING * 2 + ACCENT_WIDTH) * scale)
        .max(1);
    let font = scaled_font(style.font(), scale);
    let title_font = weighted_resized_font(&font, Weight::Bold, 1.05);
    let source_font = weighted_resized_font(&font, Weight::Bold, 0.95);
    let small_font = weighted_resized_font(&font, Weight::Normal, 0.85);
    let badge_font = weighted_resized_font(&font, Weight::Bold, 0.82);

    let badge = single_line_layout(
        &context,
        content.badge,
        &badge_font,
        text_width,
        EllipsizeMode::End,
    );
    let badge_box_width = (badge.pixel_size().0 + BADGE_HORIZONTAL_PADDING * 2 * scale)
        .min(text_width)
        .max(1);
    let badge_box_height = (badge.pixel_size().1 + BADGE_VERTICAL_PADDING * 2 * scale).max(1);
    let title_width = text_width
        .saturating_sub(badge_box_width + TITLE_BADGE_GAP * scale)
        .max(1);
    let title = single_line_layout(
        &context,
        "Sweets configuration error",
        &title_font,
        title_width,
        EllipsizeMode::End,
    );
    let title_row_height = title.pixel_size().1.max(badge_box_height).max(1);
    let source = content.source.as_deref().map(|source| {
        single_line_layout(
            &context,
            source,
            &source_font,
            text_width,
            EllipsizeMode::End,
        )
    });
    let path = content.path.as_deref().map(|path| {
        single_line_layout(
            &context,
            path,
            &small_font,
            text_width,
            EllipsizeMode::Middle,
        )
    });
    let hint = single_line_layout(
        &context,
        "Fix the configuration to clear · MOD+Shift+E dismisses",
        &small_font,
        text_width,
        EllipsizeMode::End,
    );

    let line_probe = text_layout(&context, "Ag", &font, text_width);
    let line_height = line_probe.pixel_size().1.max(scale);
    let fixed_height = fixed_height(
        scale,
        title_row_height,
        source.as_ref(),
        path.as_ref(),
        hint.pixel_size().1.max(1),
    );
    let message_limit = line_height.saturating_mul(MAX_MESSAGE_LINES);
    let message_height_limit = maximum_height
        .saturating_sub(fixed_height)
        .clamp(scale, message_limit.max(scale));
    let message_width = text_width.saturating_sub(PANEL_PADDING * 2 * scale).max(1);
    let message = text_layout(&context, &content.message, &font, message_width);
    message.set_height(message_height_limit.saturating_mul(pango::SCALE));
    message.set_ellipsize(EllipsizeMode::End);
    let message_height = message.pixel_size().1.clamp(1, message_height_limit);
    let pixel_height = fixed_height
        .saturating_add(message_height)
        .min(maximum_height)
        .max(1);

    Ok(MeasuredBar {
        pixel_height,
        scale,
        text_x,
        text_width,
        title,
        badge,
        source,
        message,
        path,
        hint,
        title_row_height,
        badge_box_width,
        badge_box_height,
        message_height,
    })
}

fn fixed_height(
    scale: i32,
    title_height: i32,
    source: Option<&Layout>,
    path: Option<&Layout>,
    hint_height: i32,
) -> i32 {
    let mut height = PADDING * 2 * scale
        + title_height
        + PANEL_PADDING * 2 * scale
        + hint_height
        + ROW_GAP * 2 * scale;
    if let Some(source) = source {
        height += source.pixel_size().1.max(1) + ROW_GAP * scale;
    }
    if let Some(path) = path {
        height += path.pixel_size().1.max(1) + ROW_GAP * scale;
    }
    height
}

fn text_layout(context: &Context, text: &str, font: &FontDescription, width: i32) -> Layout {
    let layout = pangocairo::functions::create_layout(context);
    layout.set_font_description(Some(font));
    layout.set_width(width.saturating_mul(pango::SCALE));
    layout.set_wrap(WrapMode::WordChar);
    layout.set_text(text);
    layout
}

fn single_line_layout(
    context: &Context,
    text: &str,
    font: &FontDescription,
    width: i32,
    ellipsize: EllipsizeMode,
) -> Layout {
    let layout = text_layout(context, text, font, width);
    layout.set_single_paragraph_mode(true);
    layout.set_height(-1);
    layout.set_ellipsize(ellipsize);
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

fn weighted_resized_font(font: &FontDescription, weight: Weight, factor: f64) -> FontDescription {
    let mut resized = font.clone();
    resized.set_weight(weight);
    resized.set_absolute_size(f64::from(font.size()) * factor);
    resized
}
