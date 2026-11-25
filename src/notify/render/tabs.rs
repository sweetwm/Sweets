use super::{
    layout::{scaled_font, single_line_layout},
    set_source,
};
use crate::notify::tabs::{TabRasterRequest, TabRasterResult, TabTitle, TabsRequest, TabsResult};
use pangocairo::{
    cairo::{Context, Format, ImageSurface},
    pango::{Alignment, EllipsizeMode},
};

pub(crate) fn render_tabs(request: TabsRequest) -> TabsResult {
    let labels = request.labels.into_iter().map(|request| {
        tracing::debug!(group = ?request.id.group, member = ?request.id.member,
            output = %request.id.output, width = request.key.width, scale = f64::from_bits(request.key.output_scale), raster_scale = request.key.scale,
            "rasterizing tab label");
        let pixels = match raster(&request) {
            Ok(pixels) => Some(pixels),
            Err(error) => { tracing::warn!(%error, "could not rasterize tab label"); None }
        };
        TabRasterResult { id: request.id, key: request.key, pixels }
    }).collect();
    TabsResult {
        revision: request.revision,
        labels,
    }
}

fn raster(request: &TabRasterRequest) -> Result<Vec<u8>, String> {
    let key = &request.key;
    let width = key.width.saturating_mul(key.scale);
    let height = key.height.saturating_mul(key.scale);
    super::validate_allocation(width, height, &request.id.output)?;
    let surface = ImageSurface::create(Format::ARgb32, width, height).map_err(error)?;
    let context = Context::new(&surface).map_err(error)?;
    if let Some(title) = &key.title {
        paint_label(&context, request, title, width, height)?;
    } else if let Some(icon) = &request.icon {
        let edge = key.icon_edge() * key.scale;
        super::switcher::icon::paint(
            &context,
            icon,
            (width - edge) / 2,
            (height - edge) / 2,
            edge,
        )?;
    }
    drop(context);
    surface.flush();
    Ok(surface.take_data().map_err(error)?.to_vec())
}

fn paint_label(
    context: &Context,
    request: &TabRasterRequest,
    title: &TabTitle,
    width: i32,
    height: i32,
) -> Result<(), String> {
    let scale = request.key.scale;
    let padding = (6 * scale).min(width / 2);
    let icon_edge = request.key.icon_edge() * scale;
    let icon_width = if request.icon.is_some() && width > icon_edge + padding * 3 && icon_edge > 0 {
        icon_edge + padding
    } else {
        0
    };
    let text_width = (width - padding * 2 - icon_width).max(1);
    let layout = single_line_layout(
        context,
        &title.text,
        &scaled_font(&title.font, scale),
        text_width,
        EllipsizeMode::End,
    );
    let (_, text_height) = layout.pixel_size();
    if title.align == sweets_config::TabAlign::Center && icon_width == 0 {
        layout.set_alignment(Alignment::Center);
    }
    let x = if title.align == sweets_config::TabAlign::Center && icon_width > 0 {
        padding + (text_width - layout.pixel_size().0).max(0) / 2
    } else {
        padding
    };
    if icon_width > 0
        && let Some(icon) = &request.icon
    {
        super::switcher::icon::paint(context, icon, x, (height - icon_edge) / 2, icon_edge)?;
    }
    set_source(context, title.color.channels(), 1.0);
    context.move_to(
        f64::from(x + icon_width),
        f64::from((height - text_height) / 2),
    );
    pangocairo::functions::show_layout(context, &layout);
    Ok(())
}

fn error(cause: impl std::fmt::Display) -> String {
    format!("drawing a tab label: {cause}")
}
