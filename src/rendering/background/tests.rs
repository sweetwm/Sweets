use std::path::Path;

use smithay::{
    backend::renderer::{damage::OutputDamageTracker, element::Element},
    utils::Transform,
};

use super::BackgroundRenderer;

#[test]
fn generated_background_damage_is_idle_until_any_corner_changes() {
    let _gpu = crate::rendering::RASTER_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
        return;
    };
    let source = r##"sweets.general({ background = { mode = "gradient",
        top_left = "#ff0000", top_right = "#00ff00",
        bottom_left = "#0000ff", bottom_right = "#ffffff" } })"##;
    let initial = sweets_config::load_source(Path::new("background.lua"), source.as_bytes())
        .expect("valid paint");
    let mut background = BackgroundRenderer::default();
    assert!(background.replace(initial.general().background()));
    let mut tracker = OutputDamageTracker::new((600, 300), 1.5, Transform::Normal);
    let element = background
        .prepare(&mut renderer, (400, 200).into(), 1.5)
        .expect("compiled shader");
    assert!(
        tracker
            .damage_output(1, &[element])
            .expect("initial damage")
            .0
            .is_some()
    );
    let before = background
        .prepare(&mut renderer, (400, 200).into(), 1.5)
        .expect("cached shader");
    let identity = (before.id().clone(), before.current_commit());
    assert!(
        tracker
            .damage_output(1, &[before])
            .expect("idle damage")
            .0
            .is_none()
    );
    assert!(!background.replace(initial.general().background()));
    let after = background
        .prepare(&mut renderer, (400, 200).into(), 1.5)
        .expect("unchanged paint");
    assert_eq!(identity, (after.id().clone(), after.current_commit()));
    let candidate = sweets_config::load_source(
        Path::new("background.lua"),
        source.replace("#ffffff", "#ffff00").as_bytes(),
    )
    .expect("changed corner");
    assert_eq!(
        initial.general().background().clear_color(),
        candidate.general().background().clear_color()
    );
    assert!(background.replace(candidate.general().background()));
    let changed = background
        .prepare(&mut renderer, (400, 200).into(), 1.5)
        .expect("changed paint");
    assert!(
        tracker
            .damage_output(1, &[changed])
            .expect("changed damage")
            .0
            .is_some()
    );
    let idle = background
        .prepare(&mut renderer, (400, 200).into(), 1.5)
        .expect("cached changed paint");
    assert!(
        tracker
            .damage_output(1, &[idle])
            .expect("settled damage")
            .0
            .is_none()
    );
}
