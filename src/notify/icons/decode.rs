use std::{path::Path, sync::Arc};

use resvg::{tiny_skia, usvg};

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
    let text = std::str::from_utf8(data).ok()?;
    let xml = roxmltree::Document::parse(text).ok()?;
    let mut elements = 0;
    for node in xml.descendants().filter(roxmltree::Node::is_element) {
        elements += 1;
        if elements > 1024
            || node.ancestors().count() > 32
            || matches!(
                node.tag_name().name(),
                "image" | "text" | "feConvolveMatrix" | "feTurbulence"
            )
        {
            return None;
        }
    }
    let mut pending = vec![(xml.root_element(), 0)];
    let mut expanded = 0;
    while let Some((node, depth)) = pending.pop() {
        expanded += 1;
        if expanded > 2048 || depth > 32 {
            return None;
        }
        if node.tag_name().name() == "use" {
            let reference = node
                .attributes()
                .find(|attribute| attribute.name() == "href")?
                .value()
                .strip_prefix('#')?;
            let target = xml
                .descendants()
                .find(|candidate| candidate.attribute("id") == Some(reference))?;
            pending.push((target, depth + 1));
        }
        pending.extend(
            node.children()
                .filter(roxmltree::Node::is_element)
                .map(|child| (child, depth + 1)),
        );
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(text, &options).ok()?;
    if tree.size().width() > 4096.0 || tree.size().height() > 4096.0 {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(edge as u32, edge as u32)?;
    let factor = (edge as f32 / tree.size().width()).min(edge as f32 / tree.size().height());
    let transform = tiny_skia::Transform::from_scale(factor, factor).post_translate(
        (edge as f32 - tree.size().width() * factor) / 2.0,
        (edge as f32 - tree.size().height() * factor) / 2.0,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}
