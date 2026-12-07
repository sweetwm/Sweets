const NEWTON_ITERATIONS: usize = 8;
const BISECTION_ITERATIONS: usize = 24;
const SOLVE_EPSILON: f64 = 1.0e-7;
const DERIVATIVE_EPSILON: f64 = 1.0e-7;

/// validated CSS cubic-bezier timing function
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CubicBezier {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl CubicBezier {
    pub(super) fn from_config(curve: sweets_config::AnimationCurve) -> Self {
        let [x1, y1, x2, y2] = curve.control_points();
        Self { x1, y1, x2, y2 }
    }

    /// samples y for CSS time progress x using bounded Newton and bisection
    pub(super) fn sample(self, progress: f64) -> f64 {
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
    use sweets_config::AnimationCurve;

    use super::CubicBezier;

    #[test]
    fn samples_css_ease_reference_value_and_exact_endpoints() {
        let ease = CubicBezier::from_config(
            AnimationCurve::new(0.25, 0.1, 0.25, 1.0).expect("valid ease curve"),
        );
        assert_eq!(ease.sample(0.0), 0.0);
        assert_eq!(ease.sample(1.0), 1.0);
        assert!((ease.sample(0.5) - 0.802_403_4).abs() < 1.0e-6);
    }

    #[test]
    fn admitted_curve_grid_is_total_and_finite() {
        let xs = [0.0, 0.25, 0.5, 0.75, 1.0];
        let ys = [-4.0, -1.0, 0.0, 1.0, 4.0];
        for x1 in xs {
            for x2 in xs {
                for y1 in ys {
                    for y2 in ys {
                        let curve = CubicBezier::from_config(
                            AnimationCurve::new(x1, y1, x2, y2)
                                .expect("generated controls are admitted"),
                        );
                        for step in 0..=100 {
                            assert!(curve.sample(f64::from(step) / 100.0).is_finite());
                        }
                    }
                }
            }
        }
    }
}
