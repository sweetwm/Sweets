use smithay::utils::{Logical, Physical, Point, Rectangle};

use crate::layout::LayoutRect;

/// One uniform mapping from workspace coordinates into a physically aligned tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TileProjection {
    pub(crate) source: LayoutRect,
    pub(crate) tile: Rectangle<i32, Physical>,
    pub(crate) origin: Point<f64, Logical>,
    pub(crate) scale: f64,
    pub(crate) output_scale: f64,
    pub(crate) viewport: Option<Rectangle<i32, Logical>>,
}

impl TileProjection {
    pub(crate) fn reanchored(self, bounds: LayoutRect, output_scale: f64) -> Self {
        let mut kept = Self::fitted(self.source, self.tile, bounds, output_scale)
            .with_max_scale(self.scale * self.output_scale / output_scale);
        kept.viewport = self.viewport.map(|clip| {
            let inset = Point::<f64, Logical>::from((
                (f64::from(self.tile.size.w) / self.output_scale
                    - f64::from(self.source.size.0) * self.scale)
                    / 2.0,
                (f64::from(self.tile.size.h) / self.output_scale
                    - f64::from(self.source.size.1) * self.scale)
                    / 2.0,
            ));
            let old_origin =
                self.origin - self.tile.loc.to_f64().to_logical(self.output_scale) - inset;
            let ratio = self.output_scale / output_scale;
            let location = Point::from(bounds.location).to_f64()
                + (clip.loc.to_f64() - old_origin).upscale(ratio);
            Rectangle::new(
                location.to_i32_round(),
                clip.size.to_f64().upscale(ratio).to_i32_round(),
            )
            .intersection(Rectangle::new(bounds.location.into(), bounds.size.into()))
            .unwrap_or_default()
        });
        kept
    }

    pub(crate) fn with_max_scale(mut self, maximum: f64) -> Self {
        let scale = self.scale.min(maximum);
        self.origin += Point::<f64, Logical>::from((
            f64::from(self.source.size.0),
            f64::from(self.source.size.1),
        ))
        .upscale((self.scale - scale) / 2.0);
        self.scale = scale;
        self
    }

    pub(crate) fn fitted(
        source: LayoutRect,
        tile: Rectangle<i32, Physical>,
        bounds: LayoutRect,
        output_scale: f64,
    ) -> Self {
        let scale = (f64::from(tile.size.w) / (output_scale * f64::from(source.size.0.max(1))))
            .min(f64::from(tile.size.h) / (output_scale * f64::from(source.size.1.max(1))));
        let origin = Point::from(bounds.location).to_f64()
            + tile.loc.to_f64().to_logical(output_scale)
            + Point::from((
                (f64::from(tile.size.w) / output_scale - f64::from(source.size.0) * scale) / 2.0,
                (f64::from(tile.size.h) / output_scale - f64::from(source.size.1) * scale) / 2.0,
            ));
        Self {
            source,
            tile,
            origin,
            scale,
            output_scale,
            viewport: None,
        }
    }

    pub(crate) fn forward(self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        self.origin + (point - Point::from(self.source.location).to_f64()).upscale(self.scale)
    }

    pub(crate) fn inverse(self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        Point::from(self.source.location).to_f64() + (point - self.origin).downscale(self.scale)
    }

    pub(crate) fn inverse_visible(self, point: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        if self
            .viewport
            .is_some_and(|clip| !clip.to_f64().contains(point))
        {
            return None;
        }
        let point = self.inverse(point);
        Rectangle::<i32, Logical>::new(self.source.location.into(), self.source.size.into())
            .to_f64()
            .contains(point)
            .then_some(point)
    }

    pub(crate) fn visibility(self, rectangle: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let source = Rectangle::new(self.source.location.into(), self.source.size.into());
        let Some(rectangle) = rectangle.intersection(source) else {
            return Rectangle::default();
        };
        let start = self.forward(rectangle.loc.to_f64());
        let end = self.forward((rectangle.loc + rectangle.size.to_point()).to_f64());
        let loc = (start.x.floor() as i32, start.y.floor() as i32);
        let projected = Rectangle::new(
            loc.into(),
            (
                (end.x.ceil() as i32 - loc.0).max(1),
                (end.y.ceil() as i32 - loc.1).max(1),
            )
                .into(),
        );
        self.viewport.map_or(projected, |clip| {
            projected.intersection(clip).unwrap_or_default()
        })
    }

    pub(crate) fn tile_logical(self, output: LayoutRect) -> Rectangle<f64, Logical> {
        Rectangle::new(
            Point::from(output.location).to_f64()
                + self.tile.loc.to_f64().to_logical(self.output_scale),
            self.tile.size.to_f64().to_logical(self.output_scale),
        )
    }
}

pub(crate) fn grid(
    work_area: LayoutRect,
    bounds: LayoutRect,
    output_scale: f64,
    sources: &[LayoutRect],
    config: sweets_config::OverviewConfig,
) -> Vec<TileProjection> {
    if sources.is_empty()
        || work_area.size.0 <= 0
        || work_area.size.1 <= 0
        || bounds.size.0 <= 0
        || bounds.size.1 <= 0
        || !output_scale.is_finite()
        || output_scale <= 0.0
    {
        return Vec::new();
    }
    let columns = if config.columns() == 0 {
        (sources.len() as f64).sqrt().ceil() as usize
    } else {
        config.columns().min(sources.len())
    };
    let rows = sources.len().div_ceil(columns);
    let width = f64::from(work_area.size.0);
    let height = f64::from(work_area.size.1);
    let gap = f64::from(config.gap())
        .min(width / (columns * 2 + 1) as f64)
        .min(height / (rows * 2 + 1) as f64);
    let zoom = config
        .max_scale()
        .min((width - (columns + 1) as f64 * gap) / (columns as f64 * f64::from(bounds.size.0)))
        .min((height - (rows + 1) as f64 * gap) / (rows as f64 * f64::from(bounds.size.1)));
    let slot = (
        f64::from(bounds.size.0) * zoom,
        f64::from(bounds.size.1) * zoom,
    );
    let grid_height = rows as f64 * slot.1 + (rows - 1) as f64 * gap;
    sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let row = index / columns;
            let row_len = columns.min(sources.len() - row * columns);
            let grid_width = row_len as f64 * slot.0 + (row_len - 1) as f64 * gap;
            let left = f64::from(work_area.location.0 - bounds.location.0)
                + (width - grid_width) / 2.0
                + (index % columns) as f64 * (slot.0 + gap);
            let top = f64::from(work_area.location.1 - bounds.location.1)
                + (height - grid_height) / 2.0
                + row as f64 * (slot.1 + gap);
            let loc = (
                (left * output_scale).round() as i32,
                (top * output_scale).round() as i32,
            );
            let size = (
                ((left + slot.0) * output_scale).round() as i32 - loc.0,
                ((top + slot.1) * output_scale).round() as i32 - loc.1,
            );
            let tile =
                Rectangle::<i32, Physical>::new(loc.into(), (size.0.max(1), size.1.max(1)).into());
            TileProjection::fitted(*source, tile, bounds, output_scale)
                .with_max_scale(config.max_scale())
        })
        .collect()
}
