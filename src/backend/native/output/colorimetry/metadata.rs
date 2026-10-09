use crate::color::HdrCapability;

pub(super) fn serialize(capability: &HdrCapability) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[4] = 2;
    if let Some(points) = capability.chromaticities {
        for (index, point) in points.iter().enumerate() {
            for (axis, coordinate) in point.iter().enumerate() {
                put(
                    &mut bytes,
                    6 + index * 4 + axis * 2,
                    Some(*coordinate),
                    50000.0,
                    50000,
                );
            }
        }
    }
    put(&mut bytes, 22, capability.max_luminance, 1.0, u16::MAX);
    put(&mut bytes, 24, capability.min_luminance, 10000.0, u16::MAX);
    put(&mut bytes, 26, capability.max_luminance, 1.0, u16::MAX);
    put(&mut bytes, 28, capability.max_frame_average, 1.0, u16::MAX);
    bytes
}

fn put(bytes: &mut [u8; 32], offset: usize, value: Option<f32>, scale: f32, max: u16) {
    let value = value.filter(|value| value.is_finite()).unwrap_or(0.0);
    let value = (value * scale).round().clamp(0.0, f32::from(max)) as u16;
    bytes[offset..offset + 2].copy_from_slice(&value.to_ne_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infoframe_offsets_primary_order_bounds_and_padding_are_deterministic() {
        let capability = HdrCapability {
            chromaticities: Some([[0.1, 0.2], [0.3, 0.4], [0.5, 0.6], [0.7, 0.8]]),
            max_luminance: Some(301.833),
            max_frame_average: Some(200.4),
            min_luminance: Some(0.304553),
        };
        let bytes = serialize(&capability);
        assert_eq!(&bytes[..6], &[0, 0, 0, 0, 2, 0]);
        for (offset, value) in [
            (6, 5000u16),
            (8, 10000),
            (10, 15000),
            (12, 20000),
            (14, 25000),
            (16, 30000),
            (18, 35000),
            (20, 40000),
            (22, 302),
            (24, 3046),
            (26, 302),
            (28, 200),
        ] {
            assert_eq!(&bytes[offset..offset + 2], &value.to_ne_bytes());
        }
        assert_eq!(&bytes[30..], &[0, 0]);
        let missing = HdrCapability {
            chromaticities: None,
            max_luminance: Some(f32::INFINITY),
            max_frame_average: Some(-1.0),
            min_luminance: Some(100.0),
        };
        let bytes = serialize(&missing);
        assert!(bytes[6..24].iter().all(|byte| *byte == 0));
        assert_eq!(&bytes[24..26], &u16::MAX.to_ne_bytes());
        assert_eq!(&bytes[26..], &[0; 6]);
    }
}
