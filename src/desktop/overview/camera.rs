use smithay::utils::{Logical, Physical, Point, Rectangle};

use super::TileProjection;
use crate::layout::LayoutRect;

/// uniform camera from the selected workspace's source origin to the grid
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    scale: f64,
    offset: Point<f64, Logical>,
}

impl Camera {
    pub(crate) fn new(selected: TileProjection, output: LayoutRect, progress: f64) -> Self {
        let closed_scale = selected.scale.recip();
        let remaining = 1.0 - progress;
        Self {
            scale: closed_scale + (1.0 - closed_scale) * progress,
            offset: (Point::from(output.location).to_f64() - selected.origin.upscale(closed_scale))
                .upscale(remaining),
        }
    }

    pub(crate) fn translated(mut self, delta: Point<f64, Logical>) -> Self {
        self.offset += delta;
        self
    }

    pub(crate) fn between(source: TileProjection, target: TileProjection) -> Self {
        let scale = target.scale / source.scale;
        Self {
            scale,
            offset: target.origin - source.origin.upscale(scale),
        }
    }

    pub(crate) fn interpolate(self, target: Self, progress: f64) -> Self {
        Self {
            scale: self.scale + (target.scale - self.scale) * progress,
            offset: self.offset + (target.offset - self.offset).upscale(progress),
        }
    }

    pub(crate) fn project(self, mut tile: TileProjection, output: LayoutRect) -> TileProjection {
        let bounds = tile.tile_logical(output);
        let start = self.point(bounds.loc);
        let end = self.point(bounds.loc + bounds.size.to_point());
        let output_origin = Point::from(output.location).to_f64();
        let start = (start - output_origin).to_physical_precise_round(tile.output_scale);
        let end = (end - output_origin).to_physical_precise_round(tile.output_scale);
        tile.tile = Rectangle::<i32, Physical>::new(start, (end - start).to_size());
        tile.origin = self.point(tile.origin);
        tile.scale *= self.scale;
        tile
    }

    fn point(self, point: Point<f64, Logical>) -> Point<f64, Logical> {
        point.upscale(self.scale) + self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-8, "{a} != {b}");
    }

    fn projection(bounds: LayoutRect, scale: f64, source: LayoutRect) -> TileProjection {
        TileProjection::fitted(
            source,
            Rectangle::new((93, 71).into(), (401, 257).into()),
            bounds,
            scale,
        )
        .with_max_scale(0.3)
    }

    #[test]
    fn camera_endpoints_round_trip_and_uniformity() {
        for output_scale in [1.0, 1.25, 1.5, 2.0] {
            for location in [(0, 0), (-1280, 80), (1280, -720)] {
                let bounds = LayoutRect::new(location, (1280, 720));
                for size in [(1280, 720), (640, 480), (1920, 1080)] {
                    let source = LayoutRect::new((17, -29), size);
                    let tile = projection(bounds, output_scale, source);
                    let open = Camera::new(tile, bounds, 1.0).project(tile, bounds);
                    assert_eq!(open, tile);
                    let closed = Camera::new(tile, bounds, 0.0).project(tile, bounds);
                    close(closed.scale, 1.0);
                    close(closed.origin.x, f64::from(location.0));
                    close(closed.origin.y, f64::from(location.1));
                    let mut previous = 1.0;
                    for step in 0..=100 {
                        let p = f64::from(step) / 100.0;
                        let sample = Camera::new(tile, bounds, p).project(tile, bounds);
                        assert!(sample.scale <= previous + 1e-9);
                        previous = sample.scale;
                        let point = Point::from((127.25, 281.75));
                        let restored = sample.inverse(sample.forward(point));
                        close(restored.x, point.x);
                        close(restored.y, point.y);
                        let origin = sample.forward(Point::from(source.location).to_f64());
                        let x = sample.forward(
                            Point::from(source.location).to_f64() + Point::from((1.0, 0.0)),
                        );
                        let y = sample.forward(
                            Point::from(source.location).to_f64() + Point::from((0.0, 1.0)),
                        );
                        close(x.x - origin.x, y.y - origin.y);
                    }
                }
            }
        }
    }

    #[test]
    fn closing_camera_crops_follow_the_same_transform() {
        let bounds = LayoutRect::new((-1280, 80), (1280, 720));
        let source = LayoutRect::new((-1280, 80), (1280, 720));
        let selected = projection(bounds, 1.5, source);
        let neighbor = TileProjection {
            origin: selected.origin + Point::from((450.0, 0.0)),
            ..selected
        };
        for p in [0.0, 0.0001, 0.01, 0.5, 1.0] {
            let camera = Camera::new(selected, bounds, p);
            let sample = camera.project(neighbor, bounds);
            let actual = sample.tile_logical(bounds);
            let original = neighbor.tile_logical(bounds);
            let expected = camera.point(original.loc);
            assert!((actual.loc.x - expected.x).abs() <= 0.5 / 1.5 + 1e-9);
            assert!((actual.loc.y - expected.y).abs() <= 0.5 / 1.5 + 1e-9);
        }
    }
}
