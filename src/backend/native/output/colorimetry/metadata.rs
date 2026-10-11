//! the kernel's `struct hdr_output_metadata`, as explicit native-endian bytes
//! so its two padding bytes are always zero

use super::super::super::edid::ColorCharacteristics;
use crate::color::Primaries;

pub(in crate::backend::native) type Infoframe = [u8; 32];

const SMPTE_ST2084: u8 = 2;

/// EDID values only: unknown luminances stay 0, and missing chromaticities
/// fall back to BT.2020, since a sink without them washes HDR out
pub(in crate::backend::native) fn infoframe(color: &ColorCharacteristics) -> Infoframe {
    let mut bytes = [0; 32];
    bytes[4] = SMPTE_ST2084;
    let bt2020 = Primaries::BT2020;
    let fallback = [bt2020.red, bt2020.green, bt2020.blue, bt2020.white]
        .map(|point| point.map(|coordinate| coordinate as f32));
    let points = color.chromaticities.unwrap_or(fallback);
    for (index, coordinate) in points.iter().flatten().enumerate() {
        put(
            &mut bytes,
            6 + index * 2,
            Some(*coordinate),
            50_000.0,
            50_000,
        );
    }
    let hdr = color.hdr.as_ref();
    // the frame average is what the panel can always show; the peak makes sinks tone-map harder
    let average = hdr.and_then(|hdr| hdr.max_frame_average);
    put(&mut bytes, 22, average, 1.0, u16::MAX);
    put(
        &mut bytes,
        24,
        hdr.and_then(|hdr| hdr.min_luminance),
        10_000.0,
        u16::MAX,
    );
    put(&mut bytes, 26, average, 1.0, u16::MAX);
    put(&mut bytes, 28, average, 1.0, u16::MAX);
    bytes
}

fn put(bytes: &mut Infoframe, offset: usize, value: Option<f32>, scale: f32, max: u16) {
    let value = value.filter(|value| value.is_finite()).unwrap_or(0.0);
    let value = (value * scale).round().clamp(0.0, f32::from(max)) as u16;
    bytes[offset..offset + 2].copy_from_slice(&value.to_ne_bytes());
}

#[cfg(test)]
mod tests {
    use super::{super::super::super::edid::HdrStaticMetadata, *};

    fn field(bytes: &Infoframe, offset: usize) -> u16 {
        u16::from_ne_bytes([bytes[offset], bytes[offset + 1]])
    }

    #[test]
    fn infoframe_keeps_uapi_offsets_primary_order_units_and_padding() {
        let color = ColorCharacteristics {
            chromaticities: Some([[0.1, 0.2], [0.3, 0.4], [0.5, 0.6], [0.7, 0.8]]),
            hdr: Some(HdrStaticMetadata {
                pq: true,
                type1: true,
                max_luminance: Some(1000.0),
                max_frame_average: Some(301.833),
                min_luminance: Some(0.304_553),
            }),
            ..ColorCharacteristics::default()
        };
        let bytes = infoframe(&color);
        assert_eq!(&bytes[..6], &[0, 0, 0, 0, 2, 0]);
        // red, green, blue, then white, as IGT's kms_hdr and KWin write them
        let expected = [5000, 10_000, 15_000, 20_000, 25_000, 30_000, 35_000, 40_000];
        for (index, value) in expected.into_iter().enumerate() {
            assert_eq!(field(&bytes, 6 + index * 2), value, "chromaticity {index}");
        }
        // the frame average fills every maximum; the peak is never sent
        assert_eq!(field(&bytes, 22), 302);
        // 0.0001 cd/m² units: 0.3 cd/m² is 3046, not 0
        assert_eq!(field(&bytes, 24), 3046);
        assert_eq!(field(&bytes, 26), 302);
        assert_eq!(field(&bytes, 28), 302);
        assert_eq!(&bytes[30..], &[0, 0]);
    }

    #[test]
    fn infoframe_never_sends_zero_chromaticities_or_invented_luminance() {
        let bytes = infoframe(&ColorCharacteristics {
            hdr: Some(HdrStaticMetadata {
                pq: true,
                type1: true,
                max_luminance: None,
                max_frame_average: Some(f32::INFINITY),
                min_luminance: Some(100.0),
            }),
            ..ColorCharacteristics::default()
        });
        let bt2020 = [35_400, 14_600, 8500, 39_850, 6550, 2300, 15_635, 16_450];
        for (index, value) in bt2020.into_iter().enumerate() {
            assert_eq!(field(&bytes, 6 + index * 2), value, "chromaticity {index}");
        }
        assert_eq!(field(&bytes, 22), 0);
        assert_eq!(field(&bytes, 24), u16::MAX);
        assert_eq!(&bytes[26..], &[0; 6]);
    }
}
