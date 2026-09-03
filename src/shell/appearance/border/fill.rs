use smithay::backend::renderer::Color32F;

/// The paint one border ring is drawn with: a colour, or an evenly spaced
/// linear gradient over the window's outer rectangle
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BorderFill {
    stops: [[f32; 4]; sweets_config::BorderPaint::MAX_STOPS],
    count: u8,
    /// Degrees clockwise from left-to-right, in screen coordinates
    angle: f32,
}

impl BorderFill {
    pub(crate) const MAX_STOPS: usize = sweets_config::BorderPaint::MAX_STOPS;

    /// One colour across the whole ring
    pub(crate) fn solid(color: Color32F) -> Self {
        Self {
            stops: [color.components(); Self::MAX_STOPS],
            count: 1,
            angle: 0.0,
        }
    }

    /// The paint one configured colour resolves to
    pub(crate) fn from_config(paint: sweets_config::BorderPaint) -> Self {
        let configured = paint.stops();
        let last = configured.len().saturating_sub(1);
        Self {
            stops: std::array::from_fn(|index| configured[index.min(last)].as_f32()),
            count: configured.len().clamp(1, Self::MAX_STOPS) as u8,
            angle: f32::from(paint.angle()),
        }
    }

    /// The stops, in order, always at least one
    pub(crate) fn stops(&self) -> &[[f32; 4]] {
        &self.stops[..usize::from(self.count).clamp(1, Self::MAX_STOPS)]
    }

    /// The gradient's unit direction in screen coordinates, where y grows down
    pub(crate) fn axis(&self) -> [f32; 2] {
        let radians = self.angle.to_radians();
        [radians.cos(), radians.sin()]
    }

    pub(crate) fn is_solid(&self) -> bool {
        self.count <= 1
    }

    /// The colour every path that cannot draw a gradient falls back to
    pub(crate) fn solid_color(&self) -> Color32F {
        Color32F::from(self.stops[0])
    }

    /// The largest alpha any stop reaches, which is what an element reports as
    /// its own alpha
    pub(crate) fn alpha(&self) -> f32 {
        self.stops()
            .iter()
            .map(|stop| stop[3])
            .fold(0.0_f32, f32::max)
    }

    /// This fill scaled toward transparency, for a whole-object fade
    pub(crate) fn scaled(self, factor: f32) -> Self {
        Self {
            stops: self.stops.map(|stop| stop.map(|channel| channel * factor)),
            ..self
        }
    }

    /// This fill resampled to `count` evenly spaced stops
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
            angle: self.angle,
        }
    }

    /// The colour this fill reaches at `position` along its axis, in `0.0..=1.0`
    fn sample(&self, position: f32) -> [f32; 4] {
        let stops = self.stops();
        let Some(segments) = stops.len().checked_sub(1).filter(|count| *count > 0) else {
            return stops[0];
        };
        let scaled = position.clamp(0.0, 1.0) * segments as f32;
        let index = (scaled.floor() as usize).min(segments - 1);
        let local = scaled - index as f32;
        std::array::from_fn(|channel| {
            let (from, to) = (stops[index][channel], stops[index + 1][channel]);
            from + (to - from) * local
        })
    }

    /// Straight per-channel interpolation toward `to`, in the space the
    /// colours are written in
    pub(crate) fn blend(self, to: Self, progress: f32) -> Self {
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
        Self {
            stops,
            count,
            angle,
        }
    }
}

/// Interpolates two angles along the shorter arc, so 350 degrees reaches 10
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

    /// A gradient built from normalized channels. Only the tests need this:
    /// the compositor always resolves a fill from a configured paint
    fn gradient(stops: &[[f32; 4]], angle: f32) -> BorderFill {
        let last = stops.len() - 1;
        BorderFill {
            stops: std::array::from_fn(|index| stops[index.min(last)]),
            count: stops.len() as u8,
            angle,
        }
    }

    #[test]
    fn a_solid_fill_reports_one_stop_and_its_own_colour() {
        let fill = BorderFill::solid(Color32F::from(RED));
        assert!(fill.is_solid());
        assert_eq!(fill.stops(), &[RED]);
        assert_eq!(fill.solid_color().components(), RED);
    }

    #[test]
    fn an_axis_points_the_way_the_angle_names() {
        let [x, y] = gradient(&[RED, BLUE], 0.0).axis();
        assert!((x - 1.0).abs() < 1e-5 && y.abs() < 1e-5, "{x} {y}");
        let [x, y] = gradient(&[RED, BLUE], 90.0).axis();
        assert!(x.abs() < 1e-5 && (y - 1.0).abs() < 1e-5, "{x} {y}");
    }

    /// A two-stop gradient is linear, so resampling it at more positions must
    /// reproduce it rather than approximate it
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

    /// A solid must not drag a gradient's angle toward zero, in either
    /// direction. Resampling makes both sides look like gradients, so the
    /// solidity that decides this has to be read before it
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
    fn scaling_moves_every_stop_toward_transparency() {
        let scaled = gradient(&[RED, BLUE], 0.0).scaled(0.5);
        assert_eq!(
            scaled.stops(),
            &[[0.5, 0.0, 0.0, 0.5], [0.0, 0.0, 0.5, 0.5]]
        );
        assert!((scaled.alpha() - 0.5).abs() < 1e-5);
    }
}
