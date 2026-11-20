use std::path::Path;

use sweets_config::{
    BlurMode, BorderState, BorderWidthOverride, ConfigErrorKind, DimState, IdleInhibitMode,
    IdleInhibitState, ModalParentFocus, OpacityState, ViewAppearance, ViewDim, ViewIdentity,
    ViewOpacity, WINDOW_RULE_AGGREGATE_BYTES, WINDOW_RULE_LIMIT, load_source,
};

fn source() -> &'static Path {
    Path::new("/test/appearance.lua")
}

#[test]
fn modal_parent_accepts_only_bounded_dim_and_known_focus_policy()
-> Result<(), sweets_config::ConfigError> {
    let configured = load_source(
        source(),
        br##"sweets.window({ modal_parent = { dim = "#00000066", focus = "dialog" } })"##,
    )?;
    assert_eq!(
        configured.window().modal_parent().focus(),
        ModalParentFocus::Dialog
    );
    assert_eq!(
        configured.window().modal_parent().dim().alpha(),
        102.0 / 255.0
    );
    assert_eq!(
        sweets_config::WindowConfig::default()
            .modal_parent()
            .focus(),
        ModalParentFocus::Parent
    );
    for invalid in [
        r#"sweets.window({ modal_parent = { focus = "trap" } })"#,
        r#"sweets.window({ modal_parent = { dim = 2 } })"#,
        r#"sweets.window({ modal_parent = { unknown = true } })"#,
    ] {
        assert!(
            load_source(source(), invalid.as_bytes()).is_err(),
            "accepted {invalid}"
        );
    }
    Ok(())
}

#[test]
fn window_rule_appearance_matches_immutable_identity_and_overlays_in_order()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ backend = "xdg", app_id = "foot", opacity = 0.8, blur = true })
            sweets.window_rule({ app_id = "foot", dialog = false, opacity = 0.65, blur_mode = "scene" })
            sweets.window_rule({ backend = "xwayland", app_id = "XTerm", opacity = 0.4 })
        "#,
    )?;

    assert_eq!(config.window_rules().len(), 3);
    let foot = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    assert_eq!(
        config.resolve_view_appearance(&foot).opacity(),
        ViewOpacity::new(0.65).expect("test opacity is valid")
    );
    assert_eq!(config.resolve_view_appearance(&foot).blur(), Some(true));
    assert_eq!(
        config.resolve_view_appearance(&foot).blur_mode(),
        Some(BlurMode::Scene)
    );
    let dialog = ViewIdentity::xdg(Some("foot".to_owned()), None, true, false);
    assert_eq!(
        config.resolve_view_appearance(&dialog).opacity(),
        ViewOpacity::new(0.8).expect("test opacity is valid")
    );
    let xterm = ViewIdentity::xwayland(
        Some("XTerm".to_owned()),
        Some("xterm".to_owned()),
        None,
        false,
        false,
    );
    assert_eq!(
        config.resolve_view_appearance(&xterm).opacity(),
        ViewOpacity::new(0.4).expect("test opacity is valid")
    );
    let unmatched = ViewIdentity::xdg(Some("org.example.App".to_owned()), None, false, false);
    assert_eq!(
        config.resolve_view_appearance(&unmatched),
        ViewAppearance::default()
    );
    Ok(())
}

#[test]
fn window_opacity_layers_states_from_the_global_through_the_rules()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window({ opacity = { focused = 0.95, unfocused = 0.7, fullscreen = 0.85 } })
            sweets.window_rule({ app_id = "foot", opacity = 0.5 })
            sweets.window_rule({ app_id = "mpv", opacity = { unfocused = 1.0 } })
        "#,
    )?;

    let opacity = |value| ViewOpacity::new(value).expect("test opacity is valid");

    // nothing matches: the global pair is what every window starts from
    let other = ViewIdentity::xdg(Some("org.example.App".to_owned()), None, false, false);
    let other = config.resolve_view_appearance(&other);
    assert_eq!(other.opacity(), opacity(0.95));
    assert_eq!(other.unfocused_opacity(), opacity(0.7));
    assert_eq!(
        other.opacity_for(OpacityState::new(false, true, true)),
        opacity(0.85)
    );

    // a scalar replaces every inherited state
    let foot = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    let foot = config.resolve_view_appearance(&foot);
    assert_eq!(foot.opacity(), opacity(0.5));
    assert_eq!(foot.unfocused_opacity(), opacity(0.5));
    assert_eq!(foot.opacity_for(OpacityState::FOCUSED), opacity(0.5));
    assert_eq!(foot.opacity_for(OpacityState::UNFOCUSED), opacity(0.5));
    assert_eq!(
        foot.opacity_for(OpacityState::new(true, false, true)),
        opacity(0.5)
    );

    // one named field overlays alone and leaves the other inherited
    let mpv = ViewIdentity::xdg(Some("mpv".to_owned()), None, false, false);
    let mpv = config.resolve_view_appearance(&mpv);
    assert_eq!(mpv.opacity(), opacity(0.95));
    assert_eq!(mpv.unfocused_opacity(), ViewOpacity::OPAQUE);
    assert_eq!(mpv.fullscreen_opacity(), Some(opacity(0.85)));
    Ok(())
}

/// a table naming neither state contributes nothing, which would leave a rule
/// claiming an appearance property it does not have
#[test]
fn an_opacity_table_must_name_a_state() {
    for source_text in [
        b"sweets.window({ opacity = {} })".as_slice(),
        b"sweets.window_rule({ app_id = \"foot\", opacity = {} })".as_slice(),
        b"sweets.window({ opacity = { focussed = 0.5 } })".as_slice(),
        b"sweets.window({ opacity = { focused = 1.5 } })".as_slice(),
        b"sweets.window({ opacity = { draged = 0.5 } })".as_slice(),
        b"sweets.window({ opacity = { dragged = -0.1 } })".as_slice(),
        b"sweets.window({ opacity = { fullscreen = 0/0 } })".as_slice(),
        b"sweets.window_rule({ app_id = \"foot\", opacity = { fullscreen = 1.1 } })".as_slice(),
        b"sweets.window({ opacity = { fullscreen = true } })".as_slice(),
    ] {
        let error = load_source(source(), source_text)
            .expect_err("an opacity table that names no valid state must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{error}");
    }
}

#[test]
fn dragged_opacity_falls_back_to_the_focus_state_until_a_layer_names_it()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window({ opacity = { focused = 0.95, unfocused = 0.7 } })
            sweets.window_rule({ app_id = "foot", opacity = { dragged = 0.5 } })
            sweets.window_rule({ app_id = "foot", opacity = { fullscreen = 0.9 } })
            sweets.window_rule({ app_id = "mpv", opacity = 1.0 })
        "#,
    )?;

    let opacity = |value| ViewOpacity::new(value).expect("test opacity is valid");
    let dragged = |focused| OpacityState::new(focused, true, false);

    // nothing names a dragged opacity, so each focus state keeps its own
    let other = ViewIdentity::xdg(Some("org.example.App".to_owned()), None, false, false);
    let other = config.resolve_view_appearance(&other);
    assert_eq!(other.dragged_opacity(), None);
    assert_eq!(other.fullscreen_opacity(), None);
    assert_eq!(
        other.opacity_for(OpacityState::new(false, false, true)),
        opacity(0.7)
    );
    assert_eq!(other.opacity_for(dragged(true)), opacity(0.95));
    assert_eq!(other.opacity_for(dragged(false)), opacity(0.7));

    // one named dragged value overlays alone and applies in both focus states
    let foot = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    let foot = config.resolve_view_appearance(&foot);
    assert_eq!(foot.opacity_for(OpacityState::FOCUSED), opacity(0.95));
    assert_eq!(foot.opacity_for(dragged(true)), opacity(0.5));
    assert_eq!(foot.opacity_for(dragged(false)), opacity(0.5));
    assert_eq!(
        foot.opacity_for(OpacityState::new(false, true, true)),
        opacity(0.9)
    );

    // a scalar replaces every state
    let mpv = ViewIdentity::xdg(Some("mpv".to_owned()), None, false, false);
    let mpv = config.resolve_view_appearance(&mpv);
    assert_eq!(mpv.dragged_opacity(), Some(ViewOpacity::OPAQUE));
    assert_eq!(mpv.opacity_for(dragged(true)), ViewOpacity::OPAQUE);
    Ok(())
}

#[test]
fn one_window_rule_can_contribute_opening_and_live_properties()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({
                app_id = "foot",
                workspace = 3,
                opacity = 0.75,
                blur = true,
            })
        "#,
    )?;
    let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);

    assert_eq!(config.window_rules().len(), 1);
    assert_eq!(
        config
            .resolve_opening_policy(&identity)
            .expect("mixed rule opening policy resolves")
            .workspace(),
        Some(3)
    );
    assert_eq!(
        config.resolve_view_appearance(&identity).opacity(),
        ViewOpacity::new(0.75).expect("test opacity is valid")
    );
    assert_eq!(config.resolve_view_appearance(&identity).blur(), Some(true));
    Ok(())
}

#[test]
fn window_rule_appearance_rejects_invalid_shapes_and_values() {
    for invalid in [
        r#"sweets.window_rule({ opacity = 0.5 })"#,
        r#"sweets.window_rule({ app_id = "foot" })"#,
        r#"sweets.window_rule({ app_id = "foot", opacity = -0.01 })"#,
        r#"sweets.window_rule({ app_id = "foot", opacity = 1.01 })"#,
        r#"sweets.window_rule({ app_id = "foot", opacity = 0/0 })"#,
        r#"sweets.window_rule({ app_id = "foot", opacity = "dim" })"#,
        r#"sweets.window_rule({ app_id = "foot", blur_mode = "fast" })"#,
        r#"sweets.window_rule({ app_id = "foot", border = {} })"#,
        r##"sweets.window_rule({ app_id = "foot", border = "#c27aff" })"##,
        r##"sweets.window_rule({ app_id = "foot", border = { colour = "#c27aff" } })"##,
        r#"sweets.window_rule({ app_id = "foot", border = { width = -1 } })"#,
        r#"sweets.window_rule({ app_id = "foot", border = { width = 65 } })"#,
        r##"sweets.window_rule({ app_id = "foot", border = { focused = "c27aff" } })"##,
        r##"sweets.window_rule({ app_id = "foot", border = { focused = { "#1", angle = 360 } } })"##,
        r#"sweets.window_rule({}, {})"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid window rule must reject the complete candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}

/// the rule's paint wins for the state it names, its width for every state,
/// and `border = true` gives an earlier `false` its width back
#[test]
fn window_rule_border_overlays_field_by_field() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br##"
            sweets.window_rule({ app_id = "foot", border = false })
            sweets.window_rule({ app_id = "foot", border = { focused = "#00ff00" } })
            sweets.window_rule({ title = "keep", border = true })
            sweets.window_rule({ app_id = "mpv", border = { width = 6, unfocused = { "#112233", "#445566", angle = 45 } } })
        "##,
    )?;

    let foot = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    let border = config.resolve_view_appearance(&foot).border();
    assert_eq!(border.fixed_width(), Some(0));
    assert_eq!(
        border
            .paint_for(BorderState::Focused)
            .map(|paint| paint.stops()[0].as_f32()),
        Some([0.0, 1.0, 0.0, 1.0])
    );
    // a rule naming one state leaves the others inherited
    assert_eq!(border.paint_for(BorderState::Unfocused), None);
    assert_eq!(border.paint_for(BorderState::Urgent), None);

    let kept = ViewIdentity::xdg(
        Some("foot".to_owned()),
        Some("keep".to_owned()),
        false,
        false,
    );
    let border = config.resolve_view_appearance(&kept).border();
    assert_eq!(border.width(), Some(BorderWidthOverride::Inherit));
    assert_eq!(border.fixed_width(), None);

    let mpv = ViewIdentity::xdg(Some("mpv".to_owned()), None, false, false);
    let border = config.resolve_view_appearance(&mpv).border();
    assert_eq!(border.fixed_width(), Some(6));
    let unfocused = border
        .unfocused()
        .expect("the rule names an unfocused paint");
    assert_eq!(unfocused.stops().len(), 2);
    assert_eq!(unfocused.angle(), 45);
    assert_eq!(border.focused(), None);

    // a window no rule names keeps the global policy
    let other = ViewIdentity::xdg(Some("other".to_owned()), None, false, false);
    let border = config.resolve_view_appearance(&other).border();
    assert_eq!(border.width(), None);
    assert_eq!(border.paint_for(BorderState::Focused), None);
    Ok(())
}

#[test]
fn appearance_only_window_rules_share_the_window_rule_count_bound() {
    let mut source_text = String::new();
    for index in 0..WINDOW_RULE_LIMIT {
        source_text.push_str(&format!(
            "sweets.window_rule({{ title = \"window-{index}\", opacity = 0.5 }})\n"
        ));
    }
    let config = load_source(source(), source_text.as_bytes())
        .expect("the exact appearance-rule limit should load");
    assert_eq!(config.window_rules().len(), WINDOW_RULE_LIMIT);

    source_text.push_str("sweets.window_rule({ title = \"one-too-many\", opacity = 0.5 })\n");
    let error = load_source(source(), source_text.as_bytes())
        .expect_err("appearance rule count must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn appearance_only_window_rules_share_the_window_rule_storage_bound() {
    let value = "a".repeat(256);
    let bytes_per_rule = value.len() * 2;
    let count = WINDOW_RULE_AGGREGATE_BYTES / bytes_per_rule + 1;
    assert!(count < WINDOW_RULE_LIMIT);
    let source_text = (0..count)
        .map(|_| {
            format!(
                "sweets.window_rule({{ app_id = \"{value}\", title = \"{value}\", opacity = 0.5 }})"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let error = load_source(source(), source_text.as_bytes())
        .expect_err("appearance matcher storage must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    assert!(error.to_string().contains("window rules exceed"));
}

#[test]
fn idle_inhibit_modes_resolve_against_live_state() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "always", idle_inhibit = "always" })
            sweets.window_rule({ app_id = "focus", idle_inhibit = "focus" })
            sweets.window_rule({ app_id = "film", idle_inhibit = "fullscreen" })
        "#,
    )?;
    let mode = |app_id: &str| {
        config
            .resolve_view_appearance(&ViewIdentity::xdg(
                Some(app_id.to_owned()),
                None,
                false,
                false,
            ))
            .idle_inhibit()
    };

    // drawn, unfocused, not fullscreen.
    let drawn = IdleInhibitState::new(true, false, false);
    assert!(mode("always").satisfied(drawn));
    assert!(!mode("focus").satisfied(drawn));
    assert!(!mode("film").satisfied(drawn));

    let focused = IdleInhibitState::new(true, true, false);
    assert!(mode("focus").satisfied(focused));
    assert!(!mode("film").satisfied(focused));

    let fullscreen = IdleInhibitState::new(true, false, true);
    assert!(mode("film").satisfied(fullscreen));
    assert!(mode("always").satisfied(fullscreen));

    // minimized, on a hidden workspace, or occluded: nothing is drawn, so no
    // mode contributes, whatever the other two facts say
    let hidden = IdleInhibitState::new(false, true, true);
    assert!(!mode("always").satisfied(hidden));
    assert!(!mode("focus").satisfied(hidden));
    assert!(!mode("film").satisfied(hidden));

    // an unmatched window resolves the default and never contributes
    assert_eq!(mode("other"), IdleInhibitMode::None);
    assert!(!mode("other").satisfied(fullscreen));
    Ok(())
}

#[test]
fn a_later_idle_inhibit_rule_overrides_an_earlier_one() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ backend = "xdg", idle_inhibit = "always" })
            sweets.window_rule({ app_id = "chat", idle_inhibit = "none" })
        "#,
    )?;
    let resolve = |app_id: &str| {
        config.resolve_view_appearance(&ViewIdentity::xdg(
            Some(app_id.to_owned()),
            None,
            false,
            false,
        ))
    };
    let drawn = IdleInhibitState::new(true, true, true);

    assert!(resolve("mpv").idle_inhibit().satisfied(drawn));
    assert_eq!(resolve("chat").idle_inhibit(), IdleInhibitMode::None);
    assert!(!resolve("chat").idle_inhibit().satisfied(drawn));
    Ok(())
}

#[test]
fn an_idle_inhibit_change_alone_is_not_a_visual_change() -> Result<(), sweets_config::ConfigError> {
    let identity = ViewIdentity::xdg(Some("mpv".to_owned()), None, false, false);
    let before = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "mpv", opacity = 0.9, idle_inhibit = "always" })"#,
    )?
    .resolve_view_appearance(&identity);
    let after = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "mpv", opacity = 0.9 })"#,
    )?
    .resolve_view_appearance(&identity);
    let restyled = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "mpv", opacity = 0.5, idle_inhibit = "always" })"#,
    )?
    .resolve_view_appearance(&identity);

    assert_ne!(before, after, "the reload must be adopted");
    assert!(
        before.draws_identically(after),
        "removing the rule must not invalidate captures or schedule a redraw"
    );
    assert!(!before.draws_identically(restyled));
    Ok(())
}

#[test]
fn render_unfocused_overrides_and_is_not_a_visual_change() -> Result<(), sweets_config::ConfigError>
{
    let identity = ViewIdentity::xdg(Some("obs".to_owned()), None, false, false);
    let resolve = |source_text: &[u8]| {
        load_source(source(), source_text).map(|config| config.resolve_view_appearance(&identity))
    };

    let paced = resolve(br#"sweets.window_rule({ app_id = "obs", render_unfocused = true })"#)?;
    assert!(paced.render_unfocused());

    // a later rule overrides an earlier one, so a narrow rule can opt one
    // window back out of a broad opt-in
    let overridden = resolve(
        br#"
            sweets.window_rule({ backend = "xdg", render_unfocused = true })
            sweets.window_rule({ app_id = "obs", render_unfocused = false })
        "#,
    )?;
    assert!(!overridden.render_unfocused());

    // an unmatched window resolves the default, which never paces anything
    assert!(
        !resolve(br#"sweets.window_rule({ app_id = "other", render_unfocused = true })"#)?
            .render_unfocused()
    );

    let before = resolve(
        br#"sweets.window_rule({ app_id = "obs", opacity = 0.9, render_unfocused = true })"#,
    )?;
    let after = resolve(br#"sweets.window_rule({ app_id = "obs", opacity = 0.9 })"#)?;
    assert_ne!(before, after, "the reload must be adopted");
    assert!(
        before.draws_identically(after),
        "a pacing change must not invalidate captures or schedule a redraw"
    );
    Ok(())
}

#[test]
fn a_border_only_rule_is_an_appearance_rule() -> Result<(), sweets_config::ConfigError> {
    for text in [
        br#"sweets.window_rule({ app_id = "a", border = false })"#.as_slice(),
        br#"sweets.appearance_rule({ app_id = "a", border = true })"#.as_slice(),
    ] {
        assert_eq!(load_source(source(), text)?.window_rules().len(), 1);
    }
    Ok(())
}

#[test]
fn a_border_rule_is_a_visual_change() -> Result<(), sweets_config::ConfigError> {
    let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    let resolve = |source_text: &[u8]| {
        load_source(source(), source_text).map(|config| config.resolve_view_appearance(&identity))
    };

    let before =
        resolve(br##"sweets.window_rule({ app_id = "foot", border = { focused = "#00ff00" } })"##)?;
    let after =
        resolve(br##"sweets.window_rule({ app_id = "foot", border = { focused = "#0000ff" } })"##)?;
    assert!(!before.draws_identically(after));

    let narrower =
        resolve(br##"sweets.window_rule({ app_id = "foot", border = { width = 1 } })"##)?;
    assert!(!before.draws_identically(narrower));
    Ok(())
}

#[test]
fn render_unfocused_rejects_a_non_boolean() {
    let error = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "obs", render_unfocused = "yes" })"#,
    )
    .expect_err("render_unfocused must be a boolean");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn idle_inhibit_rejects_an_unknown_mode() {
    let error = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "mpv", idle_inhibit = "sometimes" })"#,
    )
    .expect_err("an unknown idle_inhibit mode must be rejected");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn dim_inactive_resolves_from_focus_and_is_overridden_by_a_rule()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.window({ dim_inactive = 0.2 })
            sweets.window_rule({ app_id = "mpv", dim_inactive = 0.0 })
            sweets.window_rule({ app_id = "foot", dim_inactive = 0.45 })
        "#,
    )?;

    let dim = |value| ViewDim::new(value).expect("test dim is valid");
    let resolved = |app_id: &str| {
        config.resolve_view_appearance(&ViewIdentity::xdg(
            Some(app_id.to_owned()),
            None,
            false,
            false,
        ))
    };

    // the global value reaches a window no rule names
    let other = resolved("org.example.App");
    assert_eq!(other.dim_inactive(), dim(0.2));
    assert_eq!(other.dim_for(DimState::new(false, false)), dim(0.2));

    // a focused window is never dimmed, whatever it configured
    assert_eq!(
        other.dim_for(DimState::new(true, false)),
        ViewDim::NONE,
        "a focused window resolves no dim"
    );

    // neither is a fullscreen one: it is presented alone on its output, so
    // darkening it has nothing left beside it to contrast against
    assert_eq!(
        other.dim_for(DimState::new(false, true)),
        ViewDim::NONE,
        "a fullscreen window resolves no dim"
    );

    // a rule overlays the global value in both directions
    assert_eq!(
        resolved("foot").dim_for(DimState::new(false, false)),
        dim(0.45)
    );
    let mpv = resolved("mpv");
    assert_eq!(mpv.dim_inactive(), ViewDim::NONE);
    assert!(
        mpv.dim_for(DimState::new(false, false)).is_none(),
        "an explicit 0.0 must produce no render term rather than a transparent one"
    );
    Ok(())
}

#[test]
fn dim_inactive_accepts_colours_and_false_clears_an_earlier_rule()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br##"
            sweets.window({ dim_inactive = "#80402080" })
            sweets.window_rule({ app_id = "foot", dim_inactive = false })
            sweets.window_rule({ app_id = "mpv", dim_inactive = "#10203040" })
        "##,
    )?;
    let resolved = |app_id: &str| {
        config.resolve_view_appearance(&ViewIdentity::xdg(
            Some(app_id.to_owned()),
            None,
            false,
            false,
        ))
    };

    assert_eq!(
        resolved("other")
            .dim_inactive()
            .color()
            .map(|color| color.channels()),
        Some([0x80, 0x40, 0x20, 0x80])
    );
    assert_eq!(resolved("foot").dim_inactive(), ViewDim::NONE);
    assert_eq!(
        resolved("mpv")
            .dim_inactive()
            .color()
            .map(|color| color.channels()),
        Some([0x10, 0x20, 0x30, 0x40])
    );
    assert_eq!(
        load_source(source(), b"sweets.window({ dim_inactive = false })")?
            .window()
            .dim_inactive(),
        ViewDim::NONE
    );
    Ok(())
}

/// a dim is a live appearance property, so a reload that changes only it must
/// still be seen as a visual change and reach the held presentation
#[test]
fn a_dim_change_alone_is_a_visual_change() -> Result<(), sweets_config::ConfigError> {
    let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    let before = load_source(source(), b"sweets.window({ dim_inactive = 0.1 })")?
        .resolve_view_appearance(&identity);
    let after = load_source(source(), b"sweets.window({ dim_inactive = 0.3 })")?
        .resolve_view_appearance(&identity);

    assert_ne!(before, after);
    assert!(!before.draws_identically(after));
    Ok(())
}

/// the one realistic mistake here is a later false failing to clear an
/// earlier colour, which leaves a narrow rule unable to opt a window out
#[test]
fn dim_around_overlays_in_order_for_both_rule_kinds() -> Result<(), sweets_config::ConfigError> {
    use sweets_config::{LayerIdentity, LayerKind};

    let config = load_source(
        source(),
        br##"
            sweets.window_rule({ dialog = true, dim_around = "#00000099" })
            sweets.window_rule({ app_id = "quiet", dim_around = false })
            sweets.layer_rule({ layer = "overlay", dim_around = "#10203040" })
            sweets.layer_rule({ namespace = "osd", dim_around = false })
        "##,
    )?;
    let window = |app_id: &str| {
        config
            .resolve_view_appearance(&ViewIdentity::xdg(
                Some(app_id.to_owned()),
                None,
                true,
                false,
            ))
            .dim_around()
            .color()
            .map(|color| color.channels())
    };
    let layer = |namespace: &str| {
        config
            .resolve_layer_appearance(&LayerIdentity::new(
                namespace.to_owned(),
                LayerKind::Overlay,
            ))
            .dim_around()
            .color()
            .map(|color| color.channels())
    };

    assert_eq!(window("prompt"), Some([0, 0, 0, 0x99]));
    assert_eq!(window("quiet"), None);
    assert_eq!(layer("fuzzel"), Some([0x10, 0x20, 0x30, 0x40]));
    assert_eq!(layer("osd"), None);

    let identity = ViewIdentity::xdg(Some("prompt".to_owned()), None, true, false);
    let plain = load_source(source(), b"")?.resolve_view_appearance(&identity);
    assert!(
        !plain.draws_identically(config.resolve_view_appearance(&identity)),
        "a dimmer is visual, so a reload that adds one must redraw"
    );

    for source_text in [
        br#"sweets.window_rule({ app_id = "a", dim_around = true })"#.as_slice(),
        br#"sweets.window_rule({ app_id = "a", dim_around = 0.5 })"#.as_slice(),
        br#"sweets.window_rule({ app_id = "a", dim_around = "black" })"#.as_slice(),
        br##"sweets.layer_rule({ namespace = "a", dim_around = "#0000" })"##.as_slice(),
        // a window-wide default would dim the output behind every window
        br##"sweets.window({ dim_around = "#00000080" })"##.as_slice(),
    ] {
        let error = load_source(source(), source_text)
            .expect_err("a malformed or misplaced dimmer must reject the candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{error}");
    }
    Ok(())
}

#[test]
fn dim_inactive_rejects_values_outside_its_range() {
    for source_text in [
        b"sweets.window({ dim_inactive = -0.01 })".as_slice(),
        b"sweets.window({ dim_inactive = 1.01 })".as_slice(),
        b"sweets.window({ dim_inactive = 0/0 })".as_slice(),
        b"sweets.window({ dim_inactive = \"half\" })".as_slice(),
        b"sweets.window({ dim_inactive = true })".as_slice(),
        br##"sweets.window({ dim_inactive = "#12345" })"##.as_slice(),
        b"sweets.window({ dim_inactive = {} })".as_slice(),
        b"sweets.window_rule({ app_id = \"foot\", dim_inactive = 2 })".as_slice(),
        // a layer surface has no focus state to resolve a dim from
        b"sweets.layer_rule({ namespace = \"bar\", dim_inactive = 0.2 })".as_slice(),
    ] {
        let error = load_source(source(), source_text)
            .expect_err("an out-of-range or misplaced dim must reject the candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{error}");
    }
}

#[test]
fn block_out_replaces_a_window_in_exactly_the_capture_kinds_it_names() {
    use sweets_config::{BlockOutFrom, CaptureKind};

    assert!(!BlockOutFrom::None.blocks(CaptureKind::Stream));
    assert!(!BlockOutFrom::None.blocks(CaptureKind::OneShot));

    assert!(BlockOutFrom::Screencast.blocks(CaptureKind::Stream));
    assert!(!BlockOutFrom::Screencast.blocks(CaptureKind::OneShot));

    assert!(BlockOutFrom::ScreenCapture.blocks(CaptureKind::Stream));
    assert!(BlockOutFrom::ScreenCapture.blocks(CaptureKind::OneShot));
}

#[test]
fn block_out_rules_overlay_in_order_and_a_later_none_releases_an_earlier_one()
-> Result<(), sweets_config::ConfigError> {
    use sweets_config::BlockOutFrom;

    let config = load_source(
        source(),
        br#"
            sweets.window_rule({ backend = "xdg", block_out_from = "screencast" })
            sweets.window_rule({ app_id = "org.keepassxc.KeePassXC", block_out_from = "screen_capture" })
            sweets.window_rule({ app_id = "foot", block_out_from = "none" })
        "#,
    )?;
    let resolve = |app_id: &str| {
        config
            .resolve_view_appearance(&ViewIdentity::xdg(
                Some(app_id.to_owned()),
                None,
                false,
                false,
            ))
            .block_out_from()
    };

    assert_eq!(resolve("mpv"), BlockOutFrom::Screencast);
    assert_eq!(
        resolve("org.keepassxc.KeePassXC"),
        BlockOutFrom::ScreenCapture
    );
    assert_eq!(resolve("foot"), BlockOutFrom::None);
    // an XWayland window the broad `backend = "xdg"` rule never matched
    assert_eq!(
        config
            .resolve_view_appearance(&ViewIdentity::xwayland(
                Some("XTerm".to_owned()),
                None,
                None,
                false,
                false,
            ))
            .block_out_from(),
        BlockOutFrom::None
    );
    Ok(())
}

#[test]
fn a_block_out_change_alone_is_a_capture_change_and_not_a_visual_one()
-> Result<(), sweets_config::ConfigError> {
    let identity = ViewIdentity::xdg(
        Some("org.keepassxc.KeePassXC".to_owned()),
        None,
        false,
        false,
    );
    let resolve = |source_text: &[u8]| -> Result<ViewAppearance, sweets_config::ConfigError> {
        Ok(load_source(source(), source_text)?.resolve_view_appearance(&identity))
    };

    let before =
        resolve(br#"sweets.window_rule({ app_id = "org.keepassxc.KeePassXC", opacity = 0.9 })"#)?;
    let after = resolve(
        br#"sweets.window_rule({ app_id = "org.keepassxc.KeePassXC", opacity = 0.9, block_out_from = "screencast" })"#,
    )?;

    assert_ne!(before, after);
    assert!(before.draws_identically(after));
    assert!(!before.captures_identically(after));

    let hide = resolve(br#"
        sweets.window_rule({ app_id = "org.keepassxc.KeePassXC", opacity = 0.9, block_out_from = "screencast" })
        sweets.window_rule({ app_id = "org.keepassxc.KeePassXC", block_out_style = "hide" })
    "#)?;
    assert_eq!(hide.block_out().style, sweets_config::BlockOutStyle::Hide);
    assert_eq!(hide.block_out_from(), after.block_out_from());
    assert!(hide.draws_identically(after));
    assert!(!hide.captures_identically(after));

    let dimmer =
        resolve(br#"sweets.window_rule({ app_id = "org.keepassxc.KeePassXC", opacity = 0.5 })"#)?;
    assert!(!before.draws_identically(dimmer));
    assert!(before.captures_identically(dimmer));
    Ok(())
}

#[test]
fn block_out_rejects_an_unknown_mode() {
    let error = load_source(
        source(),
        br#"sweets.window_rule({ app_id = "foot", block_out_from = "screenshot" })"#,
    )
    .expect_err("an unknown block-out mode must be rejected at the configuration boundary");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    assert!(
        error
            .to_string()
            .contains("must be none, screencast, or screen_capture"),
        "{error}"
    );
}

#[test]
fn block_out_style_rejects_non_styles() {
    for source_text in [
        r#"sweets.window_rule({ app_id = "foot", block_out_style = "transparent" })"#,
        r#"sweets.layer_rule({ namespace = "notification", block_out_style = false })"#,
    ] {
        let error = load_source(source(), source_text.as_bytes())
            .expect_err("an invalid redaction style must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
        assert!(error.to_string().contains("block_out_style"), "{error}");
    }
}
