//! artwork is read and rasterized before startup or on the config worker

use std::{
    fs::File,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};

use resvg::tiny_skia;
use sweets_config::{Config, ConfigError};

const MAX_BYTES: usize = 256 * 1024;
const MAX_EDGE: f32 = 2048.0;
const RASTER_SCALE: f32 = 4.0;
const LOGO: &[u8] = include_bytes!("../rendering/background/sweets-logo.svg");

/// immutable premultiplied RGBA pixels shared by every output and reload baseline
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Artwork {
    pub(crate) pixels: Arc<[u8]>,
    pub(crate) size: (i32, i32),
    pub(crate) width: u16,
    pub(crate) opacity: u8,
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
        read(path).map_err(|error| invalid(path, error))?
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
    Ok(Some(Artwork {
        pixels: Arc::from(pixels.data()),
        size: (width as i32, height as i32),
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

fn read(path: &Path) -> Result<Vec<u8>, std::io::Error> {
    let file = File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES as u64 {
        return Err(std::io::Error::other(
            "SVG must be a regular file of at most 256 KiB",
        ));
    }
    let mut data = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut data)?;
    if data.len() > MAX_BYTES {
        return Err(std::io::Error::other("SVG exceeds 256 KiB"));
    }
    Ok(data)
}

fn invalid(path: &Path, detail: impl std::fmt::Display) -> ConfigError {
    ConfigError::invalid_resource(
        path.to_path_buf(),
        format!("general.background_artwork.source: {detail}"),
    )
}
