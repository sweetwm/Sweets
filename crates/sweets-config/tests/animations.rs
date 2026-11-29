use std::path::Path;

use sweets_config::{
    AnimationCurve, AnimationDuration, AnimationsConfig, Config, ConfigErrorKind,
    LayerAnimationSpec, SlideDistance, SlideOrigin, WindowAnimationDirection,
    WindowAnimationDistance, WindowAnimationScale, WindowAnimationType,
    WorkspaceAnimationDirection, load_source,
};

fn source() -> &'static Path {
    Path::new("/test/animations.lua")
}

/// stands in for the compositor's measurement of how far a surface must travel
/// to clear the edge it is sliding toward
fn clearing(pixels: u32) -> impl Fn(WindowAnimationDirection) -> WindowAnimationDistance {
    move |_| WindowAnimationDistance::resolved(pixels)
}

fn fixed(pixels: u16) -> SlideDistance {
    SlideDistance::Fixed(
        WindowAnimationDistance::new(pixels).expect("the test value is within bounds"),
    )
}

#[test]
fn animation_defaults_are_authoritative_and_master_disabled() {
    let defaults = Config::default().animations();
    assert_eq!(defaults, AnimationsConfig::default());
    assert!(!defaults.enabled());
    assert!(defaults.window_move().enabled());
    assert!(defaults.window_open().enabled());
    assert!(defaults.window_close().enabled());
    assert!(defaults.window_minimize().enabled());
    assert!(defaults.special_workspace().enabled());
    assert!(defaults.workspace_switch().enabled());
    assert!(defaults.overlay().enabled());
    assert_eq!(defaults.overlay().duration().milliseconds(), 120);
    assert_eq!(defaults.window_move().duration().milliseconds(), 220);
    assert_eq!(defaults.window_open().duration().milliseconds(), 160);
    assert_eq!(defaults.window_open().effect(), WindowAnimationType::Fade);
    assert_eq!(
        defaults.window_open().scale(),
        WindowAnimationScale::DEFAULT
    );
    assert_eq!(defaults.window_open().origin(), SlideOrigin::Auto);
    assert_eq!(defaults.window_open().distance(), SlideDistance::Edge);
    assert_eq!(defaults.window_close().duration().milliseconds(), 160);
    assert_eq!(defaults.window_minimize().duration().milliseconds(), 160);
    assert_eq!(defaults.special_workspace().duration().milliseconds(), 220);
    assert_eq!(defaults.window_close().effect(), WindowAnimationType::Fade);
    assert_eq!(
        defaults.window_close().scale(),
        WindowAnimationScale::DEFAULT
    );
    assert_eq!(defaults.window_close().origin(), SlideOrigin::Auto);
    assert_eq!(defaults.window_close().distance(), SlideDistance::Edge);
    assert_eq!(
        defaults.window_minimize().effect(),
        WindowAnimationType::Fade
    );
    assert_eq!(
        defaults.window_minimize().scale(),
        WindowAnimationScale::DEFAULT
    );
    assert_eq!(defaults.window_minimize().origin(), SlideOrigin::Auto);
    assert_eq!(defaults.window_minimize().distance(), SlideDistance::Edge);
    assert_eq!(
        defaults.special_workspace().effect(),
        WindowAnimationType::Fade
    );
    assert_eq!(
        defaults.special_workspace().scale(),
        WindowAnimationScale::DEFAULT
    );
    assert_eq!(defaults.special_workspace().origin(), SlideOrigin::Auto);
    assert_eq!(defaults.special_workspace().distance(), SlideDistance::Edge);
    assert_eq!(defaults.workspace_switch().duration().milliseconds(), 220);
    assert_eq!(
        defaults.workspace_switch().direction(),
        WorkspaceAnimationDirection::Auto
    );
    assert_eq!(defaults.window_move().curve(), AnimationCurve::DEFAULT);
}

#[test]
fn complete_animation_table_uses_numeric_typed_bounded_values()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.animations({
                enabled = true,
                window_move = {
                    enabled = false,
                    duration = 0,
                    curve = { 0.0, -4.0, 1.0, 4.0 },
                },
                window_open = {
                    enabled = false,
                    type = "zoom",
                    scale = 0.1,
                    duration = 1,
                    curve = { 0, 0, 1, 1 },
                },
                window_close = {
                    enabled = false,
                    type = "zoom",
                    scale = 1.0,
                    duration = 4999,
                    curve = { 0.1, 2.0, 0.9, -2.0 },
                },
                window_minimize = {
                    enabled = false,
                    type = "slide",
                    scale = 0.6,
                    direction = "right",
                    distance = 4096,
                    duration = 275,
                    curve = { 0, 0, 1, 1 },
                },
                special_workspace = {
                    enabled = false,
                    type = "zoom",
                    scale = 0.55,
                    direction = "left",
                    distance = 72,
                    duration = 333,
                    curve = { 0.2, 0.3, 0.7, 0.8 },
                },
                workspace_switch = {
                    enabled = false,
                    duration = 42,
                    direction = "vertical",
                    curve = { 0.5, 1, 0.5, 1 },
                },
            })
        "#,
    )?;
    let animations = config.animations();
    assert!(animations.enabled());
    assert!(!animations.window_move().enabled());
    assert!(animations.window_move().duration().is_zero());
    assert_eq!(
        animations.window_move().curve().control_points(),
        [0.0, -4.0, 1.0, 4.0]
    );
    assert_eq!(animations.window_open().duration().milliseconds(), 1);
    assert_eq!(animations.window_open().effect(), WindowAnimationType::Zoom);
    assert_eq!(animations.window_open().scale().value(), 0.1);
    assert_eq!(animations.window_close().duration().milliseconds(), 4999);
    assert_eq!(
        animations.window_close().effect(),
        WindowAnimationType::Zoom
    );
    assert_eq!(animations.window_close().scale().value(), 1.0);
    assert!(!animations.window_minimize().enabled());
    assert_eq!(animations.window_minimize().duration().milliseconds(), 275);
    assert_eq!(
        animations.window_minimize().effect(),
        WindowAnimationType::Slide
    );
    assert_eq!(animations.window_minimize().scale().value(), 0.6);
    assert_eq!(
        animations.window_minimize().origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Right)
    );
    assert_eq!(animations.window_minimize().distance(), fixed(4096));
    assert_eq!(
        animations.window_minimize().curve().control_points(),
        [0.0, 0.0, 1.0, 1.0]
    );
    assert!(!animations.special_workspace().enabled());
    assert_eq!(
        animations.special_workspace().duration().milliseconds(),
        333
    );
    assert_eq!(
        animations.special_workspace().effect(),
        WindowAnimationType::Zoom
    );
    assert_eq!(animations.special_workspace().scale().value(), 0.55);
    assert_eq!(
        animations.special_workspace().origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Left)
    );
    assert_eq!(animations.special_workspace().distance(), fixed(72));
    assert_eq!(
        animations.special_workspace().curve().control_points(),
        [0.2, 0.3, 0.7, 0.8]
    );
    assert_eq!(animations.workspace_switch().duration().milliseconds(), 42);
    assert_eq!(
        animations.workspace_switch().direction(),
        WorkspaceAnimationDirection::Vertical
    );
    Ok(())
}

#[test]
fn omitted_animation_fields_inherit_typed_defaults() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.animations({
                window_close = { enabled = false },
                workspace_switch = { direction = "horizontal" },
            })
        "#,
    )?;
    let defaults = AnimationsConfig::default();
    let animations = config.animations();
    assert!(!animations.enabled());
    assert_eq!(animations.window_move(), defaults.window_move());
    assert_eq!(animations.window_open(), defaults.window_open());
    assert_eq!(animations.window_minimize(), defaults.window_minimize());
    assert_eq!(animations.special_workspace(), defaults.special_workspace());
    assert!(!animations.window_close().enabled());
    assert_eq!(
        animations.window_close().duration(),
        defaults.window_close().duration()
    );
    assert_eq!(
        animations.workspace_switch().direction(),
        WorkspaceAnimationDirection::Horizontal
    );
    Ok(())
}

#[test]
fn window_and_special_workspace_tuning_is_independent() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.animations({
                window_open = {
                    type = "slide",
                    direction = "left",
                    distance = 0,
                },
                window_close = {
                    type = "slide",
                    direction = "up",
                    distance = 4096,
                },
                window_minimize = {
                    type = "zoom",
                    scale = 0.65,
                    direction = "right",
                    distance = 96,
                },
                special_workspace = {
                    type = "slide",
                    scale = 0.45,
                    direction = "down",
                    distance = 128,
                },
            })
        "#,
    )?;
    let animations = config.animations();
    assert_eq!(
        animations.window_open().effect(),
        WindowAnimationType::Slide
    );
    assert_eq!(
        animations.window_open().origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Left)
    );
    assert_eq!(animations.window_open().distance(), fixed(0));
    assert_eq!(
        animations.window_close().effect(),
        WindowAnimationType::Slide
    );
    assert_eq!(
        animations.window_close().origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Up)
    );
    assert_eq!(animations.window_close().distance(), fixed(4096));
    assert_eq!(
        animations.window_minimize().effect(),
        WindowAnimationType::Zoom
    );
    assert_eq!(animations.window_minimize().scale().value(), 0.65);
    assert_eq!(
        animations.window_minimize().origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Right)
    );
    assert_eq!(animations.window_minimize().distance(), fixed(96));
    assert_eq!(
        animations.special_workspace().effect(),
        WindowAnimationType::Slide
    );
    assert_eq!(animations.special_workspace().scale().value(), 0.45);
    assert_eq!(
        animations.special_workspace().origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Down)
    );
    assert_eq!(animations.special_workspace().distance(), fixed(128));
    Ok(())
}

#[test]
fn public_value_constructors_enforce_exact_bounds() {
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
    assert_eq!(
        WindowAnimationScale::new(0.1).map(WindowAnimationScale::value),
        Some(0.1)
    );
    assert_eq!(
        WindowAnimationScale::new(1.0).map(WindowAnimationScale::value),
        Some(1.0)
    );
    assert!(WindowAnimationScale::new(0.099).is_none());
    assert!(WindowAnimationScale::new(1.001).is_none());
    assert!(WindowAnimationScale::new(f64::NAN).is_none());
    assert_eq!(
        WindowAnimationDistance::new(0).map(WindowAnimationDistance::value),
        Some(0)
    );
    assert_eq!(
        WindowAnimationDistance::new(4096).map(WindowAnimationDistance::value),
        Some(4096)
    );
    assert!(WindowAnimationDistance::new(4097).is_none());
}

#[test]
fn malformed_animation_configuration_rejects_the_complete_candidate() {
    for invalid in [
        r#"sweets.animations({ enabled = 1 })"#,
        r#"sweets.animations({ window_move = true })"#,
        r#"sweets.animations({ workspace_switch = { direction = "diagonal" } })"#,
        r#"sweets.animations({ window_open = { type = "spin" } })"#,
        r#"sweets.animations({ window_open = { direction = "diagonal" } })"#,
        r#"sweets.animations({ window_open = { distance = -1 } })"#,
        r#"sweets.animations({ window_open = { distance = 4097 } })"#,
        r#"sweets.animations({ window_open = { distance = 1.5 } })"#,
        r#"sweets.animations({ window_open = { initial_scale = 0.8 } })"#,
        r#"sweets.animations({ window_open = { scale = 0.09 } })"#,
        r#"sweets.animations({ window_open = { scale = 1.01 } })"#,
        r#"sweets.animations({ window_open = { scale = 0/0 } })"#,
        r#"sweets.animations({ window_close = { type = "spin" } })"#,
        r#"sweets.animations({ window_close = { direction = "diagonal" } })"#,
        r#"sweets.animations({ window_close = { distance = -1 } })"#,
        r#"sweets.animations({ window_close = { distance = 4097 } })"#,
        r#"sweets.animations({ window_close = { initial_scale = 0.8 } })"#,
        r#"sweets.animations({ window_close = { scale = 0.09 } })"#,
        r#"sweets.animations({ window_close = { scale = 1.01 } })"#,
        r#"sweets.animations({ window_close = { scale = 0/0 } })"#,
        r#"sweets.animations({ window_minimize = { type = "spin" } })"#,
        r#"sweets.animations({ window_minimize = { direction = "diagonal" } })"#,
        r#"sweets.animations({ window_minimize = { distance = 4097 } })"#,
        r#"sweets.animations({ window_minimize = { scale = 0.09 } })"#,
        r#"sweets.animations({ window_minimize = { duration = 5001 } })"#,
        r#"sweets.animations({ special_workspace = { type = "spin" } })"#,
        r#"sweets.animations({ special_workspace = { direction = "diagonal" } })"#,
        r#"sweets.animations({ special_workspace = { distance = 4097 } })"#,
        r#"sweets.animations({ special_workspace = { scale = 0.09 } })"#,
        r#"sweets.animations({ special_workspace = { duration = 5001 } })"#,
        r#"sweets.animations({ window_move = { duration = -1 } })"#,
        r#"sweets.animations({ window_move = { duration = 5001 } })"#,
        r#"sweets.animations({ window_move = { duration = 1.5 } })"#,
        r#"sweets.animations({ window_move = { curve = "0,0,1,1" } })"#,
        r#"sweets.animations({ window_move = { curve = { 0, 0, 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { 0, 0, 1, 1, 2 } } })"#,
        r#"sweets.animations({ window_move = { curve = { [1] = 0, [2] = 0, [4] = 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { [0] = 0, [1] = 0, [2] = 1, [3] = 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { x = 0, 0, 1, 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { false, 0, 1, 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { -0.1, 0, 1, 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { 0, -4.1, 1, 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { 0, 0, 1.1, 1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { 0, 0, 1, 4.1 } } })"#,
        r#"sweets.animations({ window_move = { curve = { 0/0, 0, 1, 1 } } })"#,
        r#"sweets.animations({ layer_open = { type = "zoom" } })"#,
        r#"sweets.animations({ layer_close = { type = "zoom" } })"#,
        r#"sweets.animations({ layer_open = { scale = 0.8 } })"#,
        r#"sweets.animations({ layer_close = { scale = 0.8 } })"#,
        r#"sweets.animations({ layer_open = { type = "spin" } })"#,
        r#"sweets.animations({ layer_open = { direction = "diagonal" } })"#,
        r#"sweets.animations({ window_open = { direction = "diagonal" } })"#,
        r#"sweets.animations({ window_close = { direction = "AUTO" } })"#,
        r#"sweets.animations({ layer_open = { distance = 4097 } })"#,
        r#"sweets.animations({ layer_open = { distance = -1 } })"#,
        r#"sweets.animations({ layer_open = { distance = 1.5 } })"#,
        r#"sweets.animations({ layer_open = { distance = "edge" } })"#,
        r#"sweets.animations({ layer_open = { distance = "AUTO" } })"#,
        r#"sweets.animations({ layer_open = { distance = true } })"#,
        r#"sweets.animations({ layer_close = { distance = "screen" } })"#,
        r#"sweets.animations({ window_open = { distance = "screen" } })"#,
        r#"sweets.animations({ window_close = { distance = 4097 } })"#,
        r#"sweets.animations({ layer_open = { duration = 5001 } })"#,
        r#"sweets.animations({ window_close = { opacity = 0 } })"#,
        // one family paces every geometry motion. A stale config naming the
        // removed one must say so rather than be silently ignored.
        r#"sweets.animations({ window_resize = { duration = 220 } })"#,
        r#"sweets.animations({ delay = 10 })"#,
        r#"sweets.animations({}); sweets.animations({})"#,
        // a curve name resolves where it is written, so a use before its
        // declaration is as wrong as a misspelling and must say so
        r#"sweets.animations({ window_move = { curve = "house" } })"#,
        r#"sweets.animations({ window_move = { curve = "house" } }); sweets.curve("house", { 0, 0, 1, 1 })"#,
        r#"sweets.curve("house", { 0, 0, 1, 1 }); sweets.animations({ window_move = { curve = "House" } })"#,
        // the built-in vocabulary means the same thing in every configuration
        r#"sweets.curve("linear", { 0, 0, 1, 1 })"#,
        r#"sweets.curve("default", { 0, 0, 1, 1 })"#,
        r#"sweets.curve("house", { 0, 0, 1, 1 }); sweets.curve("house", { 0, 0, 1, 1 })"#,
        r#"sweets.curve("", { 0, 0, 1, 1 })"#,
        r#"sweets.curve("my curve", { 0, 0, 1, 1 })"#,
        r#"sweets.curve(42, { 0, 0, 1, 1 })"#,
        r#"sweets.curve("house", { 0, 0, 1 })"#,
        r#"sweets.curve("house", { 1.1, 0, 1, 1 })"#,
        r#"sweets.curve("house", "0,0,1,1")"#,
        // `defaults` carries only what a configuration actually repeats
        r#"sweets.animations({ defaults = { enabled = false } })"#,
        r#"sweets.animations({ defaults = { type = "zoom" } })"#,
        r#"sweets.animations({ defaults = { direction = "up" } })"#,
        r#"sweets.animations({ defaults = 220 })"#,
        r#"sweets.animations({ defaults = { duration = 5001 } })"#,
        r#"sweets.animations({ defaults = { curve = "house" } })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid animation configuration must reject the complete candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}

/// a curve name is a boundary convenience: it resolves while the chunk runs,
/// so every family keeps taking control points and nothing downstream sees a
/// name
#[test]
fn declared_and_built_in_curve_names_resolve_to_control_points()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
        sweets.curve("house", { 0.2, 0.3, 0.7, 0.8 })
        sweets.animations({
            window_move = { curve = "house" },
            window_open = { curve = "linear" },
            window_close = { curve = "ease_in_out" },
            window_minimize = { curve = "default" },
            layer_open = { curve = "house" },
            workspace_switch = { curve = "house" },
            special_workspace = { curve = { 0.5, 1.0, 0.5, 1.0 } },
        })
        "#,
    )?;
    let animations = config.animations();
    assert_eq!(
        animations.window_move().curve().control_points(),
        [0.2, 0.3, 0.7, 0.8]
    );
    assert_eq!(
        animations.window_open().curve().control_points(),
        [0.0, 0.0, 1.0, 1.0]
    );
    assert_eq!(
        animations.window_close().curve().control_points(),
        [0.42, 0.0, 0.58, 1.0]
    );
    assert_eq!(
        animations.window_minimize().curve(),
        AnimationCurve::DEFAULT
    );
    assert_eq!(
        animations.layer_open().curve().control_points(),
        [0.2, 0.3, 0.7, 0.8]
    );
    assert_eq!(
        animations.workspace_switch().curve().control_points(),
        [0.2, 0.3, 0.7, 0.8]
    );
    // an inline array still means what it always meant.
    assert_eq!(
        animations.special_workspace().curve().control_points(),
        [0.5, 1.0, 0.5, 1.0]
    );
    Ok(())
}

/// `defaults` seeds every family, and a section still wins over it.
///
/// the per-family default underneath must survive a `defaults` that omits the
/// field, or setting a curve globally would flatten the deliberate 220/160
/// duration split.
#[test]
fn defaults_seed_every_family_beneath_its_own_section() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
        sweets.curve("house", { 0.2, 0.3, 0.7, 0.8 })
        sweets.animations({
            defaults = { duration = 200, curve = "house" },
            window_open = { duration = 90 },
            layer_close = { curve = "linear" },
            overlay = { enabled = false },
        })
        "#,
    )?;
    let animations = config.animations();
    let seeded = [0.2, 0.3, 0.7, 0.8];
    for curve in [
        animations.window_move().curve(),
        animations.window_open().curve(),
        animations.window_close().curve(),
        animations.window_minimize().curve(),
        animations.layer_open().curve(),
        animations.special_workspace().curve(),
        animations.workspace_switch().curve(),
        animations.overlay().curve(),
    ] {
        assert_eq!(curve.control_points(), seeded);
    }
    for duration in [
        animations.window_move().duration(),
        animations.window_close().duration(),
        animations.window_minimize().duration(),
        animations.layer_open().duration(),
        animations.layer_close().duration(),
        animations.special_workspace().duration(),
        animations.workspace_switch().duration(),
        animations.overlay().duration(),
    ] {
        assert_eq!(duration.milliseconds(), 200);
    }
    // a section field wins over its layer's defaults, whatever the table order.
    assert_eq!(animations.window_open().duration().milliseconds(), 90);
    assert!(!animations.overlay().enabled());
    assert_eq!(
        animations.layer_close().curve().control_points(),
        [0.0, 0.0, 1.0, 1.0]
    );

    // a `defaults` naming one field leaves the other at its per-family value.
    let config = load_source(
        source(),
        br#"sweets.animations({ defaults = { curve = "linear" } })"#,
    )?;
    let animations = config.animations();
    assert_eq!(animations.window_move().duration().milliseconds(), 220);
    assert_eq!(animations.window_open().duration().milliseconds(), 160);
    assert_eq!(
        animations.window_open().curve().control_points(),
        [0.0, 0.0, 1.0, 1.0]
    );
    // it touches timing alone: every effect field keeps its own default.
    assert_eq!(animations.window_open().effect(), WindowAnimationType::Fade);
    assert_eq!(animations.window_open().distance(), SlideDistance::Edge);
    assert_eq!(animations.layer_open().origin(), SlideOrigin::Auto);
    Ok(())
}

/// the layer families accept exactly what a layer surface can be drawn with
#[test]
fn layer_animations_accept_only_translatable_effects() -> Result<(), sweets_config::ConfigError> {
    let defaults = Config::default().animations();
    for spec in [defaults.layer_open(), defaults.layer_close()] {
        assert!(spec.enabled());
        assert_eq!(spec.duration().milliseconds(), 160);
        assert_eq!(spec.effect(), WindowAnimationType::Fade);
        // the built-in origin is the surface's own anchor.
        assert_eq!(spec.origin(), SlideOrigin::Auto);
    }

    let config = load_source(
        source(),
        br#"
        sweets.animations({
            layer_open = { type = "slide", direction = "up", distance = 96, duration = 90 },
            layer_close = { type = "fade", duration = 240 },
        })
        "#,
    )?;
    let animations = config.animations();
    assert_eq!(animations.layer_open().effect(), WindowAnimationType::Slide);
    assert_eq!(
        animations.layer_open().origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Up)
    );
    // an explicit direction ignores whatever the surface is anchored to
    assert_eq!(
        animations
            .layer_open()
            .resolved(Some(WindowAnimationDirection::Down), clearing(900))
            .0,
        WindowAnimationDirection::Up
    );
    // a written distance is used as written, and never measures anything
    assert_eq!(animations.layer_open().distance(), fixed(96));
    assert_eq!(
        animations
            .layer_open()
            .resolved(Some(WindowAnimationDirection::Down), clearing(900))
            .1
            .value(),
        96
    );
    assert_eq!(animations.layer_open().duration().milliseconds(), 90);
    // independent of the opening, and of every window family.
    assert_eq!(animations.layer_close().effect(), WindowAnimationType::Fade);
    assert_eq!(animations.layer_close().duration().milliseconds(), 240);
    assert_eq!(animations.window_open().duration().milliseconds(), 160);
    Ok(())
}

/// `slide_fade` is a slide that also takes the shared machine's alpha
#[test]
fn slide_fade_is_a_slide_that_also_fades() -> Result<(), sweets_config::ConfigError> {
    // absent, so an existing configuration keeps the opaque slide it had
    for spec in [
        Config::default().animations().layer_open(),
        Config::default().animations().layer_close(),
    ] {
        assert!(!spec.slide_fades());
    }

    let config = load_source(
        source(),
        br#"
        sweets.animations({
            layer_open = { type = "slide_fade", direction = "auto", distance = 64 },
            layer_close = { type = "slide", direction = "up" },
        })
        "#,
    )?;
    let animations = config.animations();

    // a slide in every respect the shared machine can see, including once the
    // anchor has resolved its direction
    let open = animations.layer_open();
    assert_eq!(open.effect(), WindowAnimationType::Slide);
    assert!(open.slide_fades());
    assert_eq!(open.origin(), SlideOrigin::Auto);
    let (direction, travel) = open.resolved(Some(WindowAnimationDirection::Left), clearing(900));
    assert_eq!(direction, WindowAnimationDirection::Left);
    assert_eq!(travel.value(), 64);

    // the two halves are independent, so one may fade while the other does not
    let close = animations.layer_close();
    assert_eq!(close.effect(), WindowAnimationType::Slide);
    assert!(!close.slide_fades());

    // a section that goes back to a plain visual clears it rather than
    // retaining the previous candidate's answer
    let config = load_source(
        source(),
        br#"sweets.animations({ layer_open = { type = "fade" } })"#,
    )?;
    assert_eq!(
        config.animations().layer_open().effect(),
        WindowAnimationType::Fade
    );
    assert!(!config.animations().layer_open().slide_fades());
    Ok(())
}

/// every whole-object family takes `slide_fade`, and a plain `slide` in every
/// one of them travels without dissolving
#[test]
fn window_families_accept_slide_fade_and_an_auto_distance() -> Result<(), sweets_config::ConfigError>
{
    // `auto` is the built-in distance everywhere: the model that justifies a
    // slide not fading - the object arrives from beyond the edge, already
    // whole - is not true at a few dozen pixels
    let defaults = Config::default().animations();
    for spec in [
        defaults.window_open(),
        defaults.window_close(),
        defaults.window_minimize(),
        defaults.special_workspace().visual(),
    ] {
        assert_eq!(spec.distance(), SlideDistance::Edge);
        assert!(!spec.slide_fades());
    }

    let config = load_source(
        source(),
        br#"
        sweets.animations({
            window_open = { type = "slide_fade", direction = "up" },
            window_close = { type = "slide", direction = "down", distance = 320 },
            window_minimize = { type = "slide_fade", distance = "auto" },
            special_workspace = { type = "slide" },
        })
        "#,
    )?;
    let animations = config.animations();

    let open = animations.window_open();
    assert_eq!(open.effect(), WindowAnimationType::Slide);
    assert!(open.slide_fades());
    assert_eq!(
        open.origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Up)
    );
    assert_eq!(open.distance(), SlideDistance::Edge);

    // a written number wins over any measurement, and asks for no fade
    let close = animations.window_close();
    assert_eq!(close.effect(), WindowAnimationType::Slide);
    assert!(!close.slide_fades());
    assert_eq!(close.distance(), fixed(320));
    assert_eq!(
        close.resolve(|| None, clearing(1337)).1,
        WindowAnimationDistance::new(320).expect("within bounds")
    );

    // `auto` defers to the compositor's own measurement, which may exceed what
    // a configuration is allowed to write
    assert!(animations.window_minimize().slide_fades());
    assert_eq!(
        animations
            .window_minimize()
            .resolve(|| None, clearing(5120))
            .1,
        WindowAnimationDistance::resolved(5120)
    );

    // a section returning to a plain visual clears the bit rather than
    // retaining the previous candidate's answer
    let config = load_source(
        source(),
        br#"sweets.animations({ window_open = { type = "fade" } })"#,
    )?;
    assert!(!config.animations().window_open().slide_fades());
    Ok(())
}

/// `direction = "auto"` is the built-in in every family, and each answers it
/// from where its own object is
#[test]
fn window_families_accept_an_auto_direction() -> Result<(), sweets_config::ConfigError> {
    let defaults = Config::default().animations();
    for spec in [
        defaults.window_open(),
        defaults.window_close(),
        defaults.window_minimize(),
        defaults.special_workspace().visual(),
    ] {
        assert_eq!(spec.origin(), SlideOrigin::Auto);
    }

    let config = load_source(
        source(),
        br#"
        sweets.animations({
            window_open = { type = "slide", direction = "auto" },
            window_close = { type = "slide", direction = "left" },
        })
        "#,
    )?;
    let animations = config.animations();

    // `auto` defers to the compositor, which answers from the window's slot;
    // the closure stands in for that here.
    let open = animations.window_open();
    assert_eq!(open.origin(), SlideOrigin::Auto);
    assert_eq!(
        open.resolve(|| Some(WindowAnimationDirection::Right), clearing(900))
            .0,
        WindowAnimationDirection::Right
    );
    // a slot that lies along no edge derives nothing, and the effect survives
    // it: an origin that resolves nothing must not turn a slide into a fade.
    assert_eq!(
        open.resolve(|| None, clearing(900)).0,
        sweets_config::EDGELESS_DIRECTION
    );

    // a written direction never consults the slot at all.
    let close = animations.window_close();
    assert_eq!(
        close.origin(),
        SlideOrigin::Fixed(WindowAnimationDirection::Left)
    );
    assert_eq!(
        close
            .resolve(
                || panic!("a written direction must not derive"),
                clearing(900)
            )
            .0,
        WindowAnimationDirection::Left
    );
    Ok(())
}

/// `direction = "auto"` resolves from whatever the surface is anchored to
#[test]
fn an_unresolvable_anchor_falls_back_to_the_default_axis() -> Result<(), sweets_config::ConfigError>
{
    let config = load_source(
        source(),
        br#"
        sweets.animations({
            layer_open = { type = "slide", direction = "auto", distance = 64 },
            layer_close = { type = "fade", direction = "auto" },
        })
        "#,
    )?;
    let animations = config.animations();
    assert_eq!(animations.layer_open().origin(), SlideOrigin::Auto);

    let (against_an_edge, edge_travel) = animations
        .layer_open()
        .resolved(Some(WindowAnimationDirection::Left), clearing(900));
    assert_eq!(against_an_edge, WindowAnimationDirection::Left);
    assert_eq!(edge_travel.value(), 64);

    let (against_nothing, edgeless_travel) = animations.layer_open().resolved(None, clearing(900));
    assert_eq!(against_nothing, LayerAnimationSpec::EDGELESS_DIRECTION);
    assert_eq!(edgeless_travel.value(), 64);
    assert_eq!(
        animations.layer_close().resolved(None, clearing(900)).0,
        LayerAnimationSpec::EDGELESS_DIRECTION
    );
    Ok(())
}

/// `distance = "auto"` measures the surface rather than trusting a number
#[test]
fn an_auto_distance_defers_to_the_compositor_measurement() -> Result<(), sweets_config::ConfigError>
{
    for spec in [
        Config::default().animations().layer_open(),
        Config::default().animations().layer_close(),
    ] {
        assert_eq!(spec.distance(), SlideDistance::Edge);
    }

    let config = load_source(
        source(),
        br#"
        sweets.animations({
            layer_open = { type = "slide", direction = "up", distance = "auto" },
            layer_close = { type = "slide", direction = "auto", distance = 120 },
        })
        "#,
    )?;
    let animations = config.animations();

    assert_eq!(animations.layer_open().distance(), SlideDistance::Edge);
    assert_eq!(
        animations
            .layer_open()
            .resolved(Some(WindowAnimationDirection::Up), clearing(1337))
            .1
            .value(),
        1337
    );

    // a written number wins over any measurement, on either half.
    assert_eq!(animations.layer_close().distance(), fixed(120));
    assert_eq!(
        animations
            .layer_close()
            .resolved(Some(WindowAnimationDirection::Up), clearing(1337))
            .1
            .value(),
        120
    );

    assert_eq!(
        animations
            .layer_open()
            .resolved(Some(WindowAnimationDirection::Left), clearing(5120))
            .1
            .value(),
        5120
    );
    assert_eq!(
        WindowAnimationDistance::resolved(WindowAnimationDistance::RESOLVED_MAX + 1).value(),
        WindowAnimationDistance::RESOLVED_MAX
    );

    // going back to a written distance clears the policy rather than retaining
    // the previous candidate's answer
    let config = load_source(
        source(),
        br#"sweets.animations({ layer_open = { distance = 32 } })"#,
    )?;
    assert_eq!(config.animations().layer_open().distance(), fixed(32));
    Ok(())
}
