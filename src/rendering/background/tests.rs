use std::path::Path;

use smithay::{
    backend::renderer::{damage::OutputDamageTracker, element::Element},
    utils::Transform,
};

use super::BackgroundRenderer;

#[test]
fn artwork_replacement_and_removal_damage_once_with_stable_idle_identity() {
    let _gpu = crate::rendering::RASTER_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
        return;
    };
    let mut background = BackgroundRenderer::default();
    let mut tracker = OutputDamageTracker::new((600, 450), 1.5, Transform::Normal);
    let mut artwork = crate::config::artwork::load(
        &sweets_config::Config::default(),
        Path::new("artwork.lua"),
        &mut Vec::new(),
    )
    .expect("built-in SVG")
    .expect("enabled by default");
    assert!(background.replace_artwork(Some(&artwork)));
    let size = (400, 300).into();
    let first = background
        .prepare_artwork(&mut renderer, size, 1.5)
        .expect("uploaded SVG");
    let identity = (first.id().clone(), first.current_commit());
    assert!(
        tracker
            .damage_output(1, &[first])
            .expect("initial")
            .0
            .is_some()
    );
    assert!(!background.replace_artwork(Some(&artwork)));
    let idle = background
        .prepare_artwork(&mut renderer, size, 1.5)
        .expect("cached SVG");
    assert_eq!(identity, (idle.id().clone(), idle.current_commit()));
    assert!(tracker.damage_output(1, &[idle]).expect("idle").0.is_none());
    let mut other_output = BackgroundRenderer::default();
    other_output.replace_artwork(Some(&artwork));
    let shared = other_output
        .prepare_artwork(&mut renderer, size, 1.5)
        .expect("shared SVG");
    assert_eq!(identity.0, *shared.id(), "outputs must share one picture");
    artwork.opacity = 50;
    assert!(background.replace_artwork(Some(&artwork)));
    let changed = background
        .prepare_artwork(&mut renderer, size, 1.5)
        .expect("changed SVG");
    assert!(
        tracker
            .damage_output(1, &[changed])
            .expect("changed")
            .0
            .is_some()
    );
    assert!(background.replace_artwork(None));
    assert!(
        tracker
            .damage_output::<super::BackdropElement>(1, &[])
            .expect("removed")
            .0
            .is_some()
    );
    assert!(
        tracker
            .damage_output::<super::BackdropElement>(1, &[])
            .expect("idle after removal")
            .0
            .is_none()
    );
    let scene = crate::rendering::OutputSceneRenderer::with_background(
        &sweets_config::Background::default(),
        Some(&artwork),
    );
    let views = crate::rendering::ViewImageCache::new(false);
    let cursor = crate::rendering::CursorSnapshot {
        location: (0.0, 0.0).into(),
        image: smithay::input::pointer::CursorImageStatus::Hidden,
        theme: crate::cursor::CursorThemeSnapshot::empty(),
        dnd_icon: None,
    };
    use crate::rendering::{RenderTarget, SceneOutput};
    for (target, expected) in [
        (RenderTarget::Display, 1),
        (
            RenderTarget::Capture {
                include_cursor: false,
            },
            1,
        ),
        (RenderTarget::SecureDisplay, 0),
        (RenderTarget::ViewCapture, 0),
        (RenderTarget::Projection { display: true }, 0),
    ] {
        let output = SceneOutput {
            geometry: smithay::utils::Rectangle::from_size(size),
            name: "artwork-test",
            scale: 1.5,
            transform: Transform::Normal,
            clear_color: [0.0, 0.0, 0.0, 1.0],
            target,
            color: crate::color::description::ColorTarget::Sdr,
        };
        assert_eq!(
            scene
                .scene_elements(&mut renderer, &views, &[], &cursor, output)
                .len(),
            expected,
            "{target:?}"
        );
    }
}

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
