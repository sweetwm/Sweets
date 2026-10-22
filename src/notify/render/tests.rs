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
