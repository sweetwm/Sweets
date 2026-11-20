use std::path::Path;

use sweets_config::{
    BlurIgnoreAlpha, BlurMode, ConfigErrorKind, LAYER_RULE_LIMIT, LayerAppearance, LayerIdentity,
    LayerKind, SlideDistance, SlideOrigin, ViewOpacity, WindowAnimationDirection,
    WindowAnimationDistance, load_source, resolve_layer_appearance,
};

fn source() -> &'static Path {
    Path::new("/test/layer-rules.lua")
}

#[test]
fn popup_only_layer_rule_is_valid() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"sweets.layer_rule({ namespace = "waybar", popups = { opacity = 0.85, blur = true, blur_mode = "scene", corner_radius = 12 } })"#,
    )?;
    let identity = LayerIdentity::new("waybar".to_owned(), LayerKind::Top);

    assert_eq!(config.layer_rules().len(), 1);
    let popups = config.resolve_layer_appearance(&identity).popups();
    assert_eq!(popups.opacity().value(), 0.85);
    assert_eq!(popups.blur(), Some(true));
    assert_eq!(popups.blur_mode(), Some(BlurMode::Scene));
    assert_eq!(
        popups.corner_radius().map(|radius| radius.corners()),
        Some([12; 4])
    );
    Ok(())
}

#[test]
fn a_layer_rule_rounds_the_corners_it_names() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"sweets.layer_rule({ namespace = "waybar", shadow = true, corner_radius = { bottom_right = 12, bottom_left = 12 } })"#,
    )?;
    let identity = LayerIdentity::new("waybar".to_owned(), LayerKind::Top);
    let appearance = config.resolve_layer_appearance(&identity);
    assert_eq!(appearance.shadow(), Some(true));
    assert_eq!(
        appearance.corner_radius().map(|radius| radius.corners()),
        Some([0, 0, 12, 12])
    );
    Ok(())
}

#[test]
fn layer_rules_match_exact_identity_and_overlay_in_order() -> Result<(), sweets_config::ConfigError>
{
    let config = load_source(
        source(),
        br#"
            sweets.layer_rule({ namespace = "waybar", opacity = 0.9, popups = { opacity = 0.8, blur = true, blur_mode = "optimized", corner_radius = { top_left = 2, top_right = 4, bottom_right = 6, bottom_left = 8 } } })
            sweets.layer_rule({ layer = "top", blur = true, blur_mode = "scene", blur_ignore_alpha = 0.2, popups = { opacity = 0.6, blur_mode = "scene", corner_radius = 14 } })
            sweets.layer_rule({ namespace = "waybar", layer = "top", opacity = 0.7, blur = false, blur_ignore_alpha = 0.35, popups = { opacity = 0.7, blur = false } })
        "#,
    )?;

    assert_eq!(config.layer_rules().len(), 3);
    let mut waybar = LayerIdentity::new("waybar".to_owned(), LayerKind::Bottom);
    assert_eq!(
        config.resolve_layer_appearance(&waybar).opacity(),
        ViewOpacity::new(0.9).expect("test opacity is valid")
    );
    assert_eq!(config.resolve_layer_appearance(&waybar).blur(), None);
    let popups = config.resolve_layer_appearance(&waybar).popups();
    assert_eq!(popups.opacity().value(), 0.8);
    assert_eq!(popups.blur(), Some(true));
    assert_eq!(popups.blur_mode(), Some(BlurMode::Optimized));
    assert_eq!(
        popups.corner_radius().map(|radius| radius.corners()),
        Some([2, 4, 6, 8])
    );

    waybar.set_layer(LayerKind::Top);
    let appearance = config.resolve_layer_appearance(&waybar);
    assert_eq!(
        appearance.opacity(),
        ViewOpacity::new(0.7).expect("test opacity is valid")
    );
    assert_eq!(appearance.blur(), Some(false));
    assert_eq!(appearance.blur_mode(), Some(BlurMode::Scene));
    assert_eq!(appearance.blur_ignore_alpha(), BlurIgnoreAlpha::new(0.35));
    assert_eq!(appearance.popups().opacity().value(), 0.7);
    assert_eq!(appearance.popups().blur(), Some(false));
    assert_eq!(appearance.popups().blur_mode(), Some(BlurMode::Scene));
    assert_eq!(
        appearance
            .popups()
            .corner_radius()
            .map(|radius| radius.corners()),
        Some([14; 4])
    );

    let case_mismatch = LayerIdentity::new("Waybar".to_owned(), LayerKind::Bottom);
    assert_eq!(
        config.resolve_layer_appearance(&case_mismatch),
        LayerAppearance::default()
    );
    Ok(())
}

#[test]
fn layer_rule_rejects_invalid_shapes_and_values() {
    for invalid in [
        r#"sweets.layer_rule()"#,
        r#"sweets.layer_rule({}, {})"#,
        r#"sweets.layer_rule({ opacity = 0.5 })"#,
        r#"sweets.layer_rule({ namespace = "waybar" })"#,
        r#"sweets.layer_rule({ namespace = "", opacity = 0.5 })"#,
        r#"sweets.layer_rule({ layer = "TOP", opacity = 0.5 })"#,
        r#"sweets.layer_rule({ layer = "top", opacity = -0.01 })"#,
        r#"sweets.layer_rule({ layer = "top", opacity = 1.01 })"#,
        r#"sweets.layer_rule({ layer = "top", opacity = 0/0 })"#,
        r#"sweets.layer_rule({ layer = "top", blur = "yes" })"#,
        r#"sweets.layer_rule({ layer = "top", blur_mode = "fast" })"#,
        r#"sweets.layer_rule({ layer = "top", blur_ignore_alpha = -0.01 })"#,
        r#"sweets.layer_rule({ layer = "top", blur_ignore_alpha = 1.01 })"#,
        r#"sweets.layer_rule({ layer = "top", blur_ignore_alpha = 0/0 })"#,
        r#"sweets.layer_rule({ layer = "top", blur_ignore_alpha = "zero" })"#,
        r#"sweets.layer_rule({ layer = "top", opacity = 0.5, app_id = "foot" })"#,
        r#"sweets.layer_rule({ layer = "top", animation = "off" })"#,
        r#"sweets.layer_rule({ layer = "top", animation = 0 })"#,
        r#"sweets.layer_rule({ layer = "top", animation_direction = "sideways" })"#,
        r#"sweets.layer_rule({ layer = "top", animation_direction = "AUTO" })"#,
        r#"sweets.layer_rule({ layer = "top", animation_direction = true })"#,
        r#"sweets.layer_rule({ layer = "top", animation_direction = 1 })"#,
        r#"sweets.layer_rule({ layer = "top", animation_distance = "edge" })"#,
        r#"sweets.layer_rule({ layer = "top", animation_distance = "AUTO" })"#,
        r#"sweets.layer_rule({ layer = "top", animation_distance = true })"#,
        r#"sweets.layer_rule({ layer = "top", animation_distance = -1 })"#,
        r#"sweets.layer_rule({ layer = "top", animation_distance = 4097 })"#,
        r#"sweets.layer_rule({ layer = "top", animation_distance = 1.5 })"#,
        r#"sweets.layer_rule({ layer = "top", popups = true })"#,
        r#"sweets.layer_rule({ layer = "top", popups = {} })"#,
        r#"sweets.layer_rule({ layer = "top", popups = { opacity = -0.01 } })"#,
        r#"sweets.layer_rule({ layer = "top", popups = { opacity = 1.01 } })"#,
        r#"sweets.layer_rule({ layer = "top", popups = { opacity = 0/0 } })"#,
        r#"sweets.layer_rule({ layer = "top", popups = { blur = "yes" } })"#,
        r#"sweets.layer_rule({ layer = "top", popups = { blur_mode = "fast" } })"#,
        r#"sweets.layer_rule({ layer = "top", popups = { corner_radius = -1 } })"#,
        r#"sweets.layer_rule({ layer = "top", popups = { corner_radius = 1025 } })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid layer rule must reject the complete candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}

#[test]
fn layer_rule_count_is_independently_bounded() {
    let mut source_text = String::new();
    for _ in 0..LAYER_RULE_LIMIT {
        source_text.push_str("sweets.layer_rule({ layer = \"top\", opacity = 0.5 })\n");
    }
    let config = load_source(source(), source_text.as_bytes())
        .expect("the exact layer-rule limit should load");
    assert_eq!(config.layer_rules().len(), LAYER_RULE_LIMIT);

    source_text.push_str("sweets.layer_rule({ layer = \"top\", opacity = 0.5 })\n");
    let error = load_source(source(), source_text.as_bytes())
        .expect_err("layer rule count must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn layer_identity_bounds_untrusted_namespace_without_splitting_utf8() {
    let identity = LayerIdentity::new("é".repeat(300), LayerKind::Overlay);
    assert!(identity.namespace().len() <= 512);
    assert!(
        identity
            .namespace()
            .is_char_boundary(identity.namespace().len())
    );
    assert_eq!(identity.layer(), LayerKind::Overlay);
}

/// `animation = false` opts one namespace or layer out, and counts as a
/// property in its own right
#[test]
fn layer_rule_animation_opts_out_and_stands_alone() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
        sweets.layer_rule({ namespace = "waybar", animation = false })
        sweets.layer_rule({ namespace = "rofi", opacity = 0.9 })
        sweets.layer_rule({ layer = "overlay", animation = false })
        sweets.layer_rule({ namespace = "rofi", animation = true })
        "#,
    )?;
    let rules = config.layer_rules();
    let resolve = |namespace: &str, layer| {
        sweets_config::resolve_layer_appearance(
            rules,
            &LayerIdentity::new(namespace.to_owned(), layer),
        )
    };

    // a rule carrying nothing but `animation` is valid on its own.
    assert_eq!(resolve("waybar", LayerKind::Top).animation(), Some(false));
    // absent is not the same as `Some(true)`.
    assert_eq!(
        LayerAppearance::default().animation(),
        None,
        "the built-in default defers to animations.layer_open"
    );
    // a rule that says nothing about animation leaves it absent
    assert_eq!(resolve("mako", LayerKind::Top).animation(), None);
    // later rules win: the overlay opt-out is overridden by the rofi opt-in
    assert_eq!(resolve("rofi", LayerKind::Overlay).animation(), Some(true));
    // and still applies to an overlay surface no later rule names
    assert_eq!(resolve("mako", LayerKind::Overlay).animation(), Some(false));
    Ok(())
}

/// `animation_direction` overrides where one namespace's slide travels from
#[test]
fn layer_rule_animation_direction_overrides_the_resolved_origin()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
        sweets.layer_rule({ namespace = "sweetwall", animation_direction = "left" })
        sweets.layer_rule({ namespace = "rofi", opacity = 0.9 })
        sweets.layer_rule({ layer = "overlay", animation_direction = "up" })
        sweets.layer_rule({ namespace = "rofi", animation_direction = "auto" })
        "#,
    )?;
    let rules = config.layer_rules();
    let resolve = |namespace: &str, layer| {
        sweets_config::resolve_layer_appearance(
            rules,
            &LayerIdentity::new(namespace.to_owned(), layer),
        )
    };

    // a rule carrying nothing but `animation_direction` is valid on its own
    assert_eq!(
        resolve("sweetwall", LayerKind::Top).animation_direction(),
        Some(SlideOrigin::Fixed(WindowAnimationDirection::Left))
    );
    // absent is not the same as `auto`: it defers rather than forcing anchor
    // derivation over a globally fixed direction
    assert_eq!(
        LayerAppearance::default().animation_direction(),
        None,
        "the built-in default defers to animations.layer_open"
    );
    // a rule that says nothing about direction leaves it absent
    assert_eq!(resolve("mako", LayerKind::Top).animation_direction(), None);
    // later rules win, and `auto` is a value that overrides rather than a way
    // of saying nothing
    assert_eq!(
        resolve("rofi", LayerKind::Overlay).animation_direction(),
        Some(SlideOrigin::Auto)
    );
    // the layer-wide rule still applies to an overlay no later rule names
    assert_eq!(
        resolve("mako", LayerKind::Overlay).animation_direction(),
        Some(SlideOrigin::Fixed(WindowAnimationDirection::Up))
    );
    Ok(())
}

/// `animation_distance` overrides how far one namespace's slide travels
#[test]
fn layer_rule_animation_distance_overrides_the_resolved_distance()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
        sweets.layer_rule({ namespace = "mako", animation_distance = 64 })
        sweets.layer_rule({ namespace = "rofi", opacity = 0.9 })
        sweets.layer_rule({ layer = "overlay", animation_distance = 200 })
        sweets.layer_rule({ namespace = "rofi", animation_distance = "auto" })
        "#,
    )?;
    let rules = config.layer_rules();
    let resolve = |namespace: &str, layer| {
        sweets_config::resolve_layer_appearance(
            rules,
            &LayerIdentity::new(namespace.to_owned(), layer),
        )
    };

    // a rule carrying nothing but `animation_distance` is valid on its own
    assert_eq!(
        resolve("mako", LayerKind::Top).animation_distance(),
        Some(SlideDistance::Fixed(
            WindowAnimationDistance::new(64).expect("64 is within bounds")
        ))
    );
    // absent is not the same as `auto`: it defers rather than forcing the
    // measurement over a globally fixed number
    assert_eq!(
        LayerAppearance::default().animation_distance(),
        None,
        "the built-in default defers to animations.layer_open"
    );
    assert_eq!(resolve("waybar", LayerKind::Top).animation_distance(), None);
    // later rules win, and `auto` overrides rather than saying nothing
    assert_eq!(
        resolve("rofi", LayerKind::Overlay).animation_distance(),
        Some(SlideDistance::Edge)
    );
    // the layer-wide rule still applies to an overlay no later rule names
    assert_eq!(
        resolve("waybar", LayerKind::Overlay).animation_distance(),
        Some(SlideDistance::Fixed(
            WindowAnimationDistance::new(200).expect("200 is within bounds")
        ))
    );
    Ok(())
}

#[test]
fn namespace_patterns_select_layer_roots() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.layer_rule({
                namespace = { suffix = "-notifications" },
                animation_distance = 60,
            })
            sweets.layer_rule({ namespace = { prefix = "WAYBAR", ignore_case = true }, blur = true })
        "#,
    )?;
    let rules = config.layer_rules();

    let appearance = sweets_config::resolve_layer_appearance(
        rules,
        &LayerIdentity::new("mako-notifications".to_owned(), LayerKind::Overlay),
    );
    assert_eq!(
        appearance.animation_distance(),
        Some(SlideDistance::Fixed(
            WindowAnimationDistance::new(60).unwrap_or_else(|| panic!("60 is a valid distance"))
        ))
    );
    assert_eq!(appearance.blur(), None);

    let appearance = sweets_config::resolve_layer_appearance(
        rules,
        &LayerIdentity::new("waybar-top".to_owned(), LayerKind::Top),
    );
    assert_eq!(appearance.blur(), Some(true));
    assert_eq!(appearance.animation_distance(), None);

    // a bare string keeps its exact meaning, so it must not match a superstring.
    let config = load_source(
        source(),
        br#"sweets.layer_rule({ namespace = "waybar", blur = true })"#,
    )?;
    assert!(
        sweets_config::resolve_layer_appearance(
            config.layer_rules(),
            &LayerIdentity::new("waybar-top".to_owned(), LayerKind::Top),
        )
        .blur()
        .is_none()
    );
    Ok(())
}

#[test]
fn invalid_namespace_patterns_are_rejected() {
    for invalid in [
        r#"sweets.layer_rule({ namespace = "", blur = true })"#,
        r#"sweets.layer_rule({ namespace = { prefix = "" }, blur = true })"#,
        r#"sweets.layer_rule({ namespace = { matches = "bar" }, blur = true })"#,
        r#"sweets.layer_rule({ namespace = { prefix = "a", contains = "b" }, blur = true })"#,
        r#"sweets.layer_rule({ namespace = { ignore_case = true }, blur = true })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid pattern must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}

#[test]
fn layer_rules_resolve_block_out_and_a_later_none_releases_an_earlier_one()
-> Result<(), sweets_config::ConfigError> {
    use sweets_config::BlockOutFrom;

    let config = load_source(
        source(),
        br#"
            sweets.layer_rule({ layer = "overlay", block_out_from = "screen_capture" })
            sweets.layer_rule({ namespace = "notifications", block_out_from = "screencast" })
            sweets.layer_rule({ namespace = "notifications", block_out_style = "hide" })
            sweets.layer_rule({ namespace = "waybar", block_out_from = "none" })
        "#,
    )?;
    let resolve = |namespace: &str, layer| {
        config
            .resolve_layer_appearance(&LayerIdentity::new(namespace.to_owned(), layer))
            .block_out_from()
    };

    assert_eq!(
        resolve("lockscreen", LayerKind::Overlay),
        BlockOutFrom::ScreenCapture
    );
    assert_eq!(
        resolve("notifications", LayerKind::Overlay),
        BlockOutFrom::Screencast
    );
    let appearance = |namespace: &str| {
        config.resolve_layer_appearance(&LayerIdentity::new(
            namespace.to_owned(),
            LayerKind::Overlay,
        ))
    };
    assert_eq!(
        appearance("notifications").block_out().style,
        sweets_config::BlockOutStyle::Hide
    );
    assert_eq!(
        appearance("lockscreen").block_out().style,
        sweets_config::BlockOutStyle::Black
    );
    assert_eq!(resolve("waybar", LayerKind::Overlay), BlockOutFrom::None);
    // a namespace the overlay rule cannot reach on another layer
    assert_eq!(
        resolve("wallpaper", LayerKind::Background),
        BlockOutFrom::None
    );
    Ok(())
}

#[test]
fn a_block_out_only_layer_rule_is_valid() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"sweets.layer_rule({ namespace = "notifications", block_out_from = "screencast" })"#,
    )?;
    assert_eq!(config.layer_rules().len(), 1);
    Ok(())
}

#[test]
fn an_exclusion_skips_a_layer_rule_its_required_predicates_accepted()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.layer_rule({
                layer = "top",
                exclude = { { namespace = "notifications" }, { namespace = "osd" } },
                blur = true,
            })
            sweets.layer_rule({ exclude = { namespace = "waybar" }, shadow = true })
        "#,
    )?;
    let rules = config.layer_rules();

    let blurred = LayerIdentity::new("waybar".to_owned(), LayerKind::Top);
    assert_eq!(resolve_layer_appearance(rules, &blurred).blur(), Some(true));
    assert_eq!(resolve_layer_appearance(rules, &blurred).shadow(), None);

    let notifications = LayerIdentity::new("notifications".to_owned(), LayerKind::Top);
    assert_eq!(
        resolve_layer_appearance(rules, &notifications).blur(),
        None,
        "an excluded namespace keeps the rule from applying"
    );
    assert_eq!(
        resolve_layer_appearance(rules, &notifications).shadow(),
        Some(true)
    );
    Ok(())
}

#[test]
fn malformed_layer_exclusions_are_rejected() {
    for invalid in [
        r#"sweets.layer_rule({ namespace = "a", exclude = {}, blur = true })"#,
        r#"sweets.layer_rule({ namespace = "a", exclude = { {} }, blur = true })"#,
        r#"sweets.layer_rule({ namespace = "a", exclude = { opacity = 0.5 }, blur = true })"#,
        r#"sweets.layer_rule({ namespace = "a", exclude = { layer = "middle" }, blur = true })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("malformed layer exclusion must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}
