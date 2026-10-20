use pangocairo::{
    cairo::{Context, Format, ImageSurface},
    pango::{Alignment, EllipsizeMode},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct NumberKey {
    pub(crate) number: u8,
    pub(crate) scale: i32,
}

pub(crate) struct NumbersRequest {
    pub(crate) revision: u64,
    pub(crate) keys: Vec<NumberKey>,
}

pub(crate) struct NumbersResult {
    pub(crate) revision: u64,
    pub(crate) labels: Vec<(NumberKey, Option<Vec<u8>>)>,
}

pub(crate) fn render(request: NumbersRequest) -> NumbersResult {
    let labels = request
        .keys
        .into_iter()
        .map(|key| {
            let pixels = match raster(key) {
                Ok(pixels) => Some(pixels),
                Err(error) => {
                    tracing::warn!(%error, number = key.number, "could not rasterize Overview number");
                    None
                }
            };
            (key, pixels)
        })
        .collect();
    NumbersResult {
        revision: request.revision,
        labels,
    }
}

fn raster(key: NumberKey) -> Result<Vec<u8>, String> {
    let draw = || -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let edge = 32 * key.scale;
        let surface = ImageSurface::create(Format::ARgb32, edge, edge)?;
        let context = Context::new(&surface)?;
        context.set_source_rgba(0.0, 0.0, 0.0, 0.75);
        context.arc(
            f64::from(edge) / 2.0,
            f64::from(edge) / 2.0,
            f64::from(edge) / 2.0,
            0.0,
            std::f64::consts::TAU,
        );
        context.fill()?;
        let layout = super::render::layout::single_line_layout(
            &context,
            &key.number.to_string(),
            &super::render::layout::scaled_font("sans Bold 12", key.scale),
            edge,
            EllipsizeMode::End,
        );
        layout.set_alignment(Alignment::Center);
        context.set_source_rgb(1.0, 1.0, 1.0);
        context.move_to(0.0, f64::from(edge - layout.pixel_size().1) / 2.0);
        pangocairo::functions::show_layout(&context, &layout);
        drop(context);
        surface.flush();
        Ok(surface.take_data()?.to_vec())
    };
    draw().map_err(|error| error.to_string())
}
