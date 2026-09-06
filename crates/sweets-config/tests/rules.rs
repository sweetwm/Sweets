use std::path::Path;

use sweets_config::{
    BlurMode, ConfigErrorKind, OnActivate, RulePosition, RuleResolutionError, ViewBackend,
    ViewIdentity, WINDOW_RULE_LIMIT, WindowAnchor, WindowStacking, load_source,
};

fn source() -> &'static Path {
    Path::new("/test/window-rules.lua")
}

#[test]
fn popup_only_window_rule_is_valid() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "org.gnome.Nautilus", popups = { opacity = 0.9, blur = true, blur_mode = "scene", corner_radius = 18 } })"#,
    )?;
    let identity = ViewIdentity::xdg(Some("org.gnome.Nautilus".to_owned()), None, false, false);

    assert_eq!(config.window_rules().len(), 1);
    let popups = config.resolve_view_appearance(&identity).popups();
    assert_eq!(popups.opacity().value(), 0.9);
    assert_eq!(popups.blur(), Some(true));
    assert_eq!(popups.blur_mode(), Some(BlurMode::Scene));
    assert_eq!(
        popups.corner_radius().map(|radius| radius.corners()),
        Some([18; 4])
    );
    Ok(())
}

#[test]
fn rules_resolve_exactly_in_declaration_order() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({
                backend = "xdg",
                focus = false,
                adaptive_sync = false,
                corner_radius = 3,
                popups = {
                    opacity = 0.8,
                    blur = true,
                    blur_mode = "optimized",
                    corner_radius = {
                        top_left = 2,
                        top_right = 4,
                        bottom_right = 6,
                        bottom_left = 8,
                    },
                },
            })
            sweets.window_rule({
                app_id = "dev.zed.Zed",
                workspace = 2,
                size = { 0.5, 600 },
                position = "top-right",
                stacking = "above",
                adaptive_sync = true,
                corner_radius = 18,
                popups = { opacity = 0.6, blur_mode = "scene", corner_radius = 16 },
            })
            sweets.window_rule({
                title = "Project",
                focus = true,
                size = { 960, 540 },
                corner_radius = {
                    top_left = 2,
                    top_right = 4,
                    bottom_right = 6,
                    bottom_left = 8,
                },
            })
            sweets.window_rule({
                backend = "xwayland",
                app_id = "steam",
                monitor = "DP-1",
                corner_radius = 0,
            })
            sweets.window_rule({
                backend = "xdg",
                app_id = "steam",
                workspace = 4,
            })
            sweets.window_rule({
                dialog = true,
                transient = true,
                floating = true,
            })
        "#,
    )?;

    assert_eq!(config.window_rules().len(), 6);
    let first_size = config.window_rules()[1]
        .policy()
        .size()
        .expect("fractional size is retained");
    assert_eq!(first_size.width().value(), 0.5);
    assert!(first_size.width().is_fraction());
    let identity = ViewIdentity::xdg(
        Some("dev.zed.Zed".to_owned()),
        Some("Project".to_owned()),
        false,
        false,
    );
    let policy = config
        .resolve_opening_policy(&identity)
        .expect("matching rule combination is valid");
    assert_eq!(policy.workspace(), Some(2));
    assert_eq!(policy.monitor(), None);
    assert_eq!(policy.floating(), Some(true));
    assert_eq!(policy.focus(), Some(true));
    let size = policy.size().expect("later size override is retained");
    assert_eq!(size.width().value(), 960.0);
    assert!(!size.width().is_fraction());
    assert_eq!(size.height().value(), 540.0);
    assert_eq!(
        policy.position(),
        Some(RulePosition::Anchor(WindowAnchor::TopRight))
    );
    assert_eq!(policy.stacking(), Some(WindowStacking::Above));
    assert_eq!(policy.adaptive_sync(), Some(true));
    let popups = config.resolve_view_appearance(&identity).popups();
    assert_eq!(popups.opacity().value(), 0.6);
    assert_eq!(popups.blur(), Some(true));
    assert_eq!(popups.blur_mode(), Some(BlurMode::Scene));
    assert_eq!(
        popups.corner_radius().map(|radius| radius.corners()),
        Some([16; 4])
    );
    assert_eq!(
        policy.corner_radius().map(|radius| radius.corners()),
        Some([2, 4, 6, 8])
    );

    let case_mismatch = ViewIdentity::xdg(
        Some("dev.zed.zed".to_owned()),
        Some("project".to_owned()),
        false,
        false,
    );
    let policy = config
        .resolve_opening_policy(&case_mismatch)
        .expect("backend-only rule remains valid");
    assert_eq!(policy.focus(), Some(false));
    assert_eq!(policy.adaptive_sync(), Some(false));
    assert_eq!(
        policy.corner_radius().map(|radius| radius.corners()),
        Some([3; 4])
    );
    assert_eq!(policy.workspace(), None);
    assert_eq!(policy.size(), None);
    let popups = config.resolve_view_appearance(&case_mismatch).popups();
    assert_eq!(popups.opacity().value(), 0.8);
    assert_eq!(popups.blur(), Some(true));
    assert_eq!(popups.blur_mode(), Some(BlurMode::Optimized));
    assert_eq!(
        popups.corner_radius().map(|radius| radius.corners()),
        Some([2, 4, 6, 8])
    );

    let x11 = ViewIdentity::xwayland(
        Some("steam".to_owned()),
        Some("Steam".to_owned()),
        Some("Steam".to_owned()),
        false,
        false,
    );
    assert_eq!(x11.backend(), ViewBackend::XWayland);
    assert_eq!(x11.app_id(), Some("steam"));
    assert_eq!(x11.class(), Some("steam"));
    assert_eq!(x11.instance(), Some("Steam"));
    let policy = config
        .resolve_opening_policy(&x11)
        .expect("X11 class normalization matches the XWayland rule");
    assert_eq!(policy.monitor(), Some("DP-1"));
    assert_eq!(policy.workspace(), None);
    assert_eq!(policy.focus(), None);
    assert!(
        policy
            .corner_radius()
            .is_some_and(|radius| radius.is_zero())
    );

    let dialog = ViewIdentity::xdg(None, Some("Dialog".to_owned()), true, true);
    let policy = config
        .resolve_opening_policy(&dialog)
        .expect("typed dialog and transient facts match");
    assert_eq!(policy.floating(), Some(true));
    Ok(())
}

#[test]
fn parser_rejects_invalid_and_unbounded_rules() {
    for invalid in [
        r#"sweets.window_rule()"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv" }, {})"#.to_owned(),
        r#"sweets.window_rule({ workspace = 2 })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "" })"#.to_owned(),
        r#"sweets.window_rule({ backend = "XDG" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", workspace = 2, monitor = "DP-1" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", floating = false, size = { 10, 10 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", maximized = true, fullscreen = true })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", size = { 0, 10 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", position = { 1, 16385 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", position = "middle" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", stacking = "overlay" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", adaptive_sync = "yes" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = -1 })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = 1025 })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = 1.5 })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = {} })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = { top_left = 1, top_right = 2, bottom_right = 3 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = { top_left = 1, top_right = 2, bottom_right = 3, bottom_left = 4, typo = 5 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = { 1, 2, 3, 4 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = { top_left = 1, top_right = 2, bottom_right = 3, bottom_left = 1025 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", on_xdg_activate = "urgent" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", on_xdg_activate = "Focus" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", on_xdg_activate = true })"#.to_owned(),
        r#"sweets.appearance_rule({ app_id = "mpv", on_xdg_activate = "focus" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = true })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = {} })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { opacity = -0.01 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { opacity = 1.01 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { opacity = 0/0 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { blur = "yes" } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { blur_mode = "fast" } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { corner_radius = -1 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { corner_radius = 1025 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { corner_radius = {} } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", popups = { corner_radius = { top_left = 1, top_right = 2, bottom_right = 3 } } })"#.to_owned(),
        r#"sweets.rule({ app_id = "mpv", popups = { opacity = 0.5 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", callback = function() end })"#.to_owned(),
        format!("sweets.window_rule({{ app_id = {:?} }})", "a".repeat(257)),
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid window rule must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }

    let excessive_count = (0..=WINDOW_RULE_LIMIT)
        .map(|index| format!("sweets.window_rule({{ app_id = \"app-{index}\", focus = true }})"))
        .collect::<Vec<_>>()
        .join("\n");
    let error =
        load_source(source(), excessive_count.as_bytes()).expect_err("rule count must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);

    let excessive_bytes = (0..WINDOW_RULE_LIMIT)
        .map(|index| {
            format!(
                "sweets.window_rule({{ app_id = {:?}, monitor = {:?} }})",
                format!("{index:03}{}", "a".repeat(253)),
                "m".repeat(256)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let error = load_source(source(), excessive_bytes.as_bytes())
        .expect_err("aggregate retained rule bytes must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn deprecated_rule_entry_points_feed_one_ordered_window_rule_set()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.rule({ app_id = "foot", workspace = 2 })
            sweets.appearance_rule({ app_id = "foot", opacity = 0.75 })
        "#,
    )?;

    assert_eq!(config.window_rules().len(), 2);
    assert_eq!(
        config.window_rule_deprecation().summary(),
        Some("sweets.rule and sweets.appearance_rule are deprecated; use sweets.window_rule")
    );
    let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    assert_eq!(
        config
            .resolve_opening_policy(&identity)
            .expect("opening compatibility rule resolves")
            .workspace(),
        Some(2)
    );
    assert_eq!(
        config.resolve_view_appearance(&identity).opacity().value(),
        0.75
    );
    Ok(())
}

#[test]
fn maximum_rule_set_stays_within_the_config_worker_contract()
-> Result<(), sweets_config::ConfigError> {
    let source_text = (0..WINDOW_RULE_LIMIT)
        .map(|index| {
            format!(
                "sweets.window_rule({{ app_id = \"app-{index}\", workspace = {} }})",
                index % 10 + 1
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let config = load_source(source(), source_text.as_bytes())?;
    assert_eq!(config.window_rules().len(), WINDOW_RULE_LIMIT);
    Ok(())
}

#[test]
fn conflicting_effective_properties_fail_during_pure_resolution()
-> Result<(), sweets_config::ConfigError> {
    for (source_text, expected) in [
        (
            r#"
                sweets.window_rule({ app_id = "app", size = { 800, 600 } })
                sweets.window_rule({ title = "Window", floating = false })
            "#,
            RuleResolutionError::TiledGeometryConflict,
        ),
        (
            r#"
                sweets.window_rule({ app_id = "app", workspace = 2 })
                sweets.window_rule({ title = "Window", monitor = "DP-1" })
            "#,
            RuleResolutionError::WorkspaceMonitorConflict,
        ),
        (
            r#"
                sweets.window_rule({ app_id = "app", maximized = true })
                sweets.window_rule({ title = "Window", fullscreen = true })
            "#,
            RuleResolutionError::MaximizedFullscreenConflict,
        ),
    ] {
        let config = load_source(source(), source_text.as_bytes())?;
        let identity = ViewIdentity::xdg(
            Some("app".to_owned()),
            Some("Window".to_owned()),
            false,
            false,
        );
        assert_eq!(config.resolve_opening_policy(&identity), Err(expected));
    }
    Ok(())
}

#[test]
fn identity_strings_are_bounded_without_splitting_utf8() {
    let identity = ViewIdentity::xdg(
        Some(format!("{}é", "a".repeat(511))),
        Some("title".repeat(200)),
        true,
        true,
    );
    assert_eq!(identity.app_id().map(str::len), Some(511));
    assert_eq!(identity.title().map(str::len), Some(512));
    assert!(identity.is_dialog());
    assert!(identity.is_transient());
}

#[test]
fn on_xdg_activate_is_an_overlaid_opening_property() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "firefox", on_xdg_activate = "focus" })
            sweets.window_rule({ title = "Picture-in-Picture", on_xdg_activate = "set_urgent" })
            sweets.window_rule({ app_id = "mpv", on_xdg_activate = "ignore" })
        "#,
    )?;

    let resolve = |app_id: &str, title: Option<&str>| {
        config
            .resolve_opening_policy(&ViewIdentity::xdg(
                Some(app_id.to_owned()),
                title.map(str::to_owned),
                false,
                false,
            ))
            .unwrap_or_else(|error| panic!("rule should resolve: {error}"))
            .on_activate()
    };

    // A later matching rule overlays an earlier one, exactly like every other
    // opening property
    assert_eq!(resolve("firefox", None), Some(OnActivate::Focus));
    assert_eq!(
        resolve("firefox", Some("Picture-in-Picture")),
        Some(OnActivate::SetUrgent)
    );
    assert_eq!(resolve("mpv", None), Some(OnActivate::Ignore));
    // An unmatched window keeps the serial-derived default
    assert_eq!(resolve("foot", None), None);
    Ok(())
}
