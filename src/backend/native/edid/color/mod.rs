//! EDID chromaticities and CTA-861 HDR static metadata

use super::{BLOCK_LEN, HEADER};

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::backend::native) struct ColorCharacteristics {
    /// red, green, blue and white xy coordinates, absent when the base block is invalid
    pub(in crate::backend::native) chromaticities: Option<[[f32; 2]; 4]>,
    pub(in crate::backend::native) bt2020_rgb: bool,
    pub(in crate::backend::native) bt2020_ycc: bool,
    pub(in crate::backend::native) hdr: Option<HdrStaticMetadata>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::backend::native) struct HdrStaticMetadata {
    pub(in crate::backend::native) pq: bool,
    pub(in crate::backend::native) type1: bool,
    pub(in crate::backend::native) max_luminance: Option<f32>,
    pub(in crate::backend::native) max_frame_average: Option<f32>,
    pub(in crate::backend::native) min_luminance: Option<f32>,
}

pub(super) fn parse(blob: &[u8]) -> ColorCharacteristics {
    let Some(base) = blob.get(..BLOCK_LEN).filter(|base| base[..8] == HEADER) else {
        return ColorCharacteristics::default();
    };
    let mut color = ColorCharacteristics {
        chromaticities: chromaticities(base),
        ..ColorCharacteristics::default()
    };
    for block in blob[BLOCK_LEN..]
        .chunks_exact(BLOCK_LEN)
        .take(usize::from(base[126]))
    {
        let Some(extension) = parse_cta(block) else {
            continue;
        };
        color.bt2020_rgb |= extension.bt2020_rgb;
        color.bt2020_ycc |= extension.bt2020_ycc;
        if let Some(hdr) = extension.hdr {
            if color.hdr.is_none() || (hdr.pq && hdr.type1) {
                color.hdr = Some(hdr);
            }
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
    let points = [
        [coordinate(rx, rg >> 6), coordinate(ry, (rg >> 4) & 3)],
        [coordinate(gx, (rg >> 2) & 3), coordinate(gy, rg & 3)],
        [coordinate(bx, bw >> 6), coordinate(by, (bw >> 4) & 3)],
        [coordinate(wx, (bw >> 2) & 3), coordinate(wy, bw & 3)],
    ];
    // zero axes and points outside the xy triangle cannot describe a display
    points
        .iter()
        .all(|[x, y]| *x > 0.0 && *y > 0.0 && x + y <= 1.0)
        .then_some(points)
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

fn hdr_metadata(eotfs: u8, descriptors: u8, luminances: &[u8]) -> HdrStaticMetadata {
    let maximum = |code: &u8| (*code != 0).then(|| 50.0 * 2.0_f32.powf(f32::from(*code) / 32.0));
    let max_luminance = luminances.first().and_then(maximum);
    let min_luminance = luminances.get(2).and_then(|code| {
        // zero luminance code means unspecified, and minimum depends on maximum
        (*code != 0)
            .then(|| max_luminance.map(|max| max * (f32::from(*code) / 255.0).powi(2) / 100.0))
            .flatten()
    });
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
