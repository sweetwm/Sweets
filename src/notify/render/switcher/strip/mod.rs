use pangocairo::{
    cairo::{Context, Format, ImageSurface},
    pango::Layout,
};
use smithay::utils::{Logical, Rectangle, Size};
use sweets_config::RecentWindowsConfig;

use crate::notify::{
    SwitcherContent,
    worker::{OutputSpec, RenderedOverlay},
};

mod geometry;
mod paint;
#[cfg(test)]
mod tests;
mod text;
use geometry::Geometry;

struct Panel {
    scale: i32,
    geometry: Geometry,
    size: Size<i32, Logical>,
    tile_height: i32,
    icon_edge: i32,
    caption_y: i32,
    captions: text::Captions,
    labels: Vec<Layout>,
    preview: Option<Rectangle<i32, Logical>>,
}

pub(super) fn render(
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    output: OutputSpec,
) -> Result<(RenderedOverlay, Option<Rectangle<i32, Logical>>), String> {
    let panel = measure(content, style, &output)?;
    super::rasterize(
        output,
        panel.scale,
        panel.size.upscale(panel.scale),
        panel.preview,
        |context| paint::paint(context, content, style, &panel),
    )
}

fn measure(
    content: &SwitcherContent,
    style: &RecentWindowsConfig,
    output: &OutputSpec,
) -> Result<Panel, String> {
    let scale = output
        .scale
        .ceil()
        .clamp(1.0, f64::from(super::MAX_RASTER_SCALE)) as i32;
    let limit = Size::<i32, Logical>::from((
        (output.size.w * 9 / 10).max(1),
        (output.size.h * 4 / 5).max(1),
    ));
    let preview_enabled = content.preview.is_some() && output.size.w >= 480 && output.size.h >= 200;
    let geometry = Geometry::new(
        content.rows.len(),
        content.selected,
        limit.w,
        if style.icon_size() == 0 {
            120
        } else {
            style.icon_size() + 20
        },
        if preview_enabled { 384.min(limit.w) } else { 0 },
    );
    let surface = ImageSurface::create(Format::ARgb32, 1, 1)
        .map_err(|error| format!("creating icon-strip measurement surface: {error}"))?;
    let context = Context::new(&surface)
        .map_err(|error| format!("creating icon-strip measurement context: {error}"))?;
    let captions = text::captions(
        &context,
        content,
        style,
        scale,
        (geometry.width - geometry.padding * 2).max(1) * scale,
    );
    let wanted_height = if style.icon_size() == 0 {
        captions.title_height + 20
    } else {
        style.icon_size() + 20
    };
    let tile_height =
        wanted_height.min((limit.h - captions.height - 12 - geometry.padding * 2).max(1));
    let inset = 10.min(geometry.tile_width / 4).min(tile_height / 4);
    let icon_edge = style
        .icon_size()
        .min((geometry.tile_width - inset * 2).min(tile_height - inset * 2))
        .max(0);
    let labels = text::labels(
        &context,
        content,
        style,
        scale,
        (geometry.tile_width - inset * 2).max(1) * scale,
        icon_edge,
    );
    let caption_y = geometry.padding + tile_height + 12;
    let base_height = caption_y + captions.height + geometry.padding;
    let preview_height = (limit.h - base_height - 12).min((output.size.h / 3).min(240));
    let preview = (preview_enabled && preview_height >= 48).then(|| {
        let width = 360.min((geometry.width - geometry.padding * 2).max(1));
        Rectangle::new(
            ((geometry.width - width) / 2, base_height).into(),
            (width, preview_height).into(),
        )
    });
    let size = Size::from((
        geometry.width,
        (base_height + preview.map_or(0, |area| area.size.h + 12)).min(limit.h),
    ));
    let preview = preview.and_then(|area| {
        super::preview::fit_inside_panel(
            area.upscale(scale),
            size.upscale(scale),
            style.corner_radius() * scale,
            scale,
        )
    });
    Ok(Panel {
        scale,
        geometry,
        size,
        tile_height,
        icon_edge,
        caption_y,
        captions,
        labels,
        preview,
    })
}
