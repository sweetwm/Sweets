use std::path::Path;

use sweets_config::{BindingAction, RulePosition, WindowAnchor, load_source};

#[test]
fn floating_presets_validate_the_shared_geometry_boundary() {
    let load = |source: &str| load_source(Path::new("/test/preset.lua"), source.as_bytes());
    for argument in [
        "nil",
        "{}",
        "1",
        "{width=0}",
        "{height=-1}",
        "{width=0/0}",
        "{width=math.huge}",
        "{height=16385}",
        "{width='70%'}",
        "{size={400,300}}",
        "{width=400,typo=1}",
        "{position='unknown'}",
        "{position={anchor='top',x=0}}",
        "{position={anchor='top',x=-1,y=0}}",
        "{position={1,2,3}}",
    ] {
        assert!(
            load(&format!(
                "sweets.bind('F9','set_floating_geometry',{argument})"
            ))
            .is_err(),
            "accepted {argument}"
        );
    }
    let config = load(r#"
        sweets.bind('F9', 'set_floating_geometry', {width=0.7, position='top-right'}, {repeating=true})
        sweets.bind_mouse('BTN_SIDE', 'set_floating_geometry', {height=480})
        sweets.bind_scroll('ScrollDown', 'set_floating_geometry', {position={anchor='bottom',x=0,y=0.05}})
        sweets.bind('F10', {{'set_floating_geometry', {width=640,height=480}}, {'center_window'}})
    "#).expect("valid presets at every discrete binding entry point");
    let preset = config
        .bindings()
        .iter()
        .find_map(|binding| match binding.action() {
            BindingAction::SetFloatingGeometry(preset) if preset.width().is_some() => Some(preset),
            _ => None,
        })
        .expect("preset binding");
    assert_eq!(preset.width().expect("width").value(), 0.7);
    assert!(preset.height().is_none());
    assert_eq!(
        preset.position(),
        Some(RulePosition::Anchor(WindowAnchor::TopRight))
    );
}
