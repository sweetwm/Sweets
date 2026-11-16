//! EDID chromaticities and CTA-861 HDR static metadata

use super::{BLOCK_LEN, HEADER};

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::backend::native) struct ColorCharacteristics {
    /// red, green, blue and white xy, absent when missing or not physically real
    pub(in crate::backend::native) chromaticities: Option<[[f32; 2]; 4]>,
    pub(in crate::backend::native) bt2020_rgb: bool,
    pub(in crate::backend::native) bt2020_ycc: bool,
    pub(in crate::backend::native) hdr: Option<HdrStaticMetadata>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::backend::native) struct HdrStaticMetadata {
    pub(in crate::backend::native) pq: bool,
    pub(in crate::backend::native) type1: bool,
    /// desired content luminances in cd/m², absent when the sink leaves them unspecified
    pub(in crate::backend::native) max_luminance: Option<f32>,
    pub(in crate::backend::native) max_frame_average: Option<f32>,
    pub(in crate::backend::native) min_luminance: Option<f32>,
}

pub(super) fn parse(blob: &[u8]) -> ColorCharacteristics {
    let Some(base) = blob
        .get(..BLOCK_LEN)
        .filter(|base| base.starts_with(&HEADER))
    else {
        return ColorCharacteristics::default();
    };
    let mut color = ColorCharacteristics {
        chromaticities: chromaticities(base).filter(is_real),
        ..ColorCharacteristics::default()
    };
    let extensions = base.get(126).copied().map_or(0, usize::from);
    for block in blob
        .get(BLOCK_LEN..)
        .unwrap_or_default()
        .as_chunks::<BLOCK_LEN>()
        .0
        .iter()
        .take(extensions)
    {
        let Some(extension) = parse_cta(block) else {
            continue;
        };
        color.bt2020_rgb |= extension.bt2020_rgb;
        color.bt2020_ycc |= extension.bt2020_ycc;
        if let Some(hdr) = extension.hdr
            && (color.hdr.is_none() || (hdr.pq && hdr.type1))
        {
            color.hdr = Some(hdr);
        }
    }
    color
}

fn chromaticities(base: &[u8]) -> Option<[[f32; 2]; 4]> {
    let [rg, bw, rx, ry, gx, gy, bx, by, wx, wy] = *base.get(25..35)? else {
        return None;
    };
    let coordinate =
        |high: u8, low: u8| f32::from((u16::from(high) << 2) | u16::from(low)) / 1024.0;
    Some([
        [coordinate(rx, rg >> 6), coordinate(ry, (rg >> 4) & 3)],
        [coordinate(gx, (rg >> 2) & 3), coordinate(gy, rg & 3)],
        [coordinate(bx, bw >> 6), coordinate(by, (bw >> 4) & 3)],
        [coordinate(wx, (bw >> 2) & 3), coordinate(wy, bw & 3)],
    ])
}

/// CIE 1931 2° spectral locus from 380 to 700 nm; the purple line closes it
const SPECTRAL_LOCUS: [[f32; 2]; 29] = [
    [0.1741, 0.0050],
    [0.1714, 0.0051],
    [0.1689, 0.0069],
    [0.1644, 0.0109],
    [0.1566, 0.0177],
    [0.1440, 0.0297],
    [0.1241, 0.0578],
    [0.1096, 0.0868],
    [0.0913, 0.1327],
    [0.0687, 0.2007],
    [0.0454, 0.2950],
    [0.0235, 0.4127],
    [0.0082, 0.5384],
    [0.0039, 0.6548],
    [0.0139, 0.7502],
    [0.0389, 0.8120],
    [0.0743, 0.8338],
    [0.1142, 0.8262],
    [0.1547, 0.8059],
    [0.2296, 0.7543],
    [0.3016, 0.6923],
    [0.3731, 0.6245],
    [0.4441, 0.5547],
    [0.5125, 0.4866],
    [0.5752, 0.4242],
    [0.6270, 0.3725],
    [0.6915, 0.3083],
    [0.7190, 0.2809],
    [0.7347, 0.2653],
];
/// covers the sampled locus cutting inside the curve and EDID's 10-bit rounding,
/// so BT.2020's monochromatic primaries still count as real
const LOCUS_TOLERANCE: f32 = 0.005;

/// each point lies inside the horseshoe, and the white point lies strictly inside
/// the primaries' triangle, which also rules out collinear primaries
fn is_real(points: &[[f32; 2]; 4]) -> bool {
    let [red, green, blue, white] = *points;
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let orientation = cross(red, green, blue);
    points
        .iter()
        .all(|point| point[1] > 0.0 && in_locus(*point))
        && [
            cross(red, green, white),
            cross(green, blue, white),
            cross(blue, red, white),
        ]
        .iter()
        .all(|side| side * orientation > 0.0)
}

fn in_locus([x, y]: [f32; 2]) -> bool {
    let mut inside = false;
    let mut near = false;
    let edges = SPECTRAL_LOCUS
        .iter()
        .zip(SPECTRAL_LOCUS.iter().cycle().skip(1));
    for (&[ax, ay], &[bx, by]) in edges {
        if (ay > y) != (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay) {
            inside = !inside;
        }
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        near |= (x - ax - t * dx).hypot(y - ay - t * dy) <= LOCUS_TOLERANCE;
    }
    inside || near
}

fn parse_cta(block: &[u8]) -> Option<ColorCharacteristics> {
    let [0x02, revision, end, ..] = *block else {
        return None;
    };
    if revision < 3 || !(4..=127).contains(&end) {
        return None;
    }
    let mut data = block.get(4..usize::from(end))?;
    let mut color = ColorCharacteristics::default();
    while let Some((&header, rest)) = data.split_first() {
        if header == 0 {
            break;
        }
        let length = usize::from(header & 0x1f);
        // a block running past the collection discards the whole extension
        let payload = rest.get(..length)?;
        data = rest.get(length..)?;
        if header >> 5 != 7 {
            continue;
        }
        match payload {
            [0x05, flags, _, ..] => {
                color.bt2020_rgb |= flags & 0x80 != 0;
                color.bt2020_ycc |= flags & 0x40 != 0;
            }
            [0x06, eotfs, descriptors, luminances @ ..] => {
                color.hdr = Some(hdr_metadata(*eotfs, *descriptors, luminances));
            }
            _ => {}
        }
    }
    Some(color)
}

/// CTA-861 allows the luminance bytes to be missing or zero; that still means HDR
fn hdr_metadata(eotfs: u8, descriptors: u8, luminances: &[u8]) -> HdrStaticMetadata {
    let maximum = |code: &u8| (*code != 0).then(|| 50.0 * 2.0_f32.powf(f32::from(*code) / 32.0));
    let max_luminance = luminances.first().and_then(maximum);
    // the minimum is encoded relative to the maximum
    let min_luminance = luminances
        .get(2)
        .filter(|code| **code != 0)
        .zip(max_luminance)
        .map(|(code, max)| max * (f32::from(*code) / 255.0).powi(2) / 100.0);
    HdrStaticMetadata {
        pq: eotfs & 0x04 != 0,
        type1: descriptors & 0x01 != 0,
        max_luminance,
        max_frame_average: luminances.get(1).and_then(maximum),
        min_luminance,
    }
}

#[cfg(test)]
mod tests;
