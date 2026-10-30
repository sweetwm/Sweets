use std::path::Path;

use sweets_config::{ViewIdentity, load_source};

#[test]
fn pinch_rules_validate_numeric_bounds_and_field_types() {
    for value in [
        "0", "-1", "0.009", "10.01", "0/0", "1/0", "true", "'1'", "{}",
    ] {
        let source = format!("sweets.window_rule({{ app_id = 'app', pinch_factor = {value} }})");
        let error = load_source(Path::new("pinch.lua"), source.as_bytes())
            .expect_err("invalid factor must fail");
        assert!(error.to_string().contains("pinch_factor"), "{error}");
    }
    for value in ["0.01", "1", "10"] {
        let source = format!("sweets.window_rule({{ app_id = 'app', pinch_factor = {value} }})");
        load_source(Path::new("pinch.lua"), source.as_bytes()).expect("valid bound");
    }
}

#[test]
fn pinch_rules_overlay_only_matching_specified_fields() {
    let config = load_source(
        Path::new("pinch.lua"),
        br#"
        sweets.window_rule({app_id = {prefix = "app"}, pinch_factor = 2})
        sweets.window_rule({app_id = "app", pinch_factor = 0.5})
        sweets.window_rule({app_id = "app", focus = false})
    "#,
    )
    .expect("valid ordered rules");
    for (app, expected) in [
        ("app", Some(0.5)),
        ("app-other", Some(2.0)),
        ("other", None),
    ] {
        let identity = ViewIdentity::xdg(Some(app.into()), None, false, false);
        let policy = config
            .resolve_opening_policy(&identity)
            .expect("valid policy");
        assert_eq!(
            policy.pinch_factor().map(|factor| factor.as_f64()),
            expected
        );
    }
}
