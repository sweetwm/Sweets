//! validated image descriptions for `wp_color_management_v1`, and how a
//! surface carrying one is converted for an SDR or HDR target

use glam::{Mat3, Vec3};

use super::{Primaries, pq};

mod params;

pub(crate) use params::{DescriptionParams, ParamsError, primaries_from_protocol};

/// the luminance of signal 1.0 for scRGB, which the protocol fixes at 80 cd/m²
const SCRGB_ONE: f64 = 80.0;
/// BT.2408 reference white, used where a target has no configured one
pub(crate) const REFERENCE_WHITE: u16 = 203;
/// keeps values in range of an FP16 intermediate when nothing clips them
const UNCLIPPED: f32 = 65504.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TransferFunction {
    Gamma22,
    /// decoded as gamma 2.2, like a surface with no description
    Srgb,
    /// a pure 2.4 power; the black lift is ignored
    Bt1886,
    ExtLinear,
    St2084Pq,
    /// exponent × 10000, from 10000 to 100000
    Power(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NamedPrimaries {
    Srgb,
    Bt2020,
    DisplayP3,
    DciP3,
    AdobeRgb,
}

impl NamedPrimaries {
    pub(crate) const fn primaries(self) -> Primaries {
        const P3: Primaries = Primaries {
            red: [0.680, 0.320],
            green: [0.265, 0.690],
            blue: [0.150, 0.060],
            white: [0.3127, 0.3290],
        };
        match self {
            Self::Srgb => Primaries::BT709,
            Self::Bt2020 => Primaries::BT2020,
            Self::DisplayP3 => P3,
            Self::DciP3 => Primaries {
                white: [0.314, 0.351],
                ..P3
            },
            Self::AdobeRgb => Primaries {
                green: [0.21, 0.71],
                ..Primaries::BT709
            },
        }
    }
}

/// luminances in cd/m²
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Luminances {
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) reference: f64,
}

/// how a target encodes a converted surface
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum ColorTarget {
    /// SDR outputs and every capture: clamped to SDR white
    Sdr,
    /// the FP16 intermediate of an HDR output, 1.0 being SDR white
    Hdr { sdr_brightness: u16 },
}

impl ColorTarget {
    fn reference_white(self) -> f64 {
        match self {
            Self::Sdr => f64::from(REFERENCE_WHITE),
            Self::Hdr { sdr_brightness } => f64::from(sdr_brightness),
        }
    }
}

/// what an HDR output's EDID says it can show; `None` is unknown
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TargetVolume {
    pub(crate) primaries: Option<Primaries>,
    pub(crate) max_luminance: Option<f32>,
    pub(crate) max_frame_average: Option<f32>,
}

impl TargetVolume {
    /// for outputs with no EDID to read: headless `:hdr` and the native debug render
    pub(crate) const SYNTHETIC: Self = Self {
        primaries: Some(NamedPrimaries::DisplayP3.primaries()),
        max_luminance: Some(1000.0),
        max_frame_average: Some(400.0),
    };
}

/// an immutable image description, as the protocol's info events report it
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImageDescription {
    pub(crate) tf: TransferFunction,
    pub(crate) primaries: Primaries,
    pub(crate) primaries_named: Option<NamedPrimaries>,
    pub(crate) luminances: Luminances,
    pub(crate) target_primaries: Primaries,
    pub(crate) target_luminance: (f64, f64),
    pub(crate) max_cll: Option<f64>,
    pub(crate) max_fall: Option<f64>,
    /// Windows-origin content takes the target's reference white, so games
    /// reach the panel at the luminance they asked for
    pub(crate) windows: bool,
}

/// uniforms of the conversion program, all set on every draw
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Conversion {
    /// 0 power curve, 1 linear, 2 PQ
    pub(crate) tf: f32,
    pub(crate) power: f32,
    /// decoded signal to "1.0 is reference white"
    pub(crate) scale: f32,
    /// the brightest relative value the description allows
    pub(crate) max: f32,
    /// source primaries to BT.709, column-major
    pub(crate) matrix: [f32; 9],
    pub(crate) sdr: bool,
}

impl Conversion {
    /// the premultiplied conversion in `convert.frag`, for single-pixel buffers
    pub(crate) fn convert_rgba(self, [r, g, b, a]: [f32; 4]) -> [f32; 4] {
        if a <= 0.0 {
            return [0.0; 4];
        }
        let signed_power = |x: f32, power| x.abs().powf(power).copysign(x);
        let signal = [r / a, g / a, b / a];
        let decoded = if self.tf < 0.5 {
            signal.map(|x| signed_power(x, self.power))
        } else if self.tf < 1.5 {
            signal
        } else {
            signal.map(|x| (pq::decode(f64::from(x)) / 10000.0) as f32)
        };
        let linear = (Vec3::from_array(decoded) * self.scale).min(Vec3::splat(self.max));
        let linear = Mat3::from_cols_array(&self.matrix) * linear;
        let linear = if self.sdr {
            linear.clamp(Vec3::ZERO, Vec3::ONE)
        } else {
            linear
        };
        let [r, g, b] = linear.to_array().map(|x| signed_power(x, 1.0 / 2.2) * a);
        [r, g, b, a]
    }
}

impl TransferFunction {
    fn default_luminances(self) -> Luminances {
        let (min, max, reference) = match self {
            Self::Bt1886 => (0.01, 100.0, 100.0),
            Self::St2084Pq => (0.005, 10000.005, 203.0),
            Self::Gamma22 | Self::Srgb | Self::ExtLinear | Self::Power(_) => (0.2, 80.0, 80.0),
        };
        Luminances {
            min,
            max,
            reference,
        }
    }
}

impl ImageDescription {
    fn named(tf: TransferFunction, named: NamedPrimaries, luminances: Luminances) -> Self {
        let primaries = named.primaries();
        Self {
            tf,
            primaries,
            primaries_named: Some(named),
            luminances,
            target_primaries: primaries,
            target_luminance: (luminances.min, luminances.max),
            max_cll: None,
            max_fall: None,
            windows: false,
        }
    }

    /// what an SDR output expects
    pub(crate) fn sdr_output() -> Self {
        let tf = TransferFunction::Gamma22;
        Self::named(tf, NamedPrimaries::Srgb, tf.default_luminances())
    }

    /// what an HDR output expects: PQ with BT.2020 primaries, its target from the EDID
    pub(crate) fn hdr_output(sdr_brightness: u16, volume: TargetVolume) -> Self {
        let min = 0.005;
        let mut description = Self::named(
            TransferFunction::St2084Pq,
            NamedPrimaries::Bt2020,
            Luminances {
                min,
                max: min + 10000.0,
                reference: f64::from(sdr_brightness),
            },
        );
        description.target_primaries = volume.primaries.unwrap_or(Primaries::BT2020);
        description.target_luminance = (min, volume.max_luminance.map_or(1000.0, f64::from));
        description.max_cll = volume.max_luminance.map(f64::from);
        description.max_fall = volume.max_frame_average.map(f64::from);
        description
    }

    /// `create_windows_scrgb`: extended linear sRGB, 1.0 at 80 cd/m²
    pub(crate) fn windows_scrgb() -> Self {
        let mut description = Self::named(
            TransferFunction::ExtLinear,
            NamedPrimaries::Srgb,
            Luminances {
                min: 0.0,
                max: 10000.0,
                reference: f64::from(REFERENCE_WHITE),
            },
        );
        description.windows = true;
        description
    }

    /// `create_windows_bt2100`: PQ with BT.2020 primaries
    pub(crate) fn windows_bt2100() -> Self {
        let tf = TransferFunction::St2084Pq;
        let mut description = Self::named(tf, NamedPrimaries::Bt2020, tf.default_luminances());
        description.windows = true;
        description
    }

    /// whether drawing it unconverted is already right
    pub(crate) fn is_identity(&self) -> bool {
        let close =
            |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        let srgb = Primaries::BT709;
        matches!(self.tf, TransferFunction::Gamma22 | TransferFunction::Srgb)
            && !self.windows
            && close(self.primaries.red, srgb.red)
            && close(self.primaries.green, srgb.green)
            && close(self.primaries.blue, srgb.blue)
            && close(self.primaries.white, srgb.white)
            && self.luminances.max == self.luminances.reference
    }

    /// `None` only for primaries without a valid matrix, which creation already refused
    pub(crate) fn conversion(&self, target: ColorTarget) -> Option<Conversion> {
        let reference = if self.windows {
            target.reference_white()
        } else {
            self.luminances.reference
        };
        let (tf, power, one) = match self.tf {
            TransferFunction::Gamma22 | TransferFunction::Srgb => (0.0, 2.2, self.luminances.max),
            TransferFunction::Bt1886 => (0.0, 2.4, self.luminances.max),
            TransferFunction::Power(eexp) => (0.0, f64::from(eexp) / 10000.0, self.luminances.max),
            TransferFunction::ExtLinear if self.windows => (1.0, 1.0, SCRGB_ONE),
            TransferFunction::ExtLinear => (1.0, 1.0, self.luminances.max),
            TransferFunction::St2084Pq => (2.0, 1.0, 10000.0),
        };
        // PQ carries absolute luminance, so clip to the claimed target; apps
        // sending wrong metadata then look the same on every path
        let max = match self.tf {
            TransferFunction::St2084Pq => (self.target_luminance.1 / reference) as f32,
            _ => UNCLIPPED,
        };
        let matrix = self.primaries.conversion(Primaries::BT709)?;
        Some(Conversion {
            tf,
            power: power as f32,
            scale: (one / reference) as f32,
            max,
            matrix: matrix.as_mat3().to_cols_array(),
            sdr: target == ColorTarget::Sdr,
        })
    }
}

#[cfg(test)]
mod tests;
