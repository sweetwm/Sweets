use smithay::{
    backend::renderer::Color32F,
    utils::{Logical, Point, Rectangle},
};
use sweets_config::{GradientSpace, GradientSpan};

use crate::layout::LayoutRect;

/// one configured colour in the space the renderer blends in
pub(crate) fn premultiplied(color: sweets_config::Rgba) -> [f32; 4] {
    let [red, green, blue, alpha] = color.as_f32();
    [red * alpha, green * alpha, blue * alpha, alpha]
}

/// premultiplied sRGB stops and the modes used to draw the gradient between them
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BorderFill {
    stops: [[f32; 4]; sweets_config::BorderPaint::MAX_STOPS],
    count: u8,
    angle: f32,
    space_weights: [f32; 2],
    monitor_weight: f32,
    monitor_frame: Option<Rectangle<i32, Logical>>,
}

impl BorderFill {
    pub(crate) const MAX_STOPS: usize = sweets_config::BorderPaint::MAX_STOPS;

    /// one premultiplied colour across the whole ring
    pub(crate) fn solid(color: Color32F) -> Self {
        Self {
            stops: [color.components(); Self::MAX_STOPS],
            count: 1,
            angle: 0.0,
            space_weights: [0.0, 0.0],
            monitor_weight: 0.0,
            monitor_frame: None,
        }
    }

    /// keep sRGB stops for solid fallback, fades and renderer alpha
    pub(crate) fn from_config(paint: sweets_config::BorderPaint) -> Self {
        let configured = paint.stops();
        let last = configured.len().saturating_sub(1);
        Self {
            stops: std::array::from_fn(|index| premultiplied(configured[index.min(last)])),
            count: configured.len().clamp(1, Self::MAX_STOPS) as u8,
            angle: f32::from(paint.angle()),
            space_weights: match paint.space() {
                GradientSpace::Srgb => [0.0, 0.0],
                GradientSpace::Linear => [1.0, 0.0],
                GradientSpace::Oklab => [0.0, 1.0],
            },
            monitor_weight: f32::from(u8::from(paint.span() == GradientSpan::Monitor)),
            monitor_frame: None,
        }
    }

    /// the stops, in order, always at least one
    pub(crate) fn stops(&self) -> &[[f32; 4]] {
        &self.stops[..usize::from(self.count).clamp(1, Self::MAX_STOPS)]
    }

    /// the gradient's unit direction in screen coordinates, where y grows down
    pub(crate) fn axis(&self) -> [f32; 2] {
        let radians = self.angle.to_radians();
        [radians.cos(), radians.sin()]
    }

    pub(crate) fn is_solid(&self) -> bool {
        self.count <= 1
    }

    /// Linear-sRGB and Oklab weights. The remaining weight is sRGB
    pub(crate) fn space_weights(&self) -> [f32; 2] {
        self.space_weights
    }

    pub(in crate::shell) fn on_monitor(
        mut self,
        bounds: impl FnOnce() -> Option<LayoutRect>,
    ) -> Self {
        if self.monitor_weight > 0.0 {
            self.monitor_frame = bounds()
                .filter(|bounds| bounds.size.0 > 0 && bounds.size.1 > 0)
                .map(|bounds| Rectangle::new(bounds.location.into(), bounds.size.into()));
        }
        self
    }

    /// express the retained monitor frame in the same coordinates as the draw
    pub(crate) fn relative_to(mut self, origin: Point<i32, Logical>) -> Self {
        if let Some(frame) = &mut self.monitor_frame {
            frame.loc -= origin;
        }
        self
    }

    pub(crate) fn monitor_frame(&self) -> Option<(Rectangle<i32, Logical>, f32)> {
        self.monitor_frame.map(|frame| (frame, self.monitor_weight))
    }

    /// the colour every path that cannot draw a gradient falls back to
    pub(crate) fn solid_color(&self) -> Color32F {
        Color32F::from(self.stops[0])
    }

    /// the largest alpha any stop reaches, which is what an element reports as
    /// its own alpha
    pub(crate) fn alpha(&self) -> f32 {
        self.stops()
            .iter()
            .map(|stop| stop[3])
            .fold(0.0_f32, f32::max)
    }

    /// this fill scaled toward transparency, for a whole-object fade
    pub(crate) fn scaled(self, factor: f32) -> Self {
        Self {
            stops: self.stops.map(|stop| stop.map(|channel| channel * factor)),
            ..self
        }
    }

    /// resample stops for the existing focus fade when stop counts differ
    fn resampled(&self, count: u8) -> Self {
        let count = count.clamp(1, Self::MAX_STOPS as u8);
        if count == self.count {
            return *self;
        }
        let segments = f32::from(count - 1);
        let mut stops = [self.stops[0]; Self::MAX_STOPS];
        for (index, stop) in stops.iter_mut().take(usize::from(count)).enumerate() {
            *stop = self.sample(if segments > 0.0 {
                index as f32 / segments
            } else {
                0.0
            });
        }
        Self {
            stops,
            count,
            ..*self
        }
    }

    /// sample the rendered gradient along the axis
    fn sample(&self, position: f32) -> [f32; 4] {
        let stops = self.stops();
        let Some(segments) = stops.len().checked_sub(1).filter(|count| *count > 0) else {
            return stops[0];
        };
        let scaled = position.clamp(0.0, 1.0) * segments as f32;
        let index = (scaled.floor() as usize).min(segments - 1);
        let amount = scaled - index as f32;
        if amount == 0.0 {
            return stops[index];
        }
        if amount == 1.0 {
            return stops[index + 1];
        }
        crate::rendering::sample_gradient_segment(
            stops[index],
            stops[index + 1],
            amount,
            self.space_weights,
        )
    }

    pub(crate) fn blend(self, to: Self, progress: f32) -> Self {
        if progress <= 0.0 {
            return self;
        }
        if progress >= 1.0 {
            return to;
        }
        let count = self.count.max(to.count);
        let solid = (self.is_solid(), to.is_solid());
        let (from, to) = (self.resampled(count), to.resampled(count));
        let angle = match solid {
            (true, false) => to.angle,
            (false, true) => from.angle,
            _ => blend_angle(from.angle, to.angle, progress),
        };
        let mut stops = [[0.0; 4]; Self::MAX_STOPS];
        for (index, stop) in stops.iter_mut().enumerate() {
            *stop = std::array::from_fn(|channel| {
                let (from, to) = (from.stops[index][channel], to.stops[index][channel]);
                (from + (to - from) * progress).clamp(0.0, 1.0)
            });
        }
        // a solid has no gradient to fade from or to
        let space_weights = match solid {
            (true, false) => to.space_weights,
            (false, true) => from.space_weights,
            _ => std::array::from_fn(|index| {
                let start = from.space_weights[index];
                start + (to.space_weights[index] - start) * progress
            }),
        };
        let monitor_weight = match solid {
            (true, false) => to.monitor_weight,
            (false, true) => from.monitor_weight,
            _ => from.monitor_weight + (to.monitor_weight - from.monitor_weight) * progress,
        };
        Self {
            stops,
            count,
            angle,
            space_weights,
            monitor_weight,
            monitor_frame: None,
        }
    }
}

/// interpolates two angles along the shorter arc, so 350 degrees reaches 10
/// through zero rather than the long way round
fn blend_angle(from: f32, to: f32, progress: f32) -> f32 {
    let delta = (to - from).rem_euclid(360.0);
    let delta = if delta > 180.0 { delta - 360.0 } else { delta };
    (from + delta * progress).rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    use super::BorderFill;
    use smithay::backend::renderer::Color32F;

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    /// a gradient built from normalized channels. Only the tests need this:
    /// the compositor always resolves a fill from a configured paint
    fn gradient(stops: &[[f32; 4]], angle: f32) -> BorderFill {
        let last = stops.len() - 1;
        BorderFill {
            stops: std::array::from_fn(|index| stops[index.min(last)]),
            count: stops.len() as u8,
            angle,
            space_weights: [0.0, 0.0],
            monitor_weight: 0.0,
            monitor_frame: None,
        }
    }

    #[test]
    fn a_solid_fill_reports_one_stop_and_its_own_colour() {
        let fill = BorderFill::solid(Color32F::from(RED));
        assert!(fill.is_solid());
        assert_eq!(fill.stops(), &[RED]);
        assert_eq!(fill.solid_color().components(), RED);
    }

    /// configured colour a border, a shadow or a dimmer resolves to
    #[test]
    fn a_configured_colour_arrives_premultiplied() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/fill.lua"),
            br##"sweets.border({ focused = "#FF000080", unfocused = { "#00FF0040", "#0000FFFF" } })"##
                .as_slice(),
        )
        .expect("the test border configuration must load");
        let half = 128.0 / 255.0;

        let solid = BorderFill::from_config(config.border().focused()).stops()[0];
        assert!((solid[0] - half).abs() < 1e-3, "{solid:?}");
        assert!((solid[3] - half).abs() < 1e-3, "{solid:?}");

        // and every stop of a gradient, not only the first
        let gradient = BorderFill::from_config(config.border().unfocused());
        let quarter = 64.0 / 255.0;
        assert!(
            (gradient.stops()[0][1] - quarter).abs() < 1e-3,
            "{gradient:?}"
        );
        assert_eq!(gradient.stops()[1], [0.0, 0.0, 1.0, 1.0]);

        // an opaque colour is its own premultiplied form, which is why the
        // defaults never showed this
        assert_eq!(
            BorderFill::from_config(sweets_config::BorderConfig::default().focused()).stops()[0][3],
            1.0
        );
    }

    #[test]
    fn an_axis_points_the_way_the_angle_names() {
        let [x, y] = gradient(&[RED, BLUE], 0.0).axis();
        assert!((x - 1.0).abs() < 1e-5 && y.abs() < 1e-5, "{x} {y}");
        let [x, y] = gradient(&[RED, BLUE], 90.0).axis();
        assert!(x.abs() < 1e-5 && (y - 1.0).abs() < 1e-5, "{x} {y}");
    }

    #[test]
    fn resampling_a_linear_gradient_is_lossless() {
        let fill = gradient(&[RED, BLUE], 30.0);
        let resampled = fill.resampled(3);
        assert_eq!(resampled.stops().len(), 3);
        for (stop, expected) in resampled
            .stops()
            .iter()
            .zip([RED, [0.5, 0.0, 0.5, 1.0], BLUE])
        {
            for (channel, expected) in stop.iter().zip(expected) {
                assert!((channel - expected).abs() < 1e-5, "{:?}", resampled.stops());
            }
        }
    }

    #[test]
    fn a_solid_adopts_the_gradient_angle_it_crossfades_with() {
        let solid = BorderFill::solid(Color32F::from(RED));
        let sloped = gradient(&[RED, BLUE], 90.0);
        for midpoint in [solid.blend(sloped, 0.5), sloped.blend(solid, 0.5)] {
            assert_eq!(midpoint.stops().len(), 2);
            assert!((midpoint.angle - 90.0).abs() < 1e-5, "{}", midpoint.angle);
            assert!(!midpoint.is_solid());
        }
    }

    #[test]
    fn two_gradients_rotate_along_the_shorter_arc() {
        let from = gradient(&[RED, BLUE], 350.0);
        let to = gradient(&[BLUE, RED], 10.0);
        assert!((from.blend(to, 0.5).angle - 0.0).abs() < 1e-4);
        assert!((to.blend(from, 0.5).angle - 0.0).abs() < 1e-4);
    }

    #[test]
    fn focus_fades_retarget_from_the_sampled_interpolation_mix() {
        let config = sweets_config::load_source(
            "border.lua",
            br##"sweets.border({
                focused = { "#FF0000", "#0000FF", space = "oklab" },
                unfocused = { "#FF0000", "#0000FF", space = "linear" },
            })"##,
        )
        .expect("gradient configuration should load");
        let from = BorderFill::from_config(config.border().focused());
        let to = BorderFill::from_config(config.border().unfocused());
        let sample = from.blend(to, 0.5);
        assert_eq!(sample.space_weights(), [0.5, 0.5]);
        assert_eq!(sample.blend(from, 0.0), sample);
        assert_eq!(sample.blend(from, 0.5).space_weights(), [0.25, 0.75]);
        assert_eq!(sample.blend(from, 1.0), from);

        let extra_stop = gradient(&[RED, RED, BLUE], 0.0);
        let nearly_from = from.blend(extra_stop, 0.001);
        let rgb = nearly_from.stops()[1];
        for (value, expected) in rgb.into_iter().zip([0.55, 0.325, 0.637, 1.0]) {
            assert!((value - expected).abs() < 0.005, "{rgb:?}");
        }
    }

    #[test]
    fn scaling_moves_every_stop_toward_transparency() {
        let scaled = gradient(&[RED, BLUE], 0.0).scaled(0.5);
        assert_eq!(
            scaled.stops(),
            &[[0.5, 0.0, 0.0, 0.5], [0.0, 0.0, 0.5, 0.5]]
        );
        assert!((scaled.alpha() - 0.5).abs() < 1e-5);
    }
}
