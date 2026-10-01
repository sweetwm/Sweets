use super::{
    layout::{scaled_font, single_line_layout},
    set_source,
};
use crate::notify::tabs::{TabRasterRequest, TabRasterResult, TabsRequest, TabsResult};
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
    let padding = (6 * key.scale).min(width / 2);
    let icon_edge = (height - 8 * key.scale).max(0).min(32 * key.scale);
    let icon_width = if request.icon.is_some() && width > icon_edge + padding * 3 && icon_edge > 0 {
        icon_edge + padding
    } else {
        0
    };
    let text_width = (width - padding * 2 - icon_width).max(1);
    let layout = single_line_layout(
        &context,
        &key.title,
        &scaled_font(&key.font, key.scale),
        text_width,
        EllipsizeMode::End,
    );
    let (_, text_height) = layout.pixel_size();
    if key.align == sweets_config::TabAlign::Center && icon_width == 0 {
        layout.set_alignment(Alignment::Center);
    }
    let x = if key.align == sweets_config::TabAlign::Center && icon_width > 0 {
        padding + (text_width - layout.pixel_size().0).max(0) / 2
    } else {
        padding
    };
    if icon_width > 0
        && let Some(icon) = &request.icon
    {
        super::switcher::icon::paint(&context, icon, x, (height - icon_edge) / 2, icon_edge)?;
    }
    set_source(&context, key.color.channels(), 1.0);
    context.move_to(
        f64::from(x + icon_width),
        f64::from((height - text_height) / 2),
    );
    pangocairo::functions::show_layout(&context, &layout);
    drop(context);
    surface.flush();
    Ok(surface.take_data().map_err(error)?.to_vec())
}

fn error(cause: impl std::fmt::Display) -> String {
    format!("drawing tab text: {cause}")
}
