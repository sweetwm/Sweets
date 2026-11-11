use smithay::utils::{Point, Size};

use super::{
    MAX_BUFFER_BYTES,
    layout::{HINT_BADGE_GAP, measure},
    render_bar,
};
use crate::notify::{ConfigErrorBarContent, worker::OutputSpec};

#[test]
fn rasterizes_a_structured_fractional_scale_bar_within_the_allocation_bound() {
    let content = ConfigErrorBarContent::apply_error(
        std::path::Path::new("/home/test/.config/sweets/sweets.lua"),
        "unknown layout field `mastr`; expected `master`",
    );
    let style = sweets_config::NotifyConfig::default();
    let measured =
        measure(&content, &style, 2560, 1440, 2).expect("structured notification should measure");
    let badge_x = measured.text_x + measured.text_width - measured.badge_box_width;
    let hint_width = measured.hint.width() / pangocairo::pango::SCALE;
    assert_eq!(
        measured.hint_x + hint_width + HINT_BADGE_GAP * measured.scale,
        badge_x
    );
    assert!(measured.hint_x > measured.text_x);

    for position in ["top", "bottom"] {
        for (size, scale) in [((1280, 720), 1.5), ((720, 1280), 1.25), ((240, 30), 2.0)] {
            let style = sweets_config::load_source(
                std::path::Path::new("/test/sweets.lua"),
                format!("sweets.notify({{ position = \"{position}\" }})").as_bytes(),
            )
            .expect("bar position should load");
            let origin = Point::from((-1200, -200));
            let rendered = render_bar(
                &content,
                style.notify(),
                OutputSpec {
                    name: "test".to_owned(),
                    location: origin,
                    size: Size::from(size),
                    scale,
                },
            )
            .expect("notification should rasterize");
            let logical_height =
                super::logical_extent(rendered.pixel_size.h, rendered.buffer_scale);
            assert_eq!(rendered.location.x, origin.x);
            if position == "bottom" {
                assert_eq!(rendered.location.y + logical_height, origin.y + size.1);
            } else {
                assert_eq!(rendered.location.y, origin.y);
            }
            assert!(logical_height <= size.1);
            assert_eq!(rendered.pixel_size.h % rendered.buffer_scale, 0);
            assert_eq!(
                rendered.pixels.len(),
                (rendered.pixel_size.w * rendered.pixel_size.h * 4) as usize
            );
            assert!(rendered.pixels.len() <= MAX_BUFFER_BYTES);
        }
    }
}

#[test]
fn switcher_rounding_keeps_transparent_corners_and_independent_selection() {
    use crate::notify::{IconLookup, SwitcherContent, SwitcherRow};

    let content = SwitcherContent {
        preview: None,
        rows: vec![SwitcherRow {
            title: String::new(),
            app_id: String::new(),
            icon: None,
            lookup: IconLookup {
                name: None,
                app_id: String::new(),
            },
        }],
        selected: 0,
        theme: None,
        theme_revision: 0,
    };
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for (radius, selection) in [(0, 0), (12, 0), (0, 8), (12, 8), (64, 64)] {
            let source = format!(
                "sweets.recent_windows({{ corner_radius = {radius}, selection_corner_radius = {selection}, background = '#FF000080', selection = '#00FF0080' }})"
            );
            let config = sweets_config::load_source(
                std::path::Path::new("/test/sweets.lua"),
                source.as_bytes(),
            )
            .expect("valid switcher appearance");
            let (panel, _) = super::render_switcher(
                &content,
                config.recent_windows(),
                OutputSpec {
                    name: "test".to_owned(),
                    location: (0, 0).into(),
                    size: (1280, 720).into(),
                    scale,
                },
            )
            .expect("switcher raster");
            let pixel = |x: i32, y: i32| {
                let offset = ((y * panel.pixel_size.w + x) * 4) as usize;
                u32::from_ne_bytes(
                    panel.pixels[offset..offset + 4]
                        .try_into()
                        .expect("ARGB pixel"),
                )
            };
            for (x, y) in [
                (0, 0),
                (panel.pixel_size.w - 1, 0),
                (0, panel.pixel_size.h - 1),
                (panel.pixel_size.w - 1, panel.pixel_size.h - 1),
            ] {
                assert_eq!(pixel(x, y) >> 24, if radius == 0 { 128 } else { 0 });
            }
            // the small-radius cases keep the row corner inside the panel's opaque mask
            if radius <= 12 {
                let edge = 12 * panel.buffer_scale;
                assert_eq!(
                    pixel(edge, edge) >> 24,
                    if selection == 0 { 192 } else { 128 }
                );
            }
            assert!(
                panel.pixels.chunks_exact(4).any(|bytes| {
                    let alpha = u32::from_ne_bytes(bytes.try_into().expect("ARGB pixel")) >> 24;
                    alpha > 0 && alpha < 128
                }) == (radius > 0)
            );
        }
    }
}

#[test]
fn switcher_preview_bounds_stay_inside_the_rounded_panel_at_small_sizes() {
    use crate::notify::{IconLookup, SwitcherContent, SwitcherRow};

    let config = sweets_config::load_source(
        std::path::Path::new("/test/sweets.lua"),
        b"sweets.recent_windows({ corner_radius = 64, previews = true, background = '#FF0000' })",
    )
    .expect("valid rounded preview config");
    let content = SwitcherContent {
        preview: Some(crate::desktop::ViewId::for_test(1)),
        rows: vec![SwitcherRow {
            title: String::new(),
            app_id: String::new(),
            icon: None,
            lookup: IconLookup {
                name: None,
                app_id: String::new(),
            },
        }],
        selected: 0,
        theme: None,
        theme_revision: 0,
    };
    for (size, scale) in [
        ((480, 200), 1.0),
        ((720, 1280), 1.25),
        ((1280, 720), 1.5),
        ((64, 64), 2.0),
    ] {
        let (panel, preview) = super::render_switcher(
            &content,
            config.recent_windows(),
            OutputSpec {
                name: "test".to_owned(),
                location: (-100, 30).into(),
                size: size.into(),
                scale,
            },
        )
        .expect("rounded preview raster");
        if size.0 < 480 || size.1 < 200 {
            assert!(preview.is_none());
            continue;
        }
        let preview = preview.expect("preview on supported output");
        let local = (preview.loc - panel.location).upscale(panel.buffer_scale);
        let size = preview.size.upscale(panel.buffer_scale);
        for (x, y) in [
            (local.x, local.y),
            (local.x + size.w - 1, local.y),
            (local.x, local.y + size.h - 1),
            (local.x + size.w - 1, local.y + size.h - 1),
        ] {
            let offset = ((y * panel.pixel_size.w + x) * 4) as usize;
            let pixel = u32::from_ne_bytes(
                panel.pixels[offset..offset + 4]
                    .try_into()
                    .expect("ARGB pixel"),
            );
            assert_eq!(
                pixel >> 24,
                255,
                "preview overlaps a transparent panel corner"
            );
        }
    }
}
