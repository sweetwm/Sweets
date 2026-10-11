//! SMPTE ST 2084 on the CPU: the reference the GPU encoder is judged against, and the cursor encoder

use std::collections::HashMap;

use glam::{DMat3, DVec3};

use super::Primaries;

const M1: f64 = 2610.0 / 16384.0;
const M2: f64 = 2523.0 / 4096.0 * 128.0;
const C1: f64 = 3424.0 / 4096.0;
const C2: f64 = 2413.0 / 4096.0 * 32.0;
const C3: f64 = 2392.0 / 4096.0 * 32.0;

pub(crate) fn encode(nits: f64) -> f64 {
    let power = (nits / 10000.0).clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * power) / (1.0 + C3 * power)).powf(M2)
}

#[cfg(test)]
fn decode(code: f64) -> f64 {
    let power = code.clamp(0.0, 1.0).powf(1.0 / M2);
    ((power - C1).max(0.0) / (C2 - C3 * power)).powf(1.0 / M1) * 10000.0
}

/// Encodes premultiplied sRGB rows, little-endian ARGB8888 (or XRGB8888 when
/// "opaque"), into packed premultiplied ARGB8888 PQ, the same math as the GPU
/// encoder. `None` when the rows do not hold "size"
pub(crate) fn encode_argb8888(
    pixels: &[u8],
    stride: usize,
    (width, height): (usize, usize),
    opaque: bool,
    sdr_white: u16,
) -> Option<Vec<u8>> {
    let Some(matrix) = Primaries::BT709.conversion(Primaries::BT2020) else {
        unreachable!("the BT.709 and BT.2020 constants are valid primaries");
    };
    let row_bytes = width.checked_mul(4)?;
    let mut encoded = Vec::with_capacity(row_bytes.checked_mul(height)?);
    // cursor images hold few distinct pixels, and each costs six powf
    let mut seen = HashMap::new();
    for row in 0..height {
        let start = row.checked_mul(stride)?;
        let row = pixels.get(start..start.checked_add(row_bytes)?)?;
        for pixel in row.chunks_exact(4) {
            let &[b, g, r, a] = pixel else {
                unreachable!("chunks_exact yields four bytes");
            };
            let pixel = [b, g, r, if opaque { 255 } else { a }];
            encoded.extend(
                *seen
                    .entry(pixel)
                    .or_insert_with(|| encode_pixel(pixel, matrix, sdr_white)),
            );
        }
    }
    Some(encoded)
}

fn encode_pixel([b, g, r, a]: [u8; 4], matrix: DMat3, sdr_white: u16) -> [u8; 4] {
    if a == 0 {
        return [0; 4];
    }
    let alpha = f64::from(a) / 255.0;
    let decode = |channel: u8| (f64::from(channel) / 255.0 / alpha).min(1.0).powf(2.2);
    let nits = matrix * DVec3::new(decode(r), decode(g), decode(b)) * f64::from(sdr_white);
    let [r, g, b] = nits
        .to_array()
        .map(|nits| (encode(nits) * alpha * 255.0).round() as u8);
    [b, g, r, a]
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, encode_argb8888};

    #[test]
    fn st2084_anchors_and_round_trips() {
        for (nits, code) in [
            (100.0, 520.0),
            (203.0, 594.0),
            (1000.0, 769.0),
            (10000.0, 1023.0),
        ] {
            assert!((encode(nits) * 1023.0 - code).abs() < 0.5, "{nits} cd/m²");
            assert!((decode(encode(nits)) - nits).abs() < 1e-6);
        }
        assert_eq!(decode(0.0), 0.0);
        assert_eq!(encode(-1.0), encode(0.0));
        assert_eq!(encode(20000.0), encode(10000.0));
    }

    /// byte order, premultiplication and white level are invisible on an SDR monitor
    #[test]
    fn cursor_pixels_encode_premultiplied_bgra_against_the_reference() {
        let code = |nits: f64, alpha: f64| (encode(nits) * alpha * 255.0).round() as u8;
        let white = code(203.0, 1.0);
        assert_eq!(white, 148);
        // white, BT.709 red, half-alpha white, transparent; then a padded stride
        let pixels = [
            255, 255, 255, 255, 0, 0, 255, 255, 128, 128, 128, 128, 0, 0, 0, 0, 9, 9, 9, 9,
        ];
        let encoded = encode_argb8888(&pixels, 20, (4, 1), false, 203).expect("rows");
        assert_eq!(encoded[..4], [white, white, white, 255]);
        // BT.709 red in BT.2020 is 0.6274 red, 0.0691 green and 0.0164 blue
        let red = [
            code(0.0164 * 203.0, 1.0),
            code(0.0691 * 203.0, 1.0),
            code(0.6274 * 203.0, 1.0),
            255,
        ];
        assert!(
            encoded[4..8]
                .iter()
                .zip(red)
                .all(|(a, b)| a.abs_diff(b) <= 1)
        );
        let half = code(203.0, 128.0 / 255.0);
        assert_eq!(encoded[8..12], [half, half, half, 128]);
        assert_eq!(encoded[12..], [0; 4]);
        // XRGB8888 ignores its padding byte, and a short buffer is refused
        let opaque = encode_argb8888(&[255, 255, 255, 0], 4, (1, 1), true, 203).expect("row");
        assert_eq!(opaque, [white, white, white, 255]);
        assert!(encode_argb8888(&pixels, 20, (4, 2), false, 203).is_none());
    }
}
