//! RGB primaries and the matrices between them, built from xy chromaticities

use glam::{DMat3, DVec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Primaries {
    pub(crate) red: [f64; 2],
    pub(crate) green: [f64; 2],
    pub(crate) blue: [f64; 2],
    pub(crate) white: [f64; 2],
}

impl Primaries {
    pub(crate) const BT709: Self = Self {
        red: [0.64, 0.33],
        green: [0.30, 0.60],
        blue: [0.15, 0.06],
        white: [0.3127, 0.3290],
    };
    pub(crate) const BT2020: Self = Self {
        red: [0.708, 0.292],
        green: [0.170, 0.797],
        blue: [0.131, 0.046],
        white: [0.3127, 0.3290],
    };

    /// converts linear RGB, adapting different white points with Bradford
    pub(crate) fn conversion(self, target: Self) -> Option<DMat3> {
        let source = self.xyz()?;
        let target_xyz = target.xyz()?;
        let adaptation = if self.white == target.white {
            DMat3::IDENTITY
        } else {
            let bradford = DMat3::from_cols(
                DVec3::new(0.8951, -0.7502, 0.0389),
                DVec3::new(0.2664, 1.7135, -0.0685),
                DVec3::new(-0.1614, 0.0367, 1.0296),
            );
            let source_white = bradford * xy_to_xyz(self.white)?;
            let target_white = bradford * xy_to_xyz(target.white)?;
            if source_white.abs().min_element() < 1e-10 {
                return None;
            }
            bradford.inverse() * DMat3::from_diagonal(target_white / source_white) * bradford
        };
        let matrix = target_xyz.inverse() * adaptation * source;
        matrix.is_finite().then_some(matrix)
    }

    fn xyz(self) -> Option<DMat3> {
        let unscaled = DMat3::from_cols(
            xy_to_xyz(self.red)?,
            xy_to_xyz(self.green)?,
            xy_to_xyz(self.blue)?,
        );
        if unscaled.determinant().abs() < 1e-10 {
            return None;
        }
        let weights = unscaled.inverse() * xy_to_xyz(self.white)?;
        let matrix = unscaled * DMat3::from_diagonal(weights);
        (matrix.is_finite() && matrix.determinant().abs() >= 1e-10).then_some(matrix)
    }
}

fn xy_to_xyz([x, y]: [f64; 2]) -> Option<DVec3> {
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y <= 0.0 || x + y > 1.0 + 1e-10 {
        return None;
    }
    Some(DVec3::new(x / y, 1.0, (1.0 - x - y) / y))
}

#[cfg(test)]
mod tests {
    use super::Primaries;
    use glam::{DMat3, DVec3};

    #[test]
    fn chromaticity_matrices_match_bt2087_and_preserve_white() {
        let forward = Primaries::BT709
            .conversion(Primaries::BT2020)
            .expect("valid primaries");
        let reverse = Primaries::BT2020
            .conversion(Primaries::BT709)
            .expect("valid primaries");
        for (matrix, columns) in [
            (
                forward,
                [
                    0.6274, 0.0691, 0.0164, 0.3293, 0.9195, 0.0880, 0.0433, 0.0114, 0.8956,
                ],
            ),
            (
                reverse,
                [
                    1.6605, -0.1246, -0.0182, -0.5876, 1.1329, -0.1006, -0.0728, -0.0083, 1.1187,
                ],
            ),
        ] {
            for (value, anchor) in matrix.to_cols_array().into_iter().zip(columns) {
                assert!((value - anchor).abs() < 0.0001);
            }
            assert!((matrix * DVec3::ONE - DVec3::ONE).length() < 1e-10);
        }
        let identity = Primaries::BT709
            .conversion(Primaries::BT709)
            .expect("identity");
        assert!(identity.abs_diff_eq(DMat3::IDENTITY, 1e-10));
        let other_white = Primaries {
            white: [0.3457, 0.3585],
            ..Primaries::BT709
        };
        let adapted = other_white
            .conversion(Primaries::BT709)
            .expect("D50 adapts");
        assert!((adapted * DVec3::ONE - DVec3::ONE).length() < 1e-10);
        assert!(!adapted.abs_diff_eq(DMat3::IDENTITY, 1e-3));
        assert!(
            Primaries {
                green: Primaries::BT709.red,
                ..Primaries::BT709
            }
            .conversion(Primaries::BT2020)
            .is_none()
        );
        assert!(
            Primaries {
                white: [0.3, 0.0],
                ..Primaries::BT709
            }
            .conversion(Primaries::BT2020)
            .is_none()
        );
    }
}
