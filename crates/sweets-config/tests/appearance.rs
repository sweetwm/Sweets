use std::path::Path;

use sweets_config::{
    APPEARANCE_RULE_AGGREGATE_BYTES, APPEARANCE_RULE_LIMIT, BlurMode, ConfigErrorKind,
    ViewAppearance, ViewIdentity, ViewOpacity, load_source,
};

fn source() -> &'static Path {
    Path::new("/test/appearance.lua")
}

#[test]
fn appearance_rules_match_immutable_identity_and_overlay_in_order()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.appearance_rule({ backend = "xdg", app_id = "foot", opacity = 0.8, blur = true })
            sweets.appearance_rule({ app_id = "foot", dialog = false, opacity = 0.65, blur_mode = "scene" })
            sweets.appearance_rule({ backend = "xwayland", app_id = "XTerm", opacity = 0.4 })
        "#,
    )?;

    assert_eq!(config.appearance_rules().len(), 3);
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
fn appearance_rules_reject_invalid_shapes_and_values() {
    for invalid in [
        r#"sweets.appearance_rule({ opacity = 0.5 })"#,
        r#"sweets.appearance_rule({ app_id = "foot" })"#,
        r#"sweets.appearance_rule({ app_id = "foot", opacity = -0.01 })"#,
        r#"sweets.appearance_rule({ app_id = "foot", opacity = 1.01 })"#,
        r#"sweets.appearance_rule({ app_id = "foot", opacity = 0/0 })"#,
        r#"sweets.appearance_rule({ app_id = "foot", opacity = "dim" })"#,
        r#"sweets.appearance_rule({ app_id = "foot", blur_mode = "optimized" })"#,
        r#"sweets.appearance_rule({ app_id = "foot", blur_mode = "fast" })"#,
        r#"sweets.appearance_rule({}, {})"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid appearance rule must reject the complete candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}

#[test]
fn appearance_rule_count_is_bounded_independently() {
    let mut source_text = String::new();
    for index in 0..APPEARANCE_RULE_LIMIT {
        source_text.push_str(&format!(
            "sweets.appearance_rule({{ title = \"window-{index}\", opacity = 0.5 }})\n"
        ));
    }
    let config = load_source(source(), source_text.as_bytes())
        .expect("the exact appearance-rule limit should load");
    assert_eq!(config.appearance_rules().len(), APPEARANCE_RULE_LIMIT);
    assert!(config.window_rules().is_empty());

    source_text.push_str("sweets.appearance_rule({ title = \"one-too-many\", opacity = 0.5 })\n");
    let error = load_source(source(), source_text.as_bytes())
        .expect_err("appearance rule count must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn appearance_rule_matcher_storage_is_bounded_independently() {
    let value = "a".repeat(256);
    let bytes_per_rule = value.len() * 2;
    let count = APPEARANCE_RULE_AGGREGATE_BYTES / bytes_per_rule + 1;
    assert!(count < APPEARANCE_RULE_LIMIT);
    let source_text = (0..count)
        .map(|_| {
            format!(
                "sweets.appearance_rule({{ app_id = \"{value}\", title = \"{value}\", opacity = 0.5 }})"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let error = load_source(source(), source_text.as_bytes())
        .expect_err("appearance matcher storage must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    assert!(error.to_string().contains("appearance rules exceed"));
}
