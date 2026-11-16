use std::{fs::File, io::Read, time::Duration};

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Transform},
};

use super::asset::{CursorAsset, CursorFrame};

const FILE_BYTE_LIMIT: u64 = 8 * 1024 * 1024;
const DECODE_BYTE_LIMIT: u64 = 16 * 1024 * 1024;
const ASSET_BYTE_LIMIT: usize = 4 * 1024 * 1024;
const TOC_LIMIT: u32 = 512;
const FRAME_LIMIT: usize = 64;
const DIMENSION_LIMIT: u32 = 512;
const FRAME_DELAY_LIMIT_MS: u32 = 10_000;
const CYCLE_LIMIT_MS: u64 = 60_000;

pub(super) fn decode(
    path: &std::path::Path,
    requested_size: u32,
    scale: i32,
) -> Result<CursorAsset, String> {
    let metadata = path
        .metadata()
        .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
    if !metadata.is_file() || metadata.len() > FILE_BYTE_LIMIT {
        return Err(format!(
            "{} is not a regular cursor file within the {} byte limit",
            path.display(),
            FILE_BYTE_LIMIT
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)
        .and_then(|file| {
            file.take(FILE_BYTE_LIMIT + 1)
                .read_to_end(&mut bytes)
                .map(|_| ())
        })
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    if bytes.len() as u64 > FILE_BYTE_LIMIT {
        return Err(format!("{} exceeds the cursor file limit", path.display()));
    }
    validate_headers(&bytes)?;
    let images = xcursor::parser::parse_xcursor(&bytes)
        .ok_or_else(|| format!("{} is not a valid XCursor file", path.display()))?;
    let best_size = images
        .iter()
        .map(|image| image.size)
        .min_by_key(|size| size.abs_diff(requested_size))
        .ok_or_else(|| format!("{} contains no cursor images", path.display()))?;
    let mut selected = images.into_iter().filter(|image| image.size == best_size);
    let first = selected
        .next()
        .ok_or_else(|| format!("{} contains no selected cursor frame", path.display()))?;
    let dimensions = (first.width, first.height);
    let mut selected = std::iter::once(first)
        .chain(selected)
        .filter(|image| (image.width, image.height) == dimensions)
        .collect::<Vec<_>>();
    let bytes = selected
        .iter()
        .try_fold(0_usize, |total, image| {
            total.checked_add(image.pixels_rgba.len())
        })
        .ok_or_else(|| "cursor asset byte count overflowed".to_owned())?;
    validate_selected_limits(path, selected.len(), bytes)?;
    let animated = selected.len() > 1;
    let mut cycle_ms = 0_u64;
    let mut frames = Vec::with_capacity(selected.len());
    for mut image in selected.drain(..) {
        if animated && (image.delay == 0 || image.delay > FRAME_DELAY_LIMIT_MS) {
            return Err(format!("{} has an invalid animation delay", path.display()));
        }
        cycle_ms = cycle_ms
            .checked_add(u64::from(image.delay))
            .ok_or_else(|| "cursor animation duration overflowed".to_owned())?;
        if cycle_ms > CYCLE_LIMIT_MS {
            return Err(format!("{} animation cycle is too long", path.display()));
        }
        let x11_rgba = image.pixels_rgba.clone().into();
        let x11_size = (image.width as u16, image.height as u16);
        let x11_hotspot = (image.xhot as u16, image.yhot as u16);
        // xCursor exposes RGBA bytes, while ARGB8888 is BGRA in little-endian
        // memory. Swap red and blue once before renderer import.
        for pixel in image.pixels_rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let size = (image.width as i32, image.height as i32);
        let buffer = MemoryRenderBuffer::from_slice(
            &image.pixels_rgba,
            Fourcc::Argb8888,
            size,
            scale,
            Transform::Normal,
            None,
        );
        frames.push(CursorFrame {
            buffer,
            hotspot: Point::<f64, Logical>::from((
                f64::from(image.xhot) / f64::from(scale),
                f64::from(image.yhot) / f64::from(scale),
            )),
            x11_rgba,
            x11_size,
            x11_hotspot,
            delay: Duration::from_millis(u64::from(image.delay)),
        });
    }
    Ok(CursorAsset {
        frames: frames.into(),
        bytes,
        cycle: Duration::from_millis(cycle_ms),
    })
}

fn validate_selected_limits(
    path: &std::path::Path,
    frame_count: usize,
    bytes: usize,
) -> Result<(), String> {
    if frame_count == 0 || frame_count > FRAME_LIMIT {
        return Err(format!(
            "{} selected frame count exceeds {FRAME_LIMIT}",
            path.display()
        ));
    }
    if bytes > ASSET_BYTE_LIMIT {
        return Err(format!(
            "{} selected cursor asset exceeds {ASSET_BYTE_LIMIT} bytes",
            path.display()
        ));
    }
    Ok(())
}

fn validate_headers(bytes: &[u8]) -> Result<(), String> {
    if bytes.get(0..4) != Some(b"Xcur") {
        return Err("cursor file has an invalid magic value".to_owned());
    }
    let header = read_u32(bytes, 4)?;
    let toc_count = read_u32(bytes, 12)?;
    if header < 16 || header as usize > bytes.len() {
        return Err("cursor file has an invalid header length".to_owned());
    }
    if toc_count > TOC_LIMIT {
        return Err(format!(
            "cursor file has more than {TOC_LIMIT} table entries"
        ));
    }
    let toc_bytes = u64::from(toc_count) * 12;
    if u64::from(header).saturating_add(toc_bytes) > bytes.len() as u64 {
        return Err("cursor table extends beyond the file".to_owned());
    }
    let mut decoded_bytes = 0_u64;
    for index in 0..toc_count {
        let offset = header as usize + index as usize * 12;
        if read_u32(bytes, offset)? != 0xfffd_0002 {
            continue;
        }
        let image_offset = read_u32(bytes, offset + 8)? as usize;
        let width = read_u32(bytes, image_offset + 16)?;
        let height = read_u32(bytes, image_offset + 20)?;
        let xhot = read_u32(bytes, image_offset + 24)?;
        let yhot = read_u32(bytes, image_offset + 28)?;
        if width == 0
            || height == 0
            || width > DIMENSION_LIMIT
            || height > DIMENSION_LIMIT
            || xhot > width
            || yhot > height
        {
            return Err("cursor frame dimensions or hotspot are out of bounds".to_owned());
        }
        let image_bytes = u64::from(width) * u64::from(height) * 4;
        decoded_bytes = decoded_bytes
            .checked_add(image_bytes)
            .ok_or_else(|| "cursor decoded size overflowed".to_owned())?;
        if decoded_bytes > DECODE_BYTE_LIMIT {
            return Err(format!(
                "cursor decoded data exceeds {DECODE_BYTE_LIMIT} bytes"
            ));
        }
        if image_offset as u64 + 36 + image_bytes > bytes.len() as u64 {
            return Err("cursor frame pixels extend beyond the file".to_owned());
        }
    }
    Ok(())
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "cursor header is truncated".to_owned())?;
    Ok(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        ASSET_BYTE_LIMIT, DIMENSION_LIMIT, FRAME_LIMIT, TOC_LIMIT, validate_headers,
        validate_selected_limits,
    };

    #[test]
    fn xcursor_header_limits_reject_oversized_or_truncated_frames_before_decode() {
        let mut bytes = vec![0_u8; 68];
        bytes[0..4].copy_from_slice(b"Xcur");
        put(&mut bytes, 4, 16);
        put(&mut bytes, 8, 0x0001_0000);
        put(&mut bytes, 12, 1);
        put(&mut bytes, 16, 0xfffd_0002);
        put(&mut bytes, 20, 1);
        put(&mut bytes, 24, 28);
        put(&mut bytes, 28, 36);
        put(&mut bytes, 32, 0xfffd_0002);
        put(&mut bytes, 36, 1);
        put(&mut bytes, 40, 1);
        put(&mut bytes, 44, 1);
        put(&mut bytes, 48, 1);
        assert!(validate_headers(&bytes).is_ok());

        put(&mut bytes, 44, DIMENSION_LIMIT + 1);
        assert!(validate_headers(&bytes).is_err());

        put(&mut bytes, 44, 1);
        put(&mut bytes, 12, TOC_LIMIT + 1);
        assert!(validate_headers(&bytes).is_err());

        put(&mut bytes, 12, 1);
        bytes.truncate(67);
        assert!(validate_headers(&bytes).is_err());
    }

    #[test]
    fn xcursor_header_limits_admit_bounded_animated_theme_tables() {
        const ADWAITA_ANIMATED_TOC_COUNT: u32 = 360;

        let mut bytes = vec![0_u8; 16 + ADWAITA_ANIMATED_TOC_COUNT as usize * 12];
        bytes[0..4].copy_from_slice(b"Xcur");
        put(&mut bytes, 4, 16);
        put(&mut bytes, 8, 0x0001_0000);
        put(&mut bytes, 12, ADWAITA_ANIMATED_TOC_COUNT);

        assert!(validate_headers(&bytes).is_ok());

        bytes.resize(16 + (TOC_LIMIT as usize + 1) * 12, 0);
        put(&mut bytes, 12, TOC_LIMIT + 1);
        assert!(validate_headers(&bytes).is_err());
    }

    #[test]
    fn selected_asset_limits_admit_common_60_frame_animation() {
        let path = Path::new("animated-cursor");

        assert!(validate_selected_limits(path, 60, 138_240).is_ok());
        assert!(validate_selected_limits(path, FRAME_LIMIT + 1, 138_240).is_err());
        assert!(validate_selected_limits(path, 60, ASSET_BYTE_LIMIT + 1).is_err());
    }

    fn put(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
}
