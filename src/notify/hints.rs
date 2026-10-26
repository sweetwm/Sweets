//! batched window-hint rasterization on the shared notification worker

use pangocairo::{
    cairo::{Context, Format, ImageSurface},
    pango::{Alignment, EllipsizeMode},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct HintKey {
    pub(crate) text: String,
    pub(crate) scale: i32,
}

impl HintKey {
    pub(crate) fn width(&self) -> i32 {
        16 + self.text.len() as i32 * 14
    }
}

pub(crate) struct HintsRequest {
    pub(crate) revision: u64,
    pub(crate) keys: Vec<HintKey>,
}

pub(crate) struct HintsResult {
    pub(crate) revision: u64,
    pub(crate) labels: Vec<(HintKey, Option<Vec<u8>>)>,
}

pub(crate) fn render(request: HintsRequest) -> HintsResult {
    HintsResult {
        revision: request.revision,
        labels: request
            .keys
            .into_iter()
            .map(|key| {
                let pixels = match raster(&key) {
                    Ok(pixels) => Some(pixels),
                    Err(error) => {
                        tracing::warn!(%error, "could not rasterize Overview window hint");
                        None
                    }
                };
                (key, pixels)
            })
            .collect(),
    }
}

fn raster(key: &HintKey) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let width = key.width() * key.scale;
    let height = 28 * key.scale;
    let surface = ImageSurface::create(Format::ARgb32, width, height)?;
    let context = Context::new(&surface)?;
    context.set_source_rgb(1.0, 0.85, 0.2);
    context.paint()?;
    let layout = super::render::layout::single_line_layout(
        &context,
        &key.text.to_ascii_uppercase(),
        &super::render::layout::scaled_font("monospace Bold 14", key.scale),
        width,
        EllipsizeMode::End,
    );
    layout.set_alignment(Alignment::Center);
    context.set_source_rgb(0.05, 0.05, 0.05);
    context.move_to(0.0, f64::from(height - layout.pixel_size().1) / 2.0);
    pangocairo::functions::show_layout(&context, &layout);
    drop(context);
    surface.flush();
    Ok(surface.take_data()?.to_vec())
}
