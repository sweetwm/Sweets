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
