use std::path::Path;

use sweets_config::{BindingAction, SandboxIdentity, ViewBackend, load_source};

fn load(source: &str) -> Result<sweets_config::Config, sweets_config::ConfigError> {
    load_source(Path::new("/test/focus-window.lua"), source.as_bytes())
}

#[test]
fn focus_window_shares_string_matchers_and_exclusions_with_window_rules() {
    let config = load(
        r#"
        sweets.bind("F9", "focus_window", {
            backend = "xdg", app_id = { suffix = "EDITOR", ignore_case = true },
            title = { contains = "project" }, sandbox_engine = { prefix = "org." },
            sandbox_app_id = "editor", exclude = { title = { prefix = "private" } },
        }, { spawn = { "editor", "--new-window" }, cooldown = 1000 })
    "#,
    )
    .expect("valid focus binding");
    let action = config
        .bindings()
        .iter()
        .find(|binding| binding.action().name() == "focus_window")
        .expect("binding")
        .action();
    let BindingAction::FocusWindow { matcher, spawn } = action else {
        panic!("wrong action")
    };
    assert_eq!(
        spawn.as_ref().expect("spawn").argv(),
        ["editor", "--new-window"]
    );
    let sandbox = SandboxIdentity::new(Some("org.test".into()), Some("editor".into()));
    let matches = |backend, title, sandbox: &SandboxIdentity| {
        matcher.matches_metadata(backend, Some("org.Editor"), None, Some(title), sandbox)
    };
    assert!(matches(ViewBackend::Xdg, "project", &sandbox));
    assert!(!matches(ViewBackend::XWayland, "project", &sandbox));
    assert!(!matches(ViewBackend::Xdg, "private project", &sandbox));
    assert!(!matches(
        ViewBackend::Xdg,
        "project",
        &SandboxIdentity::default()
    ));
}

#[test]
fn focus_window_rejects_opening_predicates_and_invalid_matchers_transactionally() {
    for argument in [
        "{}",
        "nil",
        "42",
        "{ typo = true }",
        "{ app_id = '' }",
        "{ instance = '' }",
        "{ instance = true }",
        "{ exclude = { instance = { prefix = '' } } }",
        "{ dialog = false }",
        "{ transient = true }",
        "{ at_startup = false }",
        "{ app_id = 'foot', exclude = { dialog = false } }",
        "{ app_id = 'foot', exclude = {{title = 'one'}, {at_startup = true}} }",
        "{ backend = 'wlroots' }",
        "{ exclude = {} }",
        "{ exclude = {{app_id = 'a'}, {title = 'b'}, typo = true} }",
    ] {
        assert!(
            load(&format!("sweets.bind('F9', 'focus_window', {argument})")).is_err(),
            "accepted {argument}"
        );
    }
    assert!(
        load("sweets.bind('F9', 'focus_window', {app_id='foot'}, {allow_when_locked=true})")
            .is_err()
    );
    assert!(
        load("sweets.bind('F9', {{'focus_window', {app_id='foot'}}}, {spawn={'foot'}})").is_err()
    );
}

#[test]
fn focus_window_is_shared_by_pointer_scroll_and_compound_actions() {
    let config = load(
        r#"
        sweets.bind_mouse("BTN_SIDE", "focus_window", {instance="scratch"}, {spawn={"xterm"}})
        sweets.bind_scroll("ScrollDown", "focus_window", {exclude={app_id="ignored"}})
        sweets.bind("F9", {{"focus_window", {backend="xwayland"}}, {"center_window"}})
    "#,
    )
    .expect("all discrete entry points accept the action");
    assert!(
        config
            .bindings()
            .iter()
            .any(|binding| binding.action().name() == "actions")
    );
    let binding = config
        .bindings()
        .iter()
        .find(|binding| binding.action().name() == "focus_window")
        .expect("instance binding");
    assert!(
        binding
            .action()
            .argument_text(config.binding_modes())
            .is_some_and(|text| text.contains("instance exact \"scratch\""))
    );
}
