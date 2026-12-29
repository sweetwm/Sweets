//! artwork is read and rasterized before startup or on the config worker

use std::path::{Path, PathBuf};

use resvg::tiny_skia;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::element::memory::{MemoryBuffer, MemoryRenderBuffer},
    },
    utils::Transform,
};
use sweets_config::{Config, ConfigError};

const MAX_BYTES: u64 = 256 * 1024;
const MAX_EDGE: f32 = 2048.0;
const RASTER_SCALE: f32 = 4.0;
const LOGO: &[u8] = include_bytes!("../rendering/background/sweets-logo.svg");

/// immutable premultiplied RGBA pixels shared by every output and reload baseline
///
/// clones share both the pixels and the texture uploaded for each GPU
#[derive(Clone, Debug)]
pub(crate) struct Artwork {
    pixels: MemoryBuffer,
    pub(crate) buffer: MemoryRenderBuffer,
    pub(crate) size: (i32, i32),
    pub(crate) width: u16,
    pub(crate) opacity: u8,
}

impl PartialEq for Artwork {
    fn eq(&self, other: &Self) -> bool {
        (self.size, self.width, self.opacity) == (other.size, other.width, other.opacity)
            // clones share their pixels, so skip comparing megabytes with themselves
            && (std::ptr::eq(&*self.pixels, &*other.pixels) || *self.pixels == *other.pixels)
    }
}

pub(crate) fn load(
    config: &Config,
    config_path: &Path,
    watch_paths: &mut Vec<PathBuf>,
) -> Result<Option<Artwork>, ConfigError> {
    let Some(artwork) = config.general().background_artwork() else {
        return Ok(None);
    };
    let path = resolve_path(artwork.source(), config_path)?;
    let data = if let Some(path) = &path {
        if !watch_paths.contains(path) {
            watch_paths.push(path.clone());
        }
        if let Ok(canonical) = path.canonicalize()
            && !watch_paths.contains(&canonical)
        {
            watch_paths.push(canonical);
        }
        crate::regular_file::read(path, MAX_BYTES).map_err(|error| invalid(path, error))?
    } else {
        LOGO.to_vec()
    };
    let source = path.as_deref().unwrap_or(config_path);
    let tree = crate::rendering::svg::parse(&data)
        .ok_or_else(|| invalid(source, "unsupported, invalid or excessively complex SVG"))?;
    let size = tree.size();
    // a bounded high-resolution raster supports mixed scale without work on the
    // event loop. Very large artwork is resampled from at most 2048² pixels
    let factor = (f32::from(artwork.width()) * RASTER_SCALE / size.width())
        .min(MAX_EDGE / size.width())
        .min(MAX_EDGE / size.height());
    let width = (size.width() * factor).round().max(1.0) as u32;
    let height = (size.height() * factor).round().max(1.0) as u32;
    let mut pixels = tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| invalid(source, "cannot allocate SVG raster"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(factor, factor),
        &mut pixels.as_mut(),
    );
    let size = (width as i32, height as i32);
    let pixels = MemoryBuffer::from_slice(pixels.data(), Fourcc::Abgr8888, size);
    Ok(Some(Artwork {
        buffer: MemoryRenderBuffer::from_memory(pixels.clone(), 1, Transform::Normal, None),
        pixels,
        size,
        width: artwork.width(),
        opacity: artwork.opacity(),
    }))
}

fn resolve_path(source: &str, config_path: &Path) -> Result<Option<PathBuf>, ConfigError> {
    if source == "builtin:sweets" {
        return Ok(None);
    }
    if let Some(relative) = source.strip_prefix("~/") {
        let home = std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| invalid(config_path, "cannot expand ~/ without HOME"))?;
        return Ok(Some(PathBuf::from(home).join(relative)));
    }
    let path = Path::new(source);
    Ok(Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        config_path.parent().unwrap_or(Path::new(".")).join(path)
    }))
}

fn invalid(path: &Path, detail: impl std::fmt::Display) -> ConfigError {
    ConfigError::invalid_resource(
        path.to_path_buf(),
        format!("general.background_artwork.source: {detail}"),
    )
}
