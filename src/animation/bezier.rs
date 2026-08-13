use std::fmt;

const NEWTON_ITERATIONS: usize = 8;
const BISECTION_ITERATIONS: usize = 24;
const SOLVE_EPSILON: f64 = 1.0e-7;
const DERIVATIVE_EPSILON: f64 = 1.0e-7;

/// Total, bounded cubic-bezier validation failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BezierError {
    NonFinite,
    XOutOfRange,
    YOutOfRange,
}

impl fmt::Display for BezierError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => formatter.write_str("cubic-bezier control points must be finite"),
            Self::XOutOfRange => {
                formatter.write_str("cubic-bezier x control points must be in 0.0..=1.0")
            }
            Self::YOutOfRange => {
                formatter.write_str("cubic-bezier y control points must be in -4.0..=4.0")
            }
        }
    }
}

/// Validated CSS cubic-bezier timing function.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CubicBezier {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl CubicBezier {
    pub(crate) fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Result<Self, BezierError> {
        if ![x1, y1, x2, y2].iter().all(|value| value.is_finite()) {
            return Err(BezierError::NonFinite);
        }
        if !(0.0..=1.0).contains(&x1) || !(0.0..=1.0).contains(&x2) {
            return Err(BezierError::XOutOfRange);
        }
        if !(-4.0..=4.0).contains(&y1) || !(-4.0..=4.0).contains(&y2) {
            return Err(BezierError::YOutOfRange);
        }
        Ok(Self { x1, y1, x2, y2 })
    }

    pub(crate) fn control_points(self) -> [f64; 4] {
        [self.x1, self.y1, self.x2, self.y2]
    }

    /// Samples y for CSS time progress x using bounded Newton and bisection.
    pub(crate) fn sample(self, progress: f64) -> f64 {
        if progress <= 0.0 {
            return 0.0;
        }
        if progress >= 1.0 {
            return 1.0;
        }

        let mut parameter = progress;
        let mut converged = false;
        for _ in 0..NEWTON_ITERATIONS {
            let error = self.sample_x(parameter) - progress;
            if error.abs() <= SOLVE_EPSILON {
                converged = true;
                break;
            }
            let derivative = self.sample_x_derivative(parameter);
            if derivative.abs() <= DERIVATIVE_EPSILON {
                break;
            }
            let next = parameter - error / derivative;
            if !(0.0..=1.0).contains(&next) {
                break;
            }
            parameter = next;
        }

        if !converged {
            let mut lower = 0.0;
            let mut upper = 1.0;
            for _ in 0..BISECTION_ITERATIONS {
                parameter = (lower + upper) * 0.5;
                let sampled = self.sample_x(parameter);
                if (sampled - progress).abs() <= SOLVE_EPSILON {
                    break;
                }
                if sampled < progress {
                    lower = parameter;
                } else {
                    upper = parameter;
                }
            }
        }

        self.sample_y(parameter)
    }

    fn sample_x(self, parameter: f64) -> f64 {
        cubic(parameter, self.x1, self.x2)
    }

    fn sample_y(self, parameter: f64) -> f64 {
        cubic(parameter, self.y1, self.y2)
    }

    fn sample_x_derivative(self, parameter: f64) -> f64 {
        cubic_derivative(parameter, self.x1, self.x2)
    }
}

// Construction rejects non-finite values, so equality is reflexive.
impl Eq for CubicBezier {}

/// Timing choice captured by one timeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TimingFunction {
    Linear,
    CubicBezier(CubicBezier),
}

impl TimingFunction {
    pub(crate) fn sample(self, progress: f64) -> f64 {
        if progress <= 0.0 {
            return 0.0;
        }
        if progress >= 1.0 {
            return 1.0;
        }
        match self {
            Self::Linear => progress,
            Self::CubicBezier(curve) => curve.sample(progress),
        }
    }
}

fn cubic(parameter: f64, first: f64, second: f64) -> f64 {
    let inverse = 1.0 - parameter;
    3.0 * inverse * inverse * parameter * first
        + 3.0 * inverse * parameter * parameter * second
        + parameter * parameter * parameter
}

fn cubic_derivative(parameter: f64, first: f64, second: f64) -> f64 {
    let inverse = 1.0 - parameter;
    3.0 * inverse * inverse * first
        + 6.0 * inverse * parameter * (second - first)
        + 3.0 * parameter * parameter * (1.0 - second)
}

#[cfg(test)]
mod tests {
    use super::{BezierError, CubicBezier, TimingFunction};

    #[test]
    fn validates_public_curve_bounds() {
        assert!(CubicBezier::new(0.0, -4.0, 1.0, 4.0).is_ok());
        assert_eq!(
            CubicBezier::new(-0.01, 0.0, 1.0, 1.0),
            Err(BezierError::XOutOfRange)
        );
        assert_eq!(
            CubicBezier::new(0.0, -4.01, 1.0, 1.0),
            Err(BezierError::YOutOfRange)
        );
        assert_eq!(
            CubicBezier::new(f64::NAN, 0.0, 1.0, 1.0),
            Err(BezierError::NonFinite)
        );
    }

    #[test]
    fn exact_endpoints_and_css_reference_value_hold() {
        let ease = CubicBezier::new(0.25, 0.1, 0.25, 1.0).expect("valid test curve");
        assert_eq!(ease.sample(0.0), 0.0);
        assert_eq!(ease.sample(1.0), 1.0);
        assert!((ease.sample(0.5) - 0.802_403_4).abs() < 1.0e-6);
        assert_eq!(TimingFunction::Linear.sample(0.5), 0.5);
    }

    #[test]
    fn flat_derivatives_use_the_bounded_fallback() {
        let curve = CubicBezier::new(0.0, -4.0, 0.0, 4.0).expect("valid test curve");
        for step in 0..=100 {
            let progress = f64::from(step) / 100.0;
            assert!(curve.sample(progress).is_finite());
        }
    }

    #[test]
    fn admitted_curve_grid_is_total_and_finite() {
        let xs = [0.0, 0.25, 0.5, 0.75, 1.0];
        let ys = [-4.0, -1.0, 0.0, 1.0, 4.0];
        for x1 in xs {
            for x2 in xs {
                for y1 in ys {
                    for y2 in ys {
                        let curve = CubicBezier::new(x1, y1, x2, y2)
                            .expect("generated controls are admitted");
                        for step in 0..=100 {
                            let value = curve.sample(f64::from(step) / 100.0);
                            assert!(value.is_finite());
                        }
                    }
                }
            }
        }
    }
}
