//! CPU reference for SMPTE ST 2084; the GPU encoder in "rendering/color" is judged against it

const M1: f64 = 2610.0 / 16384.0;
const M2: f64 = 2523.0 / 4096.0 * 128.0;
const C1: f64 = 3424.0 / 4096.0;
const C2: f64 = 2413.0 / 4096.0 * 32.0;
const C3: f64 = 2392.0 / 4096.0 * 32.0;

pub(crate) fn encode(nits: f64) -> f64 {
    let power = (nits / 10000.0).clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * power) / (1.0 + C3 * power)).powf(M2)
}

fn decode(code: f64) -> f64 {
    let power = code.clamp(0.0, 1.0).powf(1.0 / M2);
    ((power - C1).max(0.0) / (C2 - C3 * power)).powf(1.0 / M1) * 10000.0
}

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
