use super::TileProjection;
use crate::layout::LayoutRect;
use smithay::utils::{Logical, Physical, Point, Rectangle};

pub(crate) fn strip(
    work: LayoutRect,
    bounds: LayoutRect,
    output_scale: f64,
    sources: &[LayoutRect],
    config: sweets_config::OverviewConfig,
    position: f64,
) -> Vec<TileProjection> {
    if sources.is_empty()
        || work.size.0 <= 0
        || work.size.1 <= 0
        || bounds.size.0 <= 0
        || bounds.size.1 <= 0
        || !output_scale.is_finite()
        || output_scale <= 0.0
        || !position.is_finite()
    {
        return Vec::new();
    }
    let width = f64::from(work.size.0);
    let height = f64::from(work.size.1);
    let gap = f64::from(config.gap()).min(width / 3.0).min(height / 3.0);
    let zoom = config
        .max_scale()
        .min((width - gap * 2.0) / f64::from(bounds.size.0))
        .min((height - gap * 2.0) / f64::from(bounds.size.1));
    let slot = (
        f64::from(bounds.size.0) * zoom,
        f64::from(bounds.size.1) * zoom,
    );
    let position = position.clamp(0.0, sources.len().saturating_sub(1) as f64);
    let x = f64::from(work.location.0 - bounds.location.0) + (width - slot.0) / 2.0;
    sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let y = f64::from(work.location.1 - bounds.location.1)
                + (height - slot.1) / 2.0
                + (index as f64 - position) * (slot.1 + gap);
            let start: Point<i32, Physical> =
                Point::<f64, Logical>::from((x, y)).to_physical_precise_round(output_scale);
            let end = Point::<f64, Logical>::from((x + slot.0, y + slot.1))
                .to_physical_precise_round(output_scale);
            let size = (end - start).to_size();
            let tile = Rectangle::new(start, (size.w.max(1), size.h.max(1)).into());
            let mut projection = TileProjection::fitted(*source, tile, bounds, output_scale)
                .with_max_scale(config.max_scale());
            projection.viewport = Some(Rectangle::new(work.location.into(), work.size.into()));
            projection
        })
        .collect()
}
