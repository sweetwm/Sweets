use pangocairo::cairo::{Context, Filter, Format, ImageSurface};

use crate::notify::SwitcherIcon;

pub(super) fn paint(
    context: &Context,
    icon: &SwitcherIcon,
    x: i32,
    y: i32,
    edge: i32,
) -> Result<(), String> {
    let source = surface(icon)?;
    let factor = f64::from(edge) / f64::from(icon.edge);
    context.save().map_err(error)?;
    context.translate(f64::from(x), f64::from(y));
    context.scale(factor, factor);
    context
        .set_source_surface(&source, 0.0, 0.0)
        .map_err(error)?;
    context.source().set_filter(Filter::Good);
    context.rectangle(0.0, 0.0, f64::from(icon.edge), f64::from(icon.edge));
    context.fill().map_err(error)?;
    context.restore().map_err(error)
}

fn surface(icon: &SwitcherIcon) -> Result<ImageSurface, String> {
    let edge = usize::try_from(icon.edge).map_err(|_| "icon edge is negative".to_owned())?;
    let stride = Format::ARgb32
        .stride_for_width(icon.edge.max(0) as u32)
        .map_err(error)?;
    let row_bytes = usize::try_from(stride).map_err(|_| "icon stride is negative".to_owned())?;
    let mut data = vec![0u8; row_bytes * edge];
    for row in 0..edge {
        for column in 0..edge {
            let source = (row * edge + column) * 4;
            let target = row * row_bytes + column * 4;
            let Some(pixel) = icon.pixels.get(source..source + 4) else {
                return Err("icon pixels are shorter than the declared edge".to_owned());
            };
            data[target] = pixel[2];
            data[target + 1] = pixel[1];
            data[target + 2] = pixel[0];
            data[target + 3] = pixel[3];
        }
    }
    ImageSurface::create_for_data(data, Format::ARgb32, icon.edge, icon.edge, stride).map_err(error)
}

fn error(cause: impl std::fmt::Display) -> String {
    format!("drawing a switcher icon: {cause}")
}
