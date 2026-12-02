use std::path::Path;

use sweets_config::{BindingAction, OverviewEmpty, OverviewStyle, load_source};

#[test]
fn overview_rejects_invalid_geometry_and_unknown_declarations() {
    for source in [
        "sweets.overview({ style = 'scroll' })",
        "sweets.overview({ style = true })",
        "sweets.overview({ style = 'scrolling', columns = 11 })",
        "sweets.overview({ columns = 11 })",
        "sweets.overview({ gap = -1 })",
        "sweets.overview({ max_scale = 0/0 })",
        "sweets.overview({ max_scale = 1/0 })",
        "sweets.overview({ max_scale = 0.01 })",
        "sweets.overview({ empty = 'shown' })",
        "sweets.overview({ tile = 'wallpapre' })",
        "sweets.overview({ numbers = 1 })",
        "sweets.overview({ hint_keys = '' })",
        "sweets.overview({ hint_keys = 'a' })",
        "sweets.overview({ hint_keys = 'aa' })",
        "sweets.overview({ hint_keys = 'aB' })",
        "sweets.overview({ hint_keys = 'a1' })",
        "sweets.overview({ hint_keys = 'āb' })",
        "sweets.overview({ hint_keys = true })",
        "sweets.overview({ shadow = 'yes' })",
        "sweets.overview({ selected_width = 17 })",
        "sweets.overview({ corner_radius = 65 })",
        "sweets.overview({ columns = true })",
        "sweets.overview({ colums = 3 })",
        "sweets.overview({}); sweets.overview({})",
        "sweets.bind('MOD+O', 'toggle_overview', 'scroll')",
        "sweets.bind('MOD+O', 'toggle_overview', true)",
    ] {
        assert!(
            load_source(Path::new("overview.lua"), source.as_bytes()).is_err(),
            "{source}"
        );
    }
}

#[test]
fn overview_is_available_through_every_binding_boundary() -> Result<(), sweets_config::ConfigError>
{
    let config = load_source(
        Path::new("overview.lua"),
        br##"
        sweets.overview({ style = "scrolling", empty = "one", max_scale = 0.456789, hint_keys = "ab" })
        sweets.bind("MOD+J", "toggle_overview_hints")
        sweets.bind("MOD+O", "toggle_overview", "scrolling", { description = "Workspace strip" })
        sweets.bind("MOD+Shift+O", "toggle_overview", "grid")
        sweets.bind_mouse("BTN_MIDDLE", "toggle_overview", { description = "Overview" })
        sweets.bind_scroll("ScrollUp", "toggle_overview")
        sweets.bind("MOD+F10", { { "toggle_overview", "grid" }, { "toggle_overview" } })
        sweets.hot_corner("top-left", "toggle_overview", "scrolling")
        sweets.gesture({ fingers = 3, direction = "up", action = "toggle_overview" })
    "##,
    )?;
    assert_eq!(
        config.overview().style(),
        sweets_config::OverviewStyle::Scrolling
    );
    assert_eq!(
        sweets_config::OverviewConfig::default().style(),
        sweets_config::OverviewStyle::Grid
    );
    assert_eq!(config.overview().empty(), OverviewEmpty::One);
    assert_eq!(config.overview().max_scale(), 0.456789);
    assert_eq!(config.overview().hint_keys(), "ab");
    assert!(
        config
            .bindings()
            .iter()
            .any(|binding| binding.action() == &BindingAction::ToggleOverviewHints)
    );
    assert!(
        config
            .bindings()
            .iter()
            .any(|binding| binding.action() == &BindingAction::ToggleOverview(None))
    );
    for (style, argument) in [
        (OverviewStyle::Scrolling, "scrolling"),
        (OverviewStyle::Grid, "grid"),
    ] {
        assert!(config.bindings().iter().any(|binding| {
            binding.action() == &BindingAction::ToggleOverview(Some(style))
                && binding
                    .action()
                    .argument_text(config.binding_modes())
                    .as_deref()
                    == Some(argument)
        }));
    }
    Ok(())
}

#[test]
fn overview_polish_is_typed_and_reverts_to_defaults_in_a_fresh_candidate()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        Path::new("overview.lua"),
        br#"sweets.overview({ tile = "wallpaper", numbers = true, shadow = true })"#,
    )?;
    assert_eq!(
        config.overview().tile(),
        sweets_config::OverviewTile::Wallpaper
    );
    assert!(config.overview().numbers());
    assert!(config.overview().shadow());
    let defaults = load_source(Path::new("overview.lua"), b"sweets.overview({})")?;
    assert!(!defaults.overview().numbers());
    assert!(!defaults.overview().shadow());
    assert!(matches!(
        defaults.overview().tile(),
        sweets_config::OverviewTile::Color(_)
    ));
    Ok(())
}
