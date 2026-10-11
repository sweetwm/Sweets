//! `wp_image_description_creator_params_v1` state, validated as the XML asks

use super::{ImageDescription, Luminances, NamedPrimaries, Primaries, TransferFunction};

/// the creator's protocol errors, by the XML's names
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ParamsError {
    IncompleteSet,
    AlreadySet,
    InvalidTf,
    InvalidLuminance,
}

/// larger values are what broken apps send, so they count as unknown
const NONSENSE_LUMINANCE: f64 = 10000.0;

#[derive(Clone, Debug, Default)]
pub(crate) struct DescriptionParams {
    tf: Option<TransferFunction>,
    primaries: Option<(Primaries, Option<NamedPrimaries>)>,
    luminances: Option<Luminances>,
    mastering_primaries: Option<Primaries>,
    mastering_luminance: Option<(f64, f64)>,
    max_cll: Option<f64>,
    max_fall: Option<f64>,
}

fn set<T>(slot: &mut Option<T>, value: T) -> Result<(), ParamsError> {
    if slot.is_some() {
        return Err(ParamsError::AlreadySet);
    }
    *slot = Some(value);
    Ok(())
}

/// chromaticity × 1M, in red, green, blue, white order
pub(crate) fn primaries_from_protocol(values: [i32; 8]) -> Primaries {
    let point = |x: i32, y: i32| [f64::from(x) / 1e6, f64::from(y) / 1e6];
    Primaries {
        red: point(values[0], values[1]),
        green: point(values[2], values[3]),
        blue: point(values[4], values[5]),
        white: point(values[6], values[7]),
    }
}

impl DescriptionParams {
    /// the caller has already refused names this client was not offered
    pub(crate) fn set_tf(&mut self, tf: TransferFunction) -> Result<(), ParamsError> {
        if let TransferFunction::Power(eexp) = tf
            && !(10_000..=100_000).contains(&eexp)
        {
            return Err(ParamsError::InvalidTf);
        }
        set(&mut self.tf, tf)
    }

    pub(crate) fn set_primaries(
        &mut self,
        primaries: Primaries,
        named: Option<NamedPrimaries>,
    ) -> Result<(), ParamsError> {
        set(&mut self.primaries, (primaries, named))
    }

    /// `min` × 10000, `max` and `reference` in whole cd/m²
    pub(crate) fn set_luminances(
        &mut self,
        min: u32,
        max: u32,
        reference: u32,
    ) -> Result<(), ParamsError> {
        let min = f64::from(min) / 10000.0;
        let (max, reference) = (f64::from(max), f64::from(reference));
        if max <= min || reference <= min {
            return Err(ParamsError::InvalidLuminance);
        }
        set(
            &mut self.luminances,
            Luminances {
                min,
                max,
                reference,
            },
        )
    }

    pub(crate) fn set_mastering_primaries(
        &mut self,
        primaries: Primaries,
    ) -> Result<(), ParamsError> {
        set(&mut self.mastering_primaries, primaries)
    }

    pub(crate) fn set_mastering_luminance(
        &mut self,
        min: u32,
        max: u32,
    ) -> Result<(), ParamsError> {
        let min = f64::from(min) / 10000.0;
        let max = f64::from(max);
        if max <= min {
            return Err(ParamsError::InvalidLuminance);
        }
        set(&mut self.mastering_luminance, (min, max))
    }

    pub(crate) fn set_max_cll(&mut self, value: u32) -> Result<(), ParamsError> {
        set(&mut self.max_cll, f64::from(value))
    }

    pub(crate) fn set_max_fall(&mut self, value: u32) -> Result<(), ParamsError> {
        set(&mut self.max_fall, f64::from(value))
    }

    /// the outer error is a protocol error; the inner one is the graceful
    /// `failed(unsupported)` message
    pub(crate) fn create(
        self,
        version: u32,
    ) -> Result<Result<ImageDescription, &'static str>, ParamsError> {
        let (Some(tf), Some((primaries, primaries_named))) = (self.tf, self.primaries) else {
            return Err(ParamsError::IncompleteSet);
        };
        // 0 is CTA-861's "unknown", which Mesa sends for an unset level
        let set_level = |level: Option<f64>| level.filter(|level| *level > 0.0);
        let (max_cll, max_fall) = (set_level(self.max_cll), set_level(self.max_fall));
        if let (Some(cll), Some(fall)) = (max_cll, max_fall)
            && fall > cll
        {
            return Err(ParamsError::InvalidLuminance);
        }
        let mut luminances = self.luminances.unwrap_or_else(|| tf.default_luminances());
        if tf == TransferFunction::St2084Pq {
            luminances.max = luminances.min + 10000.0;
        }
        let mastering = self
            .mastering_luminance
            .unwrap_or((luminances.min, luminances.max));
        if version == 1 {
            let outside = |level: Option<f64>| {
                level.is_some_and(|level| level <= mastering.0 || level > mastering.1)
            };
            if outside(max_cll) || outside(max_fall) {
                return Err(ParamsError::InvalidLuminance);
            }
        }
        if primaries.conversion(Primaries::BT709).is_none() {
            return Ok(Err("primaries do not form a valid colour space"));
        }
        let target_primaries = self.mastering_primaries.unwrap_or(primaries);
        if target_primaries.conversion(Primaries::BT709).is_none() {
            return Ok(Err("mastering primaries do not form a valid colour space"));
        }
        let known = |level: Option<f64>| level.filter(|level| *level <= NONSENSE_LUMINANCE);
        let target_luminance = match self.mastering_luminance {
            Some((min, max)) if max <= NONSENSE_LUMINANCE => (min, max),
            _ => (luminances.min, luminances.max),
        };
        Ok(Ok(ImageDescription {
            tf,
            primaries,
            primaries_named,
            luminances,
            target_primaries,
            target_luminance,
            max_cll: known(max_cll),
            max_fall: known(max_fall),
            windows: false,
        }))
    }
}
