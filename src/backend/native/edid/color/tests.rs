use super::{ColorCharacteristics, parse};

// LG DP-4 base block with serial fields redacted and checksum repaired
const LG_BASE: &str = concat!(
    "00ffffffffffff001e6d9e5c0000000004230104b5462878fa21a5aa534da625",
    "0e5054210800d1c061400101010101010101010101014dd000a0f0703e803020",
    "3500b9882100001a000000fd00283c1e873c000a202020202020000000fc004c",
    "4720554c54524146494e450a000000ff004141413030303041414141300a01c0",
);
// real CTA blocks carry no serial identifiers
const LG_CTA: &str = concat!(
    "02031f7223090707830100004401030410e2006ae305c000e606050153535104",
    "740030f2705a80b0588a00b9882100001e565e00a0a0a0295030203500b98821",
    "00001a1a3680a070381f402a263500b9882100001a0000000000000000000000",
    "00000000000000000000000000000000000000000000000000000000000000f7",
);
const DELL_CTA: &str = concat!(
    "02031cf14f90050403020716010611121513141f230907078301000040e7006a",
    "a0a067500820980455502100001a011d8018711c1620582c250055502100009e",
    "011d007251d01e206e28550055502100001e8c0ad08a20e02d10103e96005550",
    "2100001800000000000000000000000000000000000000000000000000000042",
);
const BT2020_D65: [[f32; 2]; 4] = [
    [0.708, 0.292],
    [0.170, 0.797],
    [0.131, 0.046],
    [0.3127, 0.3290],
];

fn decode(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("ASCII fixture"), 16)
                .expect("hex fixture")
        })
        .collect()
}

fn edid(extension: &[u8]) -> Vec<u8> {
    let mut blob = decode(LG_BASE);
    assert_eq!(blob.len(), 128);
    assert_eq!(extension.len(), 128);
    blob.extend_from_slice(extension);
    blob
}

fn cta(data: &[u8]) -> Vec<u8> {
    let mut block = vec![0; 128];
    block[..4].copy_from_slice(&[2, 3, (4 + data.len()) as u8, 0]);
    block[4..4 + data.len()].copy_from_slice(data);
    block
}

/// the LG base block carrying `points` as 10-bit EDID chromaticities
fn with_chromaticities(points: [[f32; 2]; 4]) -> Vec<u8> {
    let codes = points
        .as_flattened()
        .iter()
        .map(|value| (value * 1024.0).round() as u16)
        .collect::<Vec<_>>();
    let low = |pair: &[u16]| {
        pair.iter()
            .fold(0, |bits, code| (bits << 2) | (code & 3) as u8)
    };
    let mut blob = decode(LG_BASE);
    blob[25] = low(&codes[..4]);
    blob[26] = low(&codes[4..]);
    for (byte, code) in blob[27..35].iter_mut().zip(&codes) {
        *byte = (code >> 2) as u8;
    }
    blob
}

#[test]
fn real_lg_advertises_pq_and_luminances_while_dell_does_not() {
    let color = parse(&edid(&decode(LG_CTA)));
    assert!(color.bt2020_rgb && color.bt2020_ycc);
    let hdr = color.hdr.expect("LG HDR static metadata");
    assert!(hdr.pq && hdr.type1);
    assert!((hdr.max_luminance.expect("maximum") - 301.833).abs() < 0.001);
    assert_eq!(hdr.max_frame_average, hdr.max_luminance);
    assert!((hdr.min_luminance.expect("minimum") - 0.304553).abs() < 0.00001);
    assert_eq!(
        color.chromaticities,
        Some([
            [680.0 / 1024.0, 334.0 / 1024.0],
            [308.0 / 1024.0, 665.0 / 1024.0],
            [150.0 / 1024.0, 58.0 / 1024.0],
            [321.0 / 1024.0, 337.0 / 1024.0],
        ])
    );
    let dell = parse(&edid(&decode(DELL_CTA)));
    assert!(dell.hdr.is_none());
    assert!(!dell.bt2020_rgb && !dell.bt2020_ycc);
}

#[test]
fn omitted_and_zero_luminances_keep_hdr_support_without_inventing_a_peak() {
    for data in [
        &[0xe3, 6, 5, 1][..],
        &[0xe6, 6, 5, 1, 0, 0, 0][..],
        &[0xe6, 6, 5, 1, 0, 83, 81][..],
    ] {
        let hdr = parse(&edid(&cta(data))).hdr.expect("HDR metadata");
        assert!(hdr.pq && hdr.type1);
        assert_eq!(hdr.max_luminance, None);
        assert_eq!(hdr.min_luminance, None);
    }
}

#[test]
fn extension_count_and_complete_blocks_bound_the_cta_walk() {
    let mut blob = edid(&cta(&[0xe3, 6, 5, 1]));
    blob[126] = 0;
    assert!(parse(&blob).hdr.is_none());
    blob[126] = 2;
    blob[128] = 0x70;
    blob.extend(cta(&[0xe3, 6, 5, 1]));
    assert!(parse(&blob).hdr.is_some());
    for length in 0..blob.len() {
        let color = parse(&blob[..length]);
        assert!(color.hdr.is_none(), "truncated at {length}");
    }
}

#[test]
fn malformed_collections_cannot_claim_hdr_from_a_valid_prefix() {
    for end in [0, 1, 3, 128, 255] {
        let mut block = cta(&[0xe3, 6, 5, 1]);
        block[2] = end;
        assert!(parse(&edid(&block)).hdr.is_none(), "DTD offset {end}");
    }
    for data in [
        &[0xe2, 6, 5][..],
        &[0xe3, 6, 5, 1, 0xff][..],
        &[0xe6, 6, 5, 1][..],
    ] {
        assert!(parse(&edid(&cta(data))).hdr.is_none());
    }
    assert_eq!(parse(&[0; 256]), ColorCharacteristics::default());
}

#[test]
fn only_physically_real_chromaticities_survive() {
    let accepted = parse(&with_chromaticities(BT2020_D65))
        .chromaticities
        .expect("BT.2020 primaries sit on the spectral locus");
    assert!((accepted[1][1] - 0.797).abs() < 0.001);

    let [red, green, blue, white] = BT2020_D65;
    for (case, points) in [
        ("zeroed", [[0.0; 2]; 4]),
        (
            "red outside the horseshoe",
            [[0.9, 0.09], green, blue, white],
        ),
        (
            "green outside the horseshoe",
            [red, [0.05, 0.9], blue, white],
        ),
        ("collinear primaries", [red, [0.42, 0.169], blue, white]),
        ("white outside the gamut", [red, green, blue, [0.5, 0.18]]),
        ("primaries swapped onto white", [white, green, blue, white]),
    ] {
        assert!(
            parse(&with_chromaticities(points)).chromaticities.is_none(),
            "{case}"
        );
    }
}
