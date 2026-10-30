use std::path::Path;
use sweets_config::{BindingAction, BindingContext};

fn load(source: &str) -> Result<sweets_config::Config, sweets_config::ConfigError> {
    sweets_config::load_source(Path::new("/test/context.lua"), source.as_bytes())
}

#[test]
fn context_is_part_of_binding_identity_and_unbind_removes_only_that_context() {
    let config = load(
        r#"
        sweets.bind_mouse("BTN_RIGHT", "close")
        sweets.bind_mouse("BTN_RIGHT", "toggle_floating", {context="desktop"})
        sweets.bind_scroll("ScrollDown", "close", {all_modes=true})
        sweets.bind_scroll("ScrollDown", "toggle_floating", {context="desktop", all_modes=true})
        sweets.mode("test", function()
            sweets.unbind("ScrollDown", {context="desktop"})
            sweets.bind("Escape", "mode", "default")
        end)
    "#,
    )
    .expect("different contexts coexist");
    let bindings = config
        .bindings()
        .iter()
        .filter(|b| b.trigger_text() == "BTN_RIGHT")
        .collect::<Vec<_>>();
    assert_eq!(bindings.len(), 2);
    assert!(
        bindings
            .iter()
            .any(|b| b.context() == BindingContext::Desktop
                && b.action() == &BindingAction::ToggleFloating)
    );
    let scroll = config
        .binding_set(config.binding_mode_index("test").expect("declared mode"))
        .iter()
        .filter(|b| b.trigger_text() == "ScrollDown")
        .collect::<Vec<_>>();
    assert_eq!(scroll.len(), 1);
    assert_eq!(scroll[0].context(), BindingContext::All);
}

#[test]
fn context_rejects_misspellings_keyboard_use_and_same_context_duplicates() {
    for source in [
        r#"sweets.bind_mouse("BTN_RIGHT", "close", {context="deskop"})"#,
        r#"sweets.bind_scroll("ScrollDown", "close", {context=true})"#,
        r#"sweets.bind("F10", "close", {context="all"})"#,
        r#"sweets.unbind("MOD+Q", {context="desktop"})"#,
        r#"sweets.bind_mouse("BTN_RIGHT", "close", {context="desktop"})
            sweets.bind_mouse("BTN_RIGHT", "toggle_floating", {context="desktop"})"#,
    ] {
        assert!(load(source).is_err(), "accepted {source}");
    }
}
