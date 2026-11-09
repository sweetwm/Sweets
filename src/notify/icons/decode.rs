use std::{path::Path, sync::Arc};

use resvg::tiny_skia;

use super::super::SwitcherIcon;

pub(super) fn load(path: &Path, edge: i32) -> Option<SwitcherIcon> {
    let data = super::read_file(path)?;
    let source = match path.extension()?.to_str()? {
        "png" => png(&data)?,
        "svg" => svg(&data, edge)?,
        _ => return None,
    };
    let mut target = tiny_skia::Pixmap::new(edge as u32, edge as u32)?;
    let factor = (edge as f32 / source.width() as f32).min(edge as f32 / source.height() as f32);
    let transform = tiny_skia::Transform::from_scale(factor, factor).post_translate(
        (edge as f32 - source.width() as f32 * factor) / 2.0,
        (edge as f32 - source.height() as f32 * factor) / 2.0,
    );
    target.draw_pixmap(
        0,
        0,
        source.as_ref(),
        &tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..tiny_skia::PixmapPaint::default()
        },
        transform,
        None,
    );
    Some(SwitcherIcon {
        edge,
        pixels: Arc::from(target.data()),
    })
}

fn png(data: &[u8]) -> Option<tiny_skia::Pixmap> {
    if data.get(..8)? != b"\x89PNG\r\n\x1a\n" || data.get(12..16)? != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?);
    if width == 0 || height == 0 || width > 1024 || height > 1024 {
        return None;
    }
    tiny_skia::Pixmap::decode_png(data).ok()
}

fn svg(data: &[u8], edge: i32) -> Option<tiny_skia::Pixmap> {
    let tree = crate::rendering::svg::parse(data)?;
    let mut pixmap = tiny_skia::Pixmap::new(edge as u32, edge as u32)?;
    let factor = (edge as f32 / tree.size().width()).min(edge as f32 / tree.size().height());
    let transform = tiny_skia::Transform::from_scale(factor, factor).post_translate(
        (edge as f32 - tree.size().width() * factor) / 2.0,
        (edge as f32 - tree.size().height() * factor) / 2.0,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}
