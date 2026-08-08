use smithay::utils::{Point, Size};

use super::{MAX_BUFFER_BYTES, render_bar};
use crate::notify::{ConfigErrorBarContent, worker::OutputSpec};

#[test]
fn rasterizes_a_structured_fractional_scale_bar_within_the_allocation_bound() {
    let content = ConfigErrorBarContent::apply_error(
        std::path::Path::new("/home/test/.config/sweets/sweets.lua"),
        "unknown layout field `mastr`; expected `master`",
    );
    let rendered = render_bar(
        &content,
        &sweets_config::NotifyConfig::default(),
        OutputSpec {
            name: "test".to_owned(),
            location: Point::from((100, 200)),
            size: Size::from((1280, 720)),
            scale: 1.5,
        },
    )
    .expect("ordinary notification should rasterize");

    assert_eq!(rendered.buffer_scale, 2);
    assert_eq!(rendered.pixel_size.w, 2560);
    assert!(rendered.pixel_size.h > 0 && rendered.pixel_size.h <= 1440);
    assert_eq!(
        rendered.pixels.len(),
        (rendered.pixel_size.w * rendered.pixel_size.h * 4) as usize
    );
    assert!(rendered.pixels.len() <= MAX_BUFFER_BYTES);
}
