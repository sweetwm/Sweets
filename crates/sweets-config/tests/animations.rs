use std::path::Path;

use sweets_config::{
    AnimationCurve, AnimationDuration, AnimationsConfig, Config, ConfigErrorKind,
    WindowOpenAnimationType, WindowOpenScale, WorkspaceAnimationDirection, load_source,
};

fn source() -> &'static Path {
    Path::new("/test/animations.lua")
}

#[test]
fn animation_defaults_are_authoritative_and_owned() {
    let defaults = Config::default().animations();
    assert_eq!(defaults, AnimationsConfig::default());
    assert!(defaults.enabled());
    assert!(defaults.workspace_switch().enabled());
    assert_eq!(defaults.workspace_switch().duration().milliseconds(), 220);
    assert_eq!(
        defaults.workspace_switch().direction(),
        WorkspaceAnimationDirection::Auto
    );
    assert!(defaults.window_open().enabled());
    assert_eq!(defaults.window_open().duration().milliseconds(), 200);
    assert_eq!(
        defaults.window_open().effect(),
        WindowOpenAnimationType::Fade
    );
    assert_eq!(defaults.window_open().initial_scale().value(), 0.8);
    assert_eq!(defaults.window_move().duration().milliseconds(), 250);
    assert_eq!(defaults.window_resize().duration().milliseconds(), 250);
    assert_eq!(defaults.window_close().duration().milliseconds(), 200);
    assert_eq!(defaults.window_move().curve(), AnimationCurve::DEFAULT);
}

#[test]
fn complete_animation_table_uses_typed_bounded_values() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.animations({
                enabled = false,
                workspace_switch = {
                    enabled = false,
                    duration = 0,
                    direction = "vertical",
                    curve = " 0.0, -4.0, 1.0, 4.0 ",
                },
                window_open = {
                    enabled = false,
                    type = "zoom",
                    initial_scale = 0.1,
                    duration = 5000,
                    curve = "0.25,0.1,0.25,1.0",
                },
                window_move = {
                    enabled = false,
                    duration = 1,
                    curve = "0,0,1,1",
                },
                window_resize = {
                    enabled = false,
                    duration = 4999,
                    curve = "0.1,2.0,0.9,-2.0",
                },
                window_close = {
                    enabled = false,
                    duration = 42,
                    curve = "0.5,1,0.5,1",
                },
            })
        "#,
    )?;
    let animations = config.animations();
    assert!(!animations.enabled());
    assert!(!animations.workspace_switch().enabled());
    assert!(animations.workspace_switch().duration().is_zero());
    assert_eq!(
        animations.workspace_switch().direction(),
        WorkspaceAnimationDirection::Vertical
    );
    assert_eq!(
        animations.workspace_switch().curve().control_points(),
        [0.0, -4.0, 1.0, 4.0]
    );
    assert!(!animations.window_open().enabled());
    assert_eq!(
        animations.window_open().effect(),
        WindowOpenAnimationType::Zoom
    );
    assert_eq!(animations.window_open().initial_scale().value(), 0.1);
    assert_eq!(animations.window_open().duration().milliseconds(), 5000);
    assert!(!animations.window_move().enabled());
    assert_eq!(animations.window_move().duration().milliseconds(), 1);
    assert!(!animations.window_resize().enabled());
    assert_eq!(animations.window_resize().duration().milliseconds(), 4999);
    assert_eq!(animations.window_close().duration().milliseconds(), 42);
    Ok(())
}

#[test]
fn omitted_animation_fields_inherit_typed_defaults() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.animations({
                workspace_switch = { direction = "horizontal" },
                window_open = { type = "zoom" },
                window_close = { enabled = false },
            })
        "#,
    )?;
    let defaults = AnimationsConfig::default();
    let animations = config.animations();
    assert!(animations.enabled());
    assert_eq!(
        animations.workspace_switch().duration(),
        defaults.workspace_switch().duration()
    );
    assert_eq!(
        animations.workspace_switch().direction(),
        WorkspaceAnimationDirection::Horizontal
    );
    assert_eq!(
        animations.window_open().effect(),
        WindowOpenAnimationType::Zoom
    );
    assert_eq!(
        animations.window_open().initial_scale(),
        defaults.window_open().initial_scale()
    );
    assert_eq!(animations.window_move(), defaults.window_move());
    assert_eq!(animations.window_resize(), defaults.window_resize());
    assert!(!animations.window_close().enabled());
    assert_eq!(
        animations.window_close().duration(),
        defaults.window_close().duration()
    );
    Ok(())
}

#[test]
fn animation_value_constructors_enforce_public_bounds() {
    assert_eq!(
        AnimationDuration::new(0).map(AnimationDuration::milliseconds),
        Some(0)
    );
    assert_eq!(
        AnimationDuration::new(5000).map(AnimationDuration::milliseconds),
        Some(5000)
    );
    assert!(AnimationDuration::new(5001).is_none());
    assert!(AnimationCurve::new(0.0, -4.0, 1.0, 4.0).is_some());
    assert!(AnimationCurve::new(-0.01, 0.0, 1.0, 1.0).is_none());
    assert!(AnimationCurve::new(0.0, -4.01, 1.0, 1.0).is_none());
    assert!(AnimationCurve::new(0.0, 0.0, 1.01, 1.0).is_none());
    assert!(AnimationCurve::new(0.0, 0.0, 1.0, 4.01).is_none());
    assert!(AnimationCurve::new(f64::NAN, 0.0, 1.0, 1.0).is_none());
    assert!(WindowOpenScale::new(0.1).is_some());
    assert!(WindowOpenScale::new(1.0).is_some());
    assert!(WindowOpenScale::new(0.099).is_none());
    assert!(WindowOpenScale::new(1.001).is_none());
    assert!(WindowOpenScale::new(f64::INFINITY).is_none());
}

#[test]
fn malformed_animation_configuration_rejects_the_complete_candidate() {
    for invalid in [
        r#"sweets.animations({ enabled = 1 })"#,
        r#"sweets.animations({ workspace_switch = true })"#,
        r#"sweets.animations({ workspace_switch = { direction = "diagonal" } })"#,
        r#"sweets.animations({ window_open = { type = "scale" } })"#,
        r#"sweets.animations({ window_open = { initial_scale = 0.09 } })"#,
        r#"sweets.animations({ window_open = { initial_scale = 0/0 } })"#,
        r#"sweets.animations({ window_move = { duration = -1 } })"#,
        r#"sweets.animations({ window_move = { duration = 5001 } })"#,
        r#"sweets.animations({ window_move = { duration = 1.5 } })"#,
        r#"sweets.animations({ window_move = { curve = "0,0,1" } })"#,
        r#"sweets.animations({ window_move = { curve = "0,0,1,1,2" } })"#,
        r#"sweets.animations({ window_move = { curve = "0,,1,1" } })"#,
        r#"sweets.animations({ window_move = { curve = "-0.1,0,1,1" } })"#,
        r#"sweets.animations({ window_move = { curve = "0,-4.1,1,1" } })"#,
        r#"sweets.animations({ window_move = { curve = "0,0,1.1,1" } })"#,
        r#"sweets.animations({ window_move = { curve = "0,0,1,4.1" } })"#,
        r#"sweets.animations({ window_move = { curve = "NaN,0,1,1" } })"#,
        r#"sweets.animations({ window_move = { curve = { 0, 0, 1, 1 } } })"#,
        r#"sweets.animations({ window_close = { opacity = 0 } })"#,
        r#"sweets.animations({ delay = 10 })"#,
        r#"sweets.animations({}); sweets.animations({})"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid animation configuration must reject the complete candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}
