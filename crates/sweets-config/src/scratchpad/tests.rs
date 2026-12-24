use std::path::Path;

#[test]
fn named_tools_replace_whole_definitions_between_layers_but_reject_duplicates_within_one() {
    let installed =
        br#"sweets.scratchpad("term", {command={"foot"},match={app_id="one"},size={500,400},exclusive=true,sticky=true})"#;
    let user =
        br#"sweets.scratchpad("term", {command={"foot","--app-id","two"},match={app_id="two"}})"#;
    let config = crate::lua::evaluate_layers(
        &[
            (Path::new("/installed.lua"), installed),
            (Path::new("/user.lua"), user),
        ],
        crate::ConfigBackend::Nested,
    )
    .expect("layered tool");
    assert_eq!(config.scratchpads().len(), 1);
    assert_eq!(config.scratchpads()[0].size().width().value(), 0.8);
    assert!(!config.scratchpads()[0].exclusive());
    assert!(!config.scratchpads()[0].sticky());
    let duplicate = [installed.as_slice(), installed.as_slice()].concat();
    assert!(crate::load_source(Path::new("/duplicate.lua"), &duplicate).is_err());
}

#[test]
fn scratchpad_schema_rejects_missing_or_unbounded_identity_and_unsupported_options() {
    for source in [
        r#"sweets.scratchpad("", {command={"foot"},match={app_id="a"}})"#,
        r#"sweets.scratchpad("a", {command={"foot"}})"#,
        r#"sweets.scratchpad("a", {match={app_id="a"}})"#,
        r#"sweets.scratchpad("a", {command={"foot"},match={dialog=true}})"#,
        r#"sweets.scratchpad("a", {command={"foot"},match={app_id="a"},hide_on_focus_loss="true"})"#,
        r#"sweets.scratchpad("a", {command={"foot"},match={app_id="a"},exclusive="true"})"#,
        r#"sweets.scratchpad("a", {command={"foot"},match={app_id="a"},sticky="true"})"#,
        r#"sweets.bind("F12", "scratchpad_show")"#,
    ] {
        assert!(
            crate::load_source(Path::new("/bad.lua"), source.as_bytes()).is_err(),
            "{source}"
        );
    }
}

#[test]
fn scratchpad_name_must_be_quoted_even_when_it_is_all_digits() {
    let load = |name: &str| {
        let source =
            format!(r#"sweets.scratchpad({name}, {{command={{"foot"}},match={{app_id="a"}}}})"#);
        crate::load_source(Path::new("/name.lua"), source.as_bytes())
    };
    for name in ["42", "007", "-5", "1.5"] {
        let error = load(name).expect_err(name).to_string();
        assert!(
            error.contains("sweets.scratchpad name must be a string, got "),
            "{error}"
        );
    }
    let config = load(r#""007""#).expect("quoted digits are a name");
    assert_eq!(config.scratchpads()[0].name().as_str(), "007");
}
