use std::{path::Path, sync::Arc};

use crate::notify::{
    IconLookup, SwitcherContent, SwitcherIcon, SwitcherRow,
    worker::{OutputSpec, RenderedOverlay},
};

fn content() -> SwitcherContent {
    SwitcherContent {
        preview: Some(crate::desktop::ViewId::for_test(1)),
        rows: (0..64)
            .map(|index| SwitcherRow {
                title: format!("Window {index}: {}", "long title ".repeat(index)),
                app_id: "same-application".to_owned(),
                lookup: IconLookup::default(),
                icon: Some(SwitcherIcon {
                    edge: 4,
                    pixels: Arc::from([index as u8 + 70, 30, 190, 255].repeat(16)),
                }),
            })
            .collect(),
        selected: 0,
        theme: None,
        theme_revision: 0,
    }
}

fn style(size: i32) -> sweets_config::Config {
    sweets_config::load_source(Path::new("/test/sweets.lua"), format!(
        "sweets.recent_windows({{ style = 'icons', icon_size = {size}, corner_radius = 16, selection_corner_radius = 12 }})"
    ).as_bytes()).expect("icon-strip configuration")
}

fn pixel(panel: &RenderedOverlay, x: i32, y: i32) -> u32 {
    let offset = ((y * panel.pixel_size.w + x) * 4) as usize;
    u32::from_ne_bytes(
        panel.pixels[offset..offset + 4]
            .try_into()
            .expect("ARGB pixel"),
    )
}

#[test]
fn a_long_icon_strip_keeps_the_selected_pixels_visible_and_the_caption_extent_stable() {
    let config = style(64);
    let mut content = content();
    for (size, scale) in [
        ((1280, 720), 1.0),
        ((720, 1280), 1.25),
        ((480, 200), 1.5),
        ((64, 64), 2.0),
    ] {
        let mut extent = None;
        for selected in [0, 31, 63] {
            content.selected = selected;
            let output = || OutputSpec {
                name: "test".to_owned(),
                location: (-700, 20).into(),
                size: size.into(),
                scale,
            };
            let measured =
                super::measure(&content, config.recent_windows(), &output()).expect("strip layout");
            let (panel, preview) =
                super::super::render_switcher(&content, config.recent_windows(), output())
                    .expect("strip raster");
            if let Some(extent) = extent {
                assert_eq!(panel.pixel_size, extent);
            }
            extent = Some(panel.pixel_size);
            assert!(panel.pixel_size.w <= size.0 * 9 / 10 * panel.buffer_scale);
            assert!(panel.pixel_size.h <= size.1 * 4 / 5 * panel.buffer_scale);
            let x = (measured.geometry.tile_x(selected) + measured.geometry.tile_width / 2)
                * panel.buffer_scale;
            let y = (measured.geometry.padding + measured.tile_height / 2) * panel.buffer_scale;
            assert_eq!(
                pixel(&panel, x, y),
                0xff000000 | ((selected as u32 + 70) << 16) | (30 << 8) | 190
            );
            if let Some(preview) = preview {
                assert!(
                    preview.loc.y
                        >= panel.location.y + measured.caption_y + measured.captions.height
                );
                assert!(preview.loc.y + preview.size.h <= panel.location.y + measured.size.h);
                assert!(preview.size.w <= 360 && preview.size.h <= 240);
            }
        }
    }
}

#[test]
fn missing_icons_and_zero_icon_size_keep_readable_tiles_without_published_pixels() {
    for icon_size in [0, 64] {
        let config = style(icon_size);
        let mut content = content();
        content.rows.truncate(2);
        content.preview = None;
        if icon_size > 0 {
            for row in &mut content.rows {
                row.icon = None;
            }
        }
        let output = || OutputSpec {
            name: "test".to_owned(),
            location: (0, 0).into(),
            size: (1280, 720).into(),
            scale: 1.0,
        };
        let measured =
            super::measure(&content, config.recent_windows(), &output()).expect("strip layout");
        let (panel, _) = super::super::render_switcher(&content, config.recent_windows(), output())
            .expect("fallback raster");
        for index in measured.geometry.visible.clone() {
            let x = measured.geometry.tile_x(index);
            assert!(
                (measured.geometry.padding..measured.geometry.padding + measured.tile_height)
                    .any(|y| (x..x + measured.geometry.tile_width)
                        .any(|x| pixel(&panel, x, y) & 0x00ffffff == 0x00e6e9f0)),
                "tile fallback has no text"
            );
        }
        assert!(!panel.pixels.chunks_exact(4).any(|bytes| {
            let color = u32::from_ne_bytes(bytes.try_into().expect("ARGB pixel")) & 0x00ffffff;
            color == 0x00461ebe || color == 0x00471ebe
        }));
    }
}
