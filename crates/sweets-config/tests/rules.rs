use std::path::Path;

use sweets_config::{
    BlurMode, ConfigErrorKind, DecorationPreference, OnActivate, RulePosition, RuleResolutionError,
    StringMatch, StringPredicate, ViewBackend, ViewIdentity, WINDOW_RULE_EXCLUDE_LIMIT,
    WINDOW_RULE_LIMIT, WindowAnchor, WindowStacking, load_source,
};

fn source() -> &'static Path {
    Path::new("/test/window-rules.lua")
}

#[test]
fn client_decorations_are_an_opening_rule_with_explicit_server_override() {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ backend = "xdg", app_id = { prefix = "org.gnome." }, decorations = "client" })
            sweets.window_rule({ app_id = "org.gnome.Terminal", decorations = "server" })
        "#,
    )
    .expect("decoration preferences are valid");
    let identity = |app_id: &str| ViewIdentity::xdg(Some(app_id.to_owned()), None, false, false);
    assert_eq!(
        config
            .resolve_opening_policy(&identity("org.gnome.Nautilus"))
            .expect("rule resolves")
            .decorations(),
        Some(DecorationPreference::Client)
    );
    assert_eq!(
        config
            .resolve_opening_policy(&identity("org.gnome.Terminal"))
            .expect("override resolves")
            .decorations(),
        Some(DecorationPreference::Server)
    );
    assert_eq!(
        config
            .resolve_opening_policy(&identity("foot"))
            .expect("default resolves")
            .decorations(),
        None
    );
    for invalid in ["\"none\"", "true", "7"] {
        let source_text =
            format!("sweets.window_rule({{ app_id = \"app\", decorations = {invalid} }})");
        assert!(load_source(source(), source_text.as_bytes()).is_err());
    }
    assert!(
        load_source(
            source(),
            br#"sweets.appearance_rule({ app_id = "app", decorations = "client" })"#
        )
        .is_err()
    );
}

#[test]
fn opening_monitor_accepts_single_selectors_and_replaces_whole_preference_lists() {
    use sweets_config::MonitorSelector;

    let configured = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "app", monitor = { make = "DEL" } })"#,
    )
    .expect("description opening selector is valid");
    let policy = configured
        .resolve_opening_policy(&ViewIdentity::xdg(
            Some("app".to_owned()),
            None,
            false,
            false,
        ))
        .expect("rule resolves");
    assert!(matches!(
        policy.monitors(),
        [MonitorSelector::Description(description)]
            if description.make() == Some("DEL")
    ));
    let configured = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "app", monitor = { "DP-3", "DP-4" } })
            sweets.window_rule({ app_id = "app", monitor = { { make = "DEL", serial = "B" }, "DP-1" } })
        "#,
    )
    .expect("ordered opening selectors are valid");
    let policy = configured
        .resolve_opening_policy(&ViewIdentity::xdg(
            Some("app".to_owned()),
            None,
            false,
            false,
        ))
        .expect("later rule resolves");
    assert!(matches!(
        policy.monitors(),
        [MonitorSelector::Description(description), MonitorSelector::Connector(connector)]
            if description.serial() == Some("B") && connector == "DP-1"
    ));

    for invalid in [
        "{}",
        r#"{ [2] = "DP-1" }"#,
        r#"{ make = "DEL", "DP-1" }"#,
        r#"{ "DP-1", "DP-1" }"#,
        r#"{ "1", "2", "3", "4", "5", "6", "7", "8", "9" }"#,
        r#"{ "DP-1" }, workspace = 2"#,
    ] {
        let lua = format!(r#"sweets.window_rule({{ app_id = "app", monitor = {invalid} }})"#);
        assert!(load_source(source(), lua.as_bytes()).is_err(), "{invalid}");
    }
}

#[test]
fn close_protection_is_bounded_and_later_zero_clears_an_earlier_rule() {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ backend = "xdg", close_protection_ms = 5000 })
            sweets.window_rule({ app_id = "ordinary", close_protection_ms = 0 })
        "#,
    )
    .expect("bounded durations and explicit zero are valid");
    let protected = ViewIdentity::xdg(Some("protected".to_owned()), None, false, false);
    let ordinary = ViewIdentity::xdg(Some("ordinary".to_owned()), None, false, false);
    assert_eq!(
        config
            .resolve_opening_policy(&protected)
            .expect("protected rule resolves")
            .close_protection_ms(),
        Some(5000)
    );
    assert_eq!(
        config
            .resolve_opening_policy(&ordinary)
            .expect("zero override resolves")
            .close_protection_ms(),
        Some(0)
    );

    for invalid in ["-1", "5001", "1.5", "true", "\"100\""] {
        let source_text =
            format!("sweets.window_rule({{ app_id = \"app\", close_protection_ms = {invalid} }})");
        assert!(
            load_source(source(), source_text.as_bytes()).is_err(),
            "invalid close protection was accepted: {invalid}"
        );
    }
    assert!(
        load_source(
            source(),
            br#"sweets.appearance_rule({ app_id = "app", close_protection_ms = 100 })"#
        )
        .is_err()
    );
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
    assert!(policy.monitors().is_empty());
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
    assert_eq!(
        policy
            .monitors()
            .first()
            .and_then(sweets_config::MonitorSelector::connector),
        Some("DP-1")
    );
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
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = { top_left = 1, top_right = 2, bottom_right = 3, bottom_left = 4, typo = 5 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = { 1, 2, 3, 4 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", corner_radius = { top_left = 1, top_right = 2, bottom_right = 3, bottom_left = 1025 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", min_size = { 800, 600 }, max_size = { 400, 600 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", min_size = { 0.6, 0.5 }, max_size = { 0.5, 0.5 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", min_size = { 0, 600 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", max_size = { 16385, 600 } })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "mpv", max_size = 600 })"#.to_owned(),
        r#"sweets.appearance_rule({ app_id = "mpv", min_size = { 800, 600 } })"#.to_owned(),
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

    // a pattern retains exactly the bytes a bare string does, so the aggregate
    // cap must still stop the same rule set written as patterns
    let excessive_patterns = (0..WINDOW_RULE_LIMIT)
        .map(|index| {
            format!(
                "sweets.window_rule({{ app_id = {{ prefix = {:?} }}, monitor = {:?} }})",
                format!("{index:03}{}", "a".repeat(253)),
                "m".repeat(256)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let error = load_source(source(), excessive_patterns.as_bytes())
        .expect_err("pattern matchers must be counted against the same aggregate cap");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);

    // an exclusion is a pattern like any other, so it must cost the same
    let excessive_exclusions = (0..WINDOW_RULE_LIMIT)
        .map(|index| {
            format!(
                "sweets.window_rule({{ app_id = {:?}, exclude = {{ title = {:?} }}, focus = true }})",
                format!("{index:03}"),
                "t".repeat(512)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let error = load_source(source(), excessive_exclusions.as_bytes())
        .expect_err("exclusion patterns must be counted against the same aggregate cap");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);

    let excessive_clauses = format!(
        "sweets.window_rule({{ app_id = \"app\", focus = true, exclude = {{ {} }} }})",
        (0..=WINDOW_RULE_EXCLUDE_LIMIT)
            .map(|index| format!("{{ title = \"t{index}\" }}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let error = load_source(source(), excessive_clauses.as_bytes())
        .expect_err("one rule's exclusion count must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    // the message must name the bound that failed, not the other one
    assert!(error.to_string().contains("exclusions exceed"), "{error}");
}

#[test]
fn an_exclusion_skips_a_rule_its_required_predicates_accepted()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({
                app_id = { suffix = "term" },
                exclude = { title = { contains = "mpv" } },
                blur = true,
            })
            sweets.window_rule({
                app_id = "chromium",
                exclude = { { dialog = true }, { title = "Save File" } },
                workspace = 2,
            })
            sweets.window_rule({
                app_id = "editor",
                -- the opening identity carries no X11 instance for an XDG view,
                -- so this exclusion can never fire
                exclude = { backend = "xwayland" },
                workspace = 3,
            })
        "#,
    )?;
    let rules = config.window_rules();

    let plain = ViewIdentity::xdg(
        Some("foot-term".to_owned()),
        Some("fish".to_owned()),
        false,
        false,
    );
    let player = ViewIdentity::xdg(
        Some("foot-term".to_owned()),
        Some("mpv video".to_owned()),
        false,
        false,
    );
    assert!(rules[0].matcher().matches(&plain));
    assert!(!rules[0].matcher().matches(&player));
    assert_eq!(rules[0].matcher().excluded_by(&player), Some(0));
    // a rule the required predicates never accepted was not excluded
    assert_eq!(
        rules[0].matcher().excluded_by(&ViewIdentity::xdg(
            Some("chromium".to_owned()),
            None,
            false,
            false
        )),
        None
    );

    let dialog = ViewIdentity::xdg(Some("chromium".to_owned()), None, true, true);
    let save = ViewIdentity::xdg(
        Some("chromium".to_owned()),
        Some("Save File".to_owned()),
        false,
        false,
    );
    assert_eq!(rules[1].matcher().excluded_by(&dialog), Some(0));
    assert_eq!(rules[1].matcher().excluded_by(&save), Some(1));
    assert!(rules[1].matcher().matches(&ViewIdentity::xdg(
        Some("chromium".to_owned()),
        Some("Downloads".to_owned()),
        false,
        false,
    )));

    let editor = ViewIdentity::xdg(Some("editor".to_owned()), None, false, false);
    assert!(rules[2].matcher().matches(&editor));
    assert_eq!(rules[2].matcher().excluded_by(&editor), None);
    Ok(())
}

#[test]
fn a_rule_may_declare_only_exclusions() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"sweets.window_rule({ exclude = { app_id = "mpv" }, blur = true })"#,
    )?;
    let matcher = config.window_rules()[0].matcher();

    assert!(matcher.require().app_id().is_none());
    assert_eq!(matcher.exclude().len(), 1);
    assert!(matcher.matches(&ViewIdentity::xdg(
        Some("foot".to_owned()),
        None,
        false,
        false
    )));
    assert!(!matcher.matches(&ViewIdentity::xdg(
        Some("mpv".to_owned()),
        None,
        false,
        false
    )));
    Ok(())
}

#[test]
fn at_startup_resolves_against_the_stamped_identity() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "chat", at_startup = true, workspace = 4 })
            sweets.window_rule({ app_id = "chat", at_startup = false, floating = true })
        "#,
    )?;
    let identity = ViewIdentity::xdg(Some("chat".to_owned()), None, false, false);

    let started = config
        .resolve_opening_policy(&identity.clone().with_at_startup(true))
        .unwrap_or_else(|error| panic!("rule should resolve: {error}"));
    assert_eq!(started.workspace(), Some(4));
    assert_eq!(started.floating(), None);

    // an identity that never had the flag stamped is not a startup window
    let later = config
        .resolve_opening_policy(&identity)
        .unwrap_or_else(|error| panic!("rule should resolve: {error}"));
    assert_eq!(later.workspace(), None);
    assert_eq!(later.floating(), Some(true));
    Ok(())
}

#[test]
fn malformed_exclusions_are_rejected() {
    for invalid in [
        r#"sweets.window_rule({ app_id = "a", exclude = {}, focus = true })"#,
        r#"sweets.window_rule({ app_id = "a", exclude = { {} }, focus = true })"#,
        r#"sweets.window_rule({ app_id = "a", exclude = { workspace = 2 }, focus = true })"#,
        r#"sweets.window_rule({ app_id = "a", exclude = { exclude = { title = "b" } }, focus = true })"#,
        r#"sweets.window_rule({ app_id = "a", exclude = { app_id = "b", { title = "c" } }, focus = true })"#,
        r#"sweets.window_rule({ app_id = "a", exclude = "b", focus = true })"#,
        r#"sweets.window_rule({ app_id = "a", at_startup = "yes", focus = true })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("malformed exclusion must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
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
    let sandbox = sweets_config::SandboxIdentity::new(
        Some(format!("{}é", "a".repeat(511))),
        Some("title".repeat(200)),
    );
    assert_eq!(sandbox.engine().map(str::len), Some(511));
    assert_eq!(sandbox.app_id().map(str::len), Some(512));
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

    // a later matching rule overlays an earlier one, exactly like every other
    // opening property
    assert_eq!(resolve("firefox", None), Some(OnActivate::Focus));
    assert_eq!(
        resolve("firefox", Some("Picture-in-Picture")),
        Some(OnActivate::SetUrgent)
    );
    assert_eq!(resolve("mpv", None), Some(OnActivate::Ignore));
    // an unmatched window keeps the serial-derived default
    assert_eq!(resolve("foot", None), None);
    Ok(())
}

/// `min_size`/`max_size` overlay like every other opening property, and a
/// mixed fraction/pixel pair is deliberately accepted: only the work area can
/// order those two, so the clamp resolves them at map time.
#[test]
fn rule_size_bounds_overlay_and_accept_a_mixed_pair() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "mpv", min_size = { 320, 240 }, max_size = { 0.5, 0.5 } })
            sweets.window_rule({ title = "Picture-in-Picture", max_size = { 480, 270 } })
        "#,
    )?;

    let resolve = |title: Option<&str>| {
        config
            .resolve_opening_policy(&ViewIdentity::xdg(
                Some("mpv".to_owned()),
                title.map(str::to_owned),
                false,
                false,
            ))
            .unwrap_or_else(|error| panic!("rule should resolve: {error}"))
    };

    let plain = resolve(None);
    let minimum = plain.min_size().expect("min_size resolves");
    assert_eq!(minimum.width().value(), 320.0);
    assert!(!minimum.width().is_fraction());
    let maximum = plain.max_size().expect("max_size resolves");
    assert_eq!(maximum.height().value(), 0.5);
    assert!(maximum.height().is_fraction());
    // a later rule replaces the maximum and leaves the earlier minimum alone
    let overlaid = resolve(Some("Picture-in-Picture"));
    assert_eq!(
        overlaid.max_size().map(|size| size.width().value()),
        Some(480.0)
    );
    assert_eq!(
        overlaid.min_size().map(|size| size.width().value()),
        Some(320.0)
    );
    // size bounds are not a floating request, so they must not float a window
    assert_eq!(plain.floating(), None);
    Ok(())
}

#[test]
fn a_bare_matcher_string_still_means_exact() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "firefox", title = "Downloads", opacity = 0.5 })"#,
    )?;
    let matcher = config.window_rules()[0].matcher();
    let app_id = matcher
        .require()
        .app_id()
        .unwrap_or_else(|| panic!("app_id predicate should be retained"));
    assert_eq!(app_id.predicate(), StringPredicate::Exact);
    assert_eq!(app_id.pattern(), "firefox");
    assert!(!app_id.ignore_case());
    assert_eq!(
        matcher.require().title().map(StringMatch::predicate),
        Some(StringPredicate::Exact)
    );

    assert!(matcher.matches(&ViewIdentity::xdg(
        Some("firefox".to_owned()),
        Some("Downloads".to_owned()),
        false,
        false,
    )));
    assert!(!matcher.matches(&ViewIdentity::xdg(
        Some("firefox".to_owned()),
        Some("Downloads (2)".to_owned()),
        false,
        false,
    )));
    Ok(())
}

#[test]
fn pattern_matchers_resolve_against_the_opening_identity() -> Result<(), sweets_config::ConfigError>
{
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = { prefix = "org.mozilla." }, opacity = 0.95 })
            sweets.window_rule({ title = { contains = "Picture-in-Picture" }, floating = true })
            sweets.window_rule({
                app_id = { suffix = ".Devtools", ignore_case = true },
                workspace = 3,
            })
        "#,
    )?;
    let rules = config.window_rules();
    assert_eq!(rules.len(), 3);

    let firefox = ViewIdentity::xdg(
        Some("org.mozilla.firefox".to_owned()),
        Some("Firefox - Picture-in-Picture".to_owned()),
        false,
        false,
    );
    assert!(rules[0].matcher().matches(&firefox));
    assert!(rules[1].matcher().matches(&firefox));
    assert!(!rules[2].matcher().matches(&firefox));

    assert!(rules[2].matcher().matches(&ViewIdentity::xdg(
        Some("com.example.DEVTOOLS".to_owned()),
        None,
        false,
        false,
    )));

    // a predicate over a field the identity does not carry never matches
    assert!(!rules[0].matcher().matches(&ViewIdentity::xdg(
        None,
        Some("Picture-in-Picture".to_owned()),
        false,
        false,
    )));
    Ok(())
}

#[test]
fn invalid_matcher_patterns_are_rejected() {
    for invalid in [
        r#"sweets.window_rule({ app_id = { prefix = "" }, focus = true })"#,
        r#"sweets.window_rule({ app_id = "", focus = true })"#,
        r#"sweets.window_rule({ app_id = { regex = "fire.*" }, focus = true })"#,
        r#"sweets.window_rule({ app_id = { prefix = "a", suffix = "b" }, focus = true })"#,
        r#"sweets.window_rule({ app_id = { ignore_case = true }, focus = true })"#,
        r#"sweets.window_rule({ app_id = { prefix = 4 }, focus = true })"#,
        r#"sweets.window_rule({ app_id = { prefix = "a", ignore_case = "yes" }, focus = true })"#,
        r#"sweets.window_rule({ app_id = 4, focus = true })"#,
        r#"sweets.window_rule({ title = { contains = "" }, focus = true })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid pattern must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}

#[test]
fn a_pin_rule_implies_floating_and_rejects_the_states_it_cannot_describe()
-> Result<(), sweets_config::ConfigError> {
    let identity = ViewIdentity::xdg(Some("mpv".to_owned()), None, false, false);
    let config = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "mpv", pin = true })"#,
    )?;
    let resolved = config
        .resolve_opening_policy(&identity)
        .expect("a pin alone resolves");
    assert_eq!(resolved.pinned(), Some(true));
    assert_eq!(resolved.floating(), Some(true));

    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "mpv", pin = true })
            sweets.window_rule({ app_id = "mpv", floating = false })
        "#,
    )?;
    let resolved = config
        .resolve_opening_policy(&identity)
        .expect("an overlaid pin and floating = false still resolve");
    assert_eq!(resolved.pinned(), Some(true));
    assert_eq!(resolved.floating(), Some(false));

    for invalid in [
        r#"sweets.window_rule({ app_id = "mpv", pin = true, floating = false })"#,
        r#"sweets.window_rule({ app_id = "mpv", pin = true, maximized = true })"#,
        r#"sweets.window_rule({ app_id = "mpv", pin = true, fullscreen = true })"#,
        r#"sweets.window_rule({ app_id = "mpv", pin = 1 })"#,
        r#"sweets.appearance_rule({ app_id = "mpv", pin = true })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid pin rule must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }

    // `pin = false` is an ordinary opening property and implies nothing
    let config = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "mpv", pin = false })"#,
    )?;
    let resolved = config
        .resolve_opening_policy(&identity)
        .expect("an unset pin resolves");
    assert_eq!(resolved.pinned(), Some(false));
    assert_eq!(resolved.floating(), None);
    Ok(())
}

/// both opt-outs overlay in declaration order, so a narrow rule can re-enable
/// what a broad one turned off. neither is an appearance property: they are
/// read once at admission from the retained opening decision
#[test]
fn opt_outs_are_overlaid_opening_properties() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "gcr-prompter", animation = false })
            sweets.window_rule({ app_id = "com.obsproject.Studio", shortcuts_inhibit = false })
            sweets.window_rule({ app_id = "gcr-prompter", title = "Unlock", animation = true })
            sweets.window_rule({ app_id = "player", focus_on_hover = false })
            sweets.window_rule({ app_id = "player", title = "Main", focus_on_hover = true })
        "#,
    )?;

    let resolve = |app_id: &str, title: Option<&str>| {
        let policy = config
            .resolve_opening_policy(&ViewIdentity::xdg(
                Some(app_id.to_owned()),
                title.map(str::to_owned),
                false,
                false,
            ))
            .unwrap_or_else(|error| panic!("rule should resolve: {error}"));
        (
            policy.animation(),
            policy.shortcuts_inhibit(),
            policy.focus_on_hover(),
        )
    };

    assert_eq!(resolve("gcr-prompter", None), (Some(false), None, None));
    assert_eq!(
        resolve("gcr-prompter", Some("Unlock")),
        (Some(true), None, None)
    );
    assert_eq!(
        resolve("com.obsproject.Studio", None),
        (None, Some(false), None)
    );
    assert_eq!(resolve("player", None), (None, None, Some(false)));
    assert_eq!(resolve("player", Some("Main")), (None, None, Some(true)));
    assert_eq!(resolve("foot", None), (None, None, None));
    Ok(())
}

#[test]
fn window_animation_styles_overlay_and_clear_per_family() -> Result<(), sweets_config::ConfigError>
{
    use sweets_config::{WindowAnimationFamily as Family, WindowAnimationType as Type};
    let config = load_source(
        source(),
        br#"
        sweets.curve("custom", { 0, 0, 1, 1 })
        sweets.window_rule({ app_id = "player", animation = {
            open = { type = "slide", direction = "down", duration = 333, curve = "custom" },
            close = { type = "zoom", scale = 0.6 }, minimize = false,
        } })
        sweets.window_rule({ app_id = "player", animation = { open = { distance = 77 } } })
        sweets.window_rule({ app_id = "player", title = "reset", animation = true })
    "#,
    )?;
    let global = config.animations().window_open();
    let policy = config
        .resolve_opening_policy(&ViewIdentity::xdg(
            Some("player".into()),
            None,
            false,
            false,
        ))
        .expect("valid rule");
    let (open, from_rule) = policy
        .animation_rule()
        .resolve(Family::Open, global)
        .expect("open style is enabled");
    assert!(from_rule);
    assert_eq!(open.effect(), Type::Slide);
    assert_eq!(open.duration().milliseconds(), 333);
    assert_eq!(open.distance().kind(), "fixed");
    assert!(
        policy
            .animation_rule()
            .resolve(Family::Minimize, config.animations().window_minimize())
            .is_none()
    );
    assert_eq!(
        policy
            .animation_rule()
            .resolve(Family::Close, config.animations().window_close())
            .expect("close style is enabled")
            .0
            .effect(),
        Type::Zoom
    );
    let reset = config
        .resolve_opening_policy(&ViewIdentity::xdg(
            Some("player".into()),
            Some("reset".into()),
            false,
            false,
        ))
        .expect("valid rule");
    assert_eq!(reset.animation(), Some(true));
    assert_eq!(
        reset.animation_rule().resolve(Family::Open, global),
        Some((global, false))
    );
    assert!(
        load_source(
            source(),
            br#"sweets.window_rule({ app_id = "x", animation = { open = { bogus = 1 } } })"#
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn client_state_request_policy_overlays_and_defaults_to_allowed()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = { prefix = "org.example." }, maximize_requests = false, minimize_requests = false })
            sweets.window_rule({ app_id = "org.example.Player", maximize_requests = true, fullscreen_requests = false })
        "#,
    )?;
    let resolve = |app_id: &str| {
        config
            .resolve_opening_policy(&ViewIdentity::xdg(
                Some(app_id.to_owned()),
                None,
                false,
                false,
            ))
            .unwrap_or_else(|error| panic!("rule should resolve: {error}"))
    };

    let player = resolve("org.example.Player");
    assert_eq!(player.maximize_requests(), Some(true));
    assert_eq!(player.minimize_requests(), Some(false));
    assert_eq!(player.fullscreen_requests(), Some(false));

    let unmatched = resolve("foot");
    assert_eq!(unmatched.maximize_requests(), None);
    assert_eq!(unmatched.minimize_requests(), None);
    assert_eq!(unmatched.fullscreen_requests(), None);
    Ok(())
}

/// each opt-out is an opening property in its own right, so a rule may carry
/// nothing else, and the appearance-only API must not accept either
#[test]
fn opt_outs_stand_alone_and_stay_out_of_the_appearance_api() {
    for source_text in [
        br#"sweets.window_rule({ app_id = "gcr-prompter", animation = false })"#.as_slice(),
        br#"sweets.window_rule({ app_id = "obs", shortcuts_inhibit = false })"#.as_slice(),
        br#"sweets.window_rule({ app_id = "player", focus_on_hover = false })"#.as_slice(),
        br#"sweets.window_rule({ app_id = "game", maximize_requests = false })"#.as_slice(),
        br#"sweets.window_rule({ app_id = "game", minimize_requests = false })"#.as_slice(),
        br#"sweets.window_rule({ app_id = "game", fullscreen_requests = false })"#.as_slice(),
    ] {
        load_source(source(), source_text).expect("an opt-out alone is a complete rule");
    }
    for rejected in [
        r#"sweets.appearance_rule({ app_id = "obs", animation = false })"#.to_owned(),
        r#"sweets.appearance_rule({ app_id = "obs", shortcuts_inhibit = false })"#.to_owned(),
        r#"sweets.appearance_rule({ app_id = "player", focus_on_hover = false })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "player", focus_on_hover = 0 })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "player", focus_on_hover = "false" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "obs", animation = "no" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "obs", shortcuts_inhibit = 0 })"#.to_owned(),
        r#"sweets.appearance_rule({ app_id = "game", maximize_requests = false })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "game", minimize_requests = "no" })"#.to_owned(),
        r#"sweets.window_rule({ app_id = "game", fullscreen_requests = 0 })"#.to_owned(),
    ] {
        let error = load_source(source(), rejected.as_bytes())
            .expect_err("invalid or misplaced opt-out must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{rejected}");
    }
}

#[test]
fn anchored_offsets_and_pointer_are_validated() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(source(), br#"
        sweets.window_rule({ app_id = "offset", position = { anchor = "bottom-right", x = 0, y = 0.25 } })
        sweets.window_rule({ app_id = "pointer", position = "pointer" })
    "#)?;
    let offset = config
        .resolve_opening_policy(&ViewIdentity::xdg(
            Some("offset".to_owned()),
            None,
            false,
            false,
        ))
        .expect("offset opening rule should resolve");
    let Some(RulePosition::AnchoredOffset(WindowAnchor::BottomRight, x, y)) = offset.position()
    else {
        panic!("anchored offset expected")
    };
    assert_eq!(x.value(), 0.0);
    assert_eq!(y.value(), 0.25);
    let pointer = config
        .resolve_opening_policy(&ViewIdentity::xdg(
            Some("pointer".to_owned()),
            None,
            false,
            false,
        ))
        .expect("pointer opening rule should resolve");
    assert_eq!(pointer.position(), Some(RulePosition::Pointer));
    for invalid in [
        r#"sweets.window_rule({ app_id = "bad", position = { anchor = "left", x = -1, y = 3 } })"#,
        r#"sweets.window_rule({ app_id = "bad", position = { anchor = "left", x = 1 } })"#,
        r#"sweets.window_rule({ app_id = "bad", position = { anchor = "left", x = 1, y = 2, z = 3 } })"#,
        r#"sweets.window_rule({ app_id = "bad", position = { 1, 2, anchor = "left" } })"#,
    ] {
        assert!(
            load_source(source(), invalid.as_bytes()).is_err(),
            "{invalid}"
        );
    }
    Ok(())
}

#[test]
fn later_group_rule_overrides_refusal_without_changing_placement() {
    use sweets_config::WindowGroupRule;

    let config = sweets_config::load_source(
        std::path::Path::new("/test/group.lua"),
        br#"
        sweets.window_rule({ backend = "xdg", group = false })
        sweets.window_rule({ app_id = "join", group = true })
        sweets.window_rule({ app_id = "placed", workspace = 2, group = "new" })
    "#,
    )
    .expect("group rules");
    for (app, group, workspace) in [
        ("ordinary", WindowGroupRule::Never, None),
        ("join", WindowGroupRule::Join, None),
        ("placed", WindowGroupRule::New, Some(2)),
    ] {
        let policy = config
            .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
                Some(app.into()),
                None,
                false,
                false,
            ))
            .expect("resolved");
        assert_eq!(policy.group(), Some(group));
        assert_eq!(policy.workspace(), workspace);
    }
    assert!(load_source(source(), br#"sweets.window_rule({ group = "join" })"#).is_err());
}

#[test]
fn sandbox_rules_match_launcher_identity_and_exclude_without_trusting_app_id() {
    let config = load_source(
        source(),
        br#"
        sweets.window_rule({ sandbox_engine = { prefix = "ORG.", ignore_case = true },
            sandbox_app_id = { suffix = ".Editor" },
            exclude = { sandbox_app_id = { contains = "Blocked" } }, floating = true })
    "#,
    )
    .expect("sandbox matchers are valid");
    let sandbox = |app: &str| {
        sweets_config::SandboxIdentity::new(
            Some("org.sweets.Test".to_owned()),
            Some(app.to_owned()),
        )
    };
    let native = ViewIdentity::xdg(Some("org.sweets.Editor".to_owned()), None, false, false);
    let matches = |identity: &ViewIdentity| {
        config
            .resolve_opening_policy(identity)
            .expect("sandbox rule resolves")
            .floating()
    };
    assert_eq!(matches(&native), None);
    assert_eq!(
        matches(&native.clone().with_sandbox(sandbox("org.sweets.Editor"))),
        Some(true)
    );
    assert_eq!(
        matches(&native.with_sandbox(sandbox("org.sweets.Blocked.Editor"))),
        None
    );
    let x11 = ViewIdentity::xwayland(
        Some("org.sweets.Editor".to_owned()),
        None,
        None,
        false,
        false,
    )
    .with_sandbox(sandbox("org.sweets.Editor"));
    assert_eq!(matches(&x11), None);
    assert_eq!(x11.sandbox().engine(), None);
}

#[test]
fn x11_instances_distinguish_shared_classes_and_fail_closed_when_absent() {
    let config = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "Terminal",
            instance = { prefix = "SCRATCH", ignore_case = true },
            exclude = { instance = { suffix = "-private" } }, floating = true })"#,
    )
    .expect("instance matcher");
    let matcher = config.window_rules()[0].matcher();
    let identity = |instance| {
        ViewIdentity::xwayland(
            Some("Terminal".into()),
            instance,
            Some("shared title".into()),
            false,
            false,
        )
    };
    assert!(matcher.matches(&identity(Some("scratch-main".into()))));
    assert!(!matcher.matches(&identity(Some("normal".into()))));
    assert_eq!(
        matcher.excluded_by(&identity(Some("scratch-private".into()))),
        Some(0)
    );
    assert!(!matcher.matches(&identity(None)));
    assert!(!matcher.matches(&identity(Some(String::new()))));
    assert!(!matcher.matches(&ViewIdentity::xdg(
        Some("Terminal".into()),
        Some("scratch-main".into()),
        false,
        false,
    )));
    let sandbox = sweets_config::SandboxIdentity::default();
    assert!(!matcher.matches_metadata(
        ViewBackend::Xdg,
        Some("Terminal"),
        Some("scratch-main"),
        None,
        &sandbox,
    ));
    assert!(matcher.matches_metadata(
        ViewBackend::XWayland,
        Some("Terminal"),
        Some("scratch-live"),
        None,
        &sandbox,
    ));
}

#[test]
fn identity_matchers_reject_invalid_values_and_count_all_retained_bytes() {
    for field in ["sandbox_engine", "sandbox_app_id", "instance"] {
        for value in ["''", "true", "7", "{prefix=''}", "{exact='ok',typo=true}"] {
            let text = format!("sweets.window_rule({{ {field} = {value}, floating = true }})");
            let error = load_source(source(), text.as_bytes()).expect_err(&text);
            assert!(error.to_string().contains(field), "{error}");
        }
        for excluded in [false, true] {
            let matcher = format!("{field} = {{ prefix = {:?} }}", "x".repeat(256));
            let matcher = if excluded {
                format!("exclude = {{ {matcher} }}")
            } else {
                matcher
            };
            let text =
                format!("sweets.window_rule({{ app_id = 'x', {matcher}, floating = true }})\n")
                    .repeat(WINDOW_RULE_LIMIT);
            let error =
                load_source(source(), text.as_bytes()).expect_err("matcher bytes must be bounded");
            assert!(error.to_string().contains("aggregate"), "{error}");
        }
    }
}
