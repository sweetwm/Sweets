/// Bounded dual-Kawase parameters for one public strength level.
pub(crate) const MAX_EXPANDED_RADIUS: i32 = 150;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BlurParameters {
    pub(super) passes: u8,
    pub(super) offset: f32,
    pub(super) expanded_radius: i32,
}

impl BlurParameters {
    pub(super) const fn for_strength(strength: sweets_config::BlurStrength) -> Self {
        /// One entry per level `BlurStrength` admits
        const LEVELS: usize =
            (sweets_config::BlurStrength::MAX - sweets_config::BlurStrength::MIN + 1) as usize;
        const TABLE: [BlurParameters; LEVELS] = [
            BlurParameters::new(1, 1.500, 10),
            BlurParameters::new(1, 2.000, 10),
            BlurParameters::new(2, 2.500, 20),
            BlurParameters::new(2, 3.000, 20),
            BlurParameters::new(3, 2.600, 50),
            BlurParameters::new(3, 3.200, 50),
            BlurParameters::new(3, 3.800, 50),
            BlurParameters::new(3, 4.400, 50),
            BlurParameters::new(3, 5.000, 50),
            BlurParameters::new(4, 3.833, MAX_EXPANDED_RADIUS),
            BlurParameters::new(4, 4.667, MAX_EXPANDED_RADIUS),
            BlurParameters::new(4, 5.500, MAX_EXPANDED_RADIUS),
            BlurParameters::new(4, 6.333, MAX_EXPANDED_RADIUS),
            BlurParameters::new(4, 7.167, MAX_EXPANDED_RADIUS),
            BlurParameters::new(4, 8.000, MAX_EXPANDED_RADIUS),
        ];
        TABLE[(strength.value() - sweets_config::BlurStrength::MIN) as usize]
    }

    const fn new(passes: u8, offset: f32, expanded_radius: i32) -> Self {
        Self {
            passes,
            offset,
            expanded_radius,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BlurParameters;

    #[test]
    fn strength_table_is_bounded_and_monotonic_by_capture_radius() {
        let mut last_radius = 0;
        for strength in sweets_config::BlurStrength::MIN..=sweets_config::BlurStrength::MAX {
            let strength = sweets_config::BlurStrength::new(strength)
                .expect("the retained public level is valid");
            let parameters = BlurParameters::for_strength(strength);
            assert!((1..=4).contains(&parameters.passes));
            assert!(parameters.offset.is_finite() && parameters.offset > 0.0);
            assert!(parameters.expanded_radius >= last_radius);
            last_radius = parameters.expanded_radius;
        }
    }
}
