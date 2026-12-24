use std::{collections::HashSet, path::Path, time::Duration};

use sweets_config::{
    AccelProfile, AdaptiveSyncMode, BindingAction, BindingButton, BindingKey, BindingModifiers,
    BindingScroll, BindingTrigger, ClickMethod, ColumnSide, ColumnTarget, Config, ConfigErrorKind,
    CornerRadius, CycleDirection, Direction, Edges, FocusUrgentFallback, FollowFocusBehavior,
    InputEnabled, InputSelector, LayoutKind, LayoutResetScope, MasterCountChange, MasterPosition,
    ModKey, MonitorAlignment, MonitorPosition, MonitorSelector, MonitorTransform,
    NewWindowPlacement, RecentWindowsScope, ResizeAxis, ResizeDirection, ResizeMode, ScrollButton,
    ScrollDirection, ScrollMethod, SpecialName, SwitchTrigger, TapButtonMap, WorkspaceMode,
    load_source,
};
use xkbcommon::xkb::keysyms as key;

#[test]
fn exit_cover_on_open_enables_cover_kinds_independently() -> Result<(), sweets_config::ConfigError>
{
    let defaults = load_source(source(), b"")?.general().exit_cover_on_open();
    assert!(!defaults.maximized && !defaults.fullscreen);
    let maximized = load_source(
        source(),
        br#"sweets.general({ exit_cover_on_open = { maximized = true } })"#,
    )?
    .general()
    .exit_cover_on_open();
    assert!(maximized.maximized && !maximized.fullscreen);
    let fullscreen = load_source(
        source(),
        br#"sweets.general({ exit_cover_on_open = { fullscreen = true } })"#,
    )?
    .general()
    .exit_cover_on_open();
    assert!(!fullscreen.maximized && fullscreen.fullscreen);
    Ok(())
}

#[test]
fn native_cursor_plane_veto_is_boolean_and_defaults_off() -> Result<(), sweets_config::ConfigError>
{
    assert!(!load_source(source(), b"")?.native().disable_cursor_plane());
    let disabled = load_source(
        source(),
        br#"sweets.native({ disable_cursor_plane = true })"#,
    )?;
    assert!(disabled.native().disable_cursor_plane());
    let automatic = load_source(
        source(),
        br#"sweets.native({ disable_cursor_plane = false })"#,
    )?;
    assert!(!automatic.native().disable_cursor_plane());
    for invalid in [
        br#"sweets.native({ disable_cursor_plane = 1 })"#.as_slice(),
        br#"sweets.native({ cursor_plane = false })"#.as_slice(),
        br#"sweets.native({}); sweets.native({})"#.as_slice(),
    ] {
        assert!(
            load_source(source(), invalid).is_err(),
            "{}",
            String::from_utf8_lossy(invalid)
        );
    }
    Ok(())
}

#[test]
fn native_direct_scanout_veto_is_boolean_and_defaults_off() -> Result<(), sweets_config::ConfigError>
{
    assert!(
        !load_source(source(), b"")?
            .native()
            .disable_direct_scanout()
    );
    let disabled = load_source(
        source(),
        br#"sweets.native({ disable_direct_scanout = true })"#,
    )?;
    assert!(disabled.native().disable_direct_scanout());
    let automatic = load_source(
        source(),
        br#"sweets.native({ disable_direct_scanout = false })"#,
    )?;
    assert!(!automatic.native().disable_direct_scanout());
    assert!(
        load_source(
            source(),
            br#"sweets.native({ disable_direct_scanout = 1 })"#
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn corner_radii_accept_a_scalar_or_a_partial_table() -> Result<(), sweets_config::ConfigError> {
    let scalar = load_source(source(), br#"sweets.window({ corner_radius = 12 })"#)?;
    assert_eq!(
        scalar.window().corner_radius(),
        CornerRadius::from_corners([12; 4])
    );

    let bar = load_source(
        source(),
        br#"sweets.window({ corner_radius = { bottom_right = 14, bottom_left = 14 } })"#,
    )?;
    assert_eq!(
        bar.window().corner_radius().corners(),
        [0, 0, 14, 14],
        "an omitted corner is square"
    );

    let empty = load_source(source(), br#"sweets.window({ corner_radius = {} })"#)?;
    assert_eq!(empty.window().corner_radius(), CornerRadius::default());

    let styled = load_source(
        source(),
        br#"sweets.layout_style("tile", { window = { corner_radius = { top_left = 6 } } })"#,
    )?;
    assert_eq!(
        styled
            .layout_styles()
            .get(LayoutKind::Tile)
            .window()
            .corner_radius()
            .map(|radius| radius.corners()),
        Some([6, 0, 0, 0])
    );

    for invalid in [
        br#"sweets.window({ corner_radius = { middle = 4 } })"#.as_slice(),
        br#"sweets.window({ corner_radius = { top_left = -1 } })"#.as_slice(),
        br#"sweets.window({ corner_radius = { top_left = 1025 } })"#.as_slice(),
        br#"sweets.window({ corner_radius = { top_left = 1.5 } })"#.as_slice(),
        br#"sweets.window({ corner_radius = { 1, 2, 3, 4 } })"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("an invalid corner must reject the complete candidate");
        assert_eq!(
            error.kind(),
            ConfigErrorKind::Invalid,
            "{}",
            String::from_utf8_lossy(invalid)
        );
    }

    Ok(())
}

/// a border paint's stops as raw channels, which is what these assertions
/// compare against
fn stops(paint: sweets_config::BorderPaint) -> Vec<[u8; 4]> {
    paint.stops().iter().map(|stop| stop.channels()).collect()
}

/// `sweets.border` colours accept a gradient as well as one colour, and the
/// gradient is where a mistyped stop or angle has to be rejected
#[test]
fn border_colors_accept_gradients() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br##"sweets.border({
            focused = { "#112233", "#445566", "#778899", angle = 135 },
            unfocused = { "#0a0b0c" },
            urgent = "#f7768e",
        })"##,
    )?;
    assert_eq!(
        stops(loaded.border().focused()),
        vec![
            [0x11, 0x22, 0x33, 0xff],
            [0x44, 0x55, 0x66, 0xff],
            [0x77, 0x88, 0x99, 0xff]
        ]
    );
    assert_eq!(loaded.border().focused().angle(), 135);
    assert!(!loaded.border().focused().is_solid());

    // a one-stop list and a bare string are the same solid paint, and a solid
    // paint has no angle to resolve.
    assert_eq!(
        stops(loaded.border().unfocused()),
        vec![[0x0a, 0x0b, 0x0c, 0xff]]
    );
    assert!(loaded.border().unfocused().is_solid());
    assert_eq!(loaded.border().unfocused().angle(), 0);
    assert!(loaded.border().urgent().is_solid());

    // the insert hint shares that paint and false is what turns it off
    let loaded = load_source(
        source(),
        br##"sweets.general({ insert_hint = { "#112233", "#44556680" } })"##,
    )?;
    let hint = loaded.general().insert_hint().map(stops);
    assert_eq!(
        hint,
        Some(vec![[0x11, 0x22, 0x33, 0xff], [0x44, 0x55, 0x66, 0x80]])
    );
    let loaded = load_source(source(), br#"sweets.general({ insert_hint = false })"#)?;
    assert_eq!(loaded.general().insert_hint(), None);
    assert!(
        load_source(source(), b"").is_ok_and(|config| config.general().insert_hint().is_some())
    );
    Ok(())
}

#[test]
fn optional_live_border_paints_load_for_global_and_window_rule()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br##"sweets.border({ pinned = "#112233", above = "#445566", captured = { "#778899", "#aabbcc" } })
        sweets.window_rule({ app_id = "demo", border = { captured = "#ddeeff" } })"##,
    )?;
    assert_eq!(
        stops(config.border().pinned().expect("configured pinned paint")),
        vec![[0x11, 0x22, 0x33, 0xff]]
    );
    assert_eq!(
        stops(config.border().above().expect("configured above paint")),
        vec![[0x44, 0x55, 0x66, 0xff]]
    );
    assert_eq!(
        stops(
            config
                .border()
                .captured()
                .expect("configured captured paint")
        ),
        vec![[0x77, 0x88, 0x99, 0xff], [0xaa, 0xbb, 0xcc, 0xff]]
    );
    let identity = sweets_config::ViewIdentity::xdg(Some("demo".to_owned()), None, false, false);
    let overlay =
        sweets_config::resolve_view_appearance(config.window(), config.window_rules(), &identity)
            .border();
    assert_eq!(
        stops(overlay.captured().expect("configured captured paint")),
        vec![[0xdd, 0xee, 0xff, 0xff]]
    );
    Ok(())
}

fn source() -> &'static Path {
    Path::new("/test/sweets.lua")
}

#[test]
fn workspace_names_are_printable_bounded_labels() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"sweets.workspace(1, { name = "web" }); sweets.workspace(2, { name = "web" })"#,
    )?;
    assert_eq!(loaded.workspace_rules()[0].name(), Some("web"));
    assert_eq!(loaded.workspace_rules()[1].name(), Some("web"));
    let maximum = format!("sweets.workspace(3, {{ name = \"{}\" }})", "é".repeat(32));
    assert!(load_source(source(), maximum.as_bytes()).is_ok());
    for invalid in [
        "sweets.workspace(3, { name = \"\" })".to_owned(),
        "sweets.workspace(3, { name = \"   \" })".to_owned(),
        "sweets.workspace(3, { name = \"a\\n\" })".to_owned(),
        format!("sweets.workspace(3, {{ name = \"{}\" }})", "é".repeat(33)),
    ] {
        let error = load_source(source(), invalid.as_bytes()).expect_err("invalid name");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
        assert!(error.to_string().contains("workspace 3 name"));
    }
    Ok(())
}

#[test]
fn workspace_layout_values_use_the_global_field_limits() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.workspace(1, { master = 10, master_count = 16 })
            sweets.workspace(2, { master_position = "bottom" })
            sweets.workspace(3, { direction = "down" })
        "#,
    )?;
    let rules = config.workspace_rules();
    assert_eq!(rules[0].layout_settings().master_percent, Some(10));
    assert_eq!(
        rules[0]
            .layout_settings()
            .master_count
            .map(sweets_config::MasterCount::get),
        Some(16)
    );
    assert_eq!(
        rules[1].layout_settings().master_position,
        Some(sweets_config::MasterPosition::Bottom)
    );
    assert_eq!(
        rules[2].layout_settings().direction,
        Some(sweets_config::StripDirectionPreference::Fixed(
            sweets_config::StripDirection::Down
        ))
    );
    for field in [
        "master = 9",
        "master = 91",
        "master = 30.5",
        "master_count = 0",
        "master_count = 17",
        "master_count = '2'",
        "master_position = 'down'",
        "direction = 'top'",
    ] {
        let lua = format!("sweets.workspace(1, {{ {field} }})");
        assert!(load_source(source(), lua.as_bytes()).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn workspace_floating_default_accepts_boolean_only() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"sweets.workspace(1, { open_as_floating = true }); sweets.workspace(2, { open_as_floating = false })"#,
    )?;
    assert_eq!(loaded.workspace_rules()[0].open_as_floating(), Some(true));
    assert_eq!(loaded.workspace_rules()[1].open_as_floating(), Some(false));
    for invalid in ["\"true\"", "1", "{}"] {
        let lua = format!("sweets.workspace(1, {{ open_as_floating = {invalid} }})");
        let error = load_source(source(), lua.as_bytes()).expect_err("invalid boolean");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
        assert!(error.to_string().contains("workspace open_as_floating"));
    }
    Ok(())
}

#[test]
fn fallback_monitor_rule_accepts_per_output_fields_and_rejects_unsafe_fields()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"sweets.monitor("*", {
            mode = "highest_refresh", scale = "auto", transform = "90",
            adaptive_sync = "on_demand", rgb_range = "full",
            gaps = { inner = 4 }, struts = { top = 2 },
        })"#,
    )?;
    let [rule] = loaded.monitor_rules() else {
        panic!("one fallback rule expected");
    };
    assert_eq!(rule.selector(), &MonitorSelector::Fallback);
    assert_eq!(rule.connector(), None);
    assert_eq!(rule.position(), None);
    assert_eq!(rule.enabled(), None);
    assert!(!rule.focus_at_startup());
    assert_eq!(rule.style().gaps().inner(), Some(4));
    assert_eq!(rule.struts().map(Edges::top), Some(2));
    assert!(matches!(
        rule.scale(),
        Some(sweets_config::MonitorScaleRequest::Auto)
    ));

    for invalid in [
        br#"sweets.monitor("*", { position = { 0, 0 } })"#.as_slice(),
        br#"sweets.monitor("*", { enabled = false })"#.as_slice(),
        br#"sweets.monitor("*", { enabled = true })"#.as_slice(),
        br#"sweets.monitor("*", { focus_at_startup = false })"#.as_slice(),
        br#"sweets.monitor("*", { focus_at_startup = true })"#.as_slice(),
        br#"sweets.monitor("*", {})"#.as_slice(),
        br#"sweets.monitor("*", { scale = 1.5 }); sweets.monitor("*", { scale = 2 })"#.as_slice(),
    ] {
        let error = load_source(source(), invalid).expect_err("invalid fallback must reject");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn xwayland_has_a_strict_startup_and_primary_output_contract()
-> Result<(), sweets_config::ConfigError> {
    assert!(!Config::default().xwayland().enabled());
    let enabled = load_source(source(), br#"sweets.xwayland({ enabled = true })"#)?;
    assert!(enabled.xwayland().enabled());
    assert!(enabled.xwayland().primary_output().is_none());
    for (value, expected) in [(r#""DP-2""#, Some("DP-2")), ("false", None)] {
        let source_text = format!("sweets.xwayland({{primary_output={value}}})");
        let loaded = load_source(source(), source_text.as_bytes())?;
        assert_eq!(
            loaded
                .xwayland()
                .primary_output()
                .and_then(MonitorSelector::connector),
            expected
        );
    }
    let described = load_source(
        source(),
        br#"sweets.xwayland({primary_output={make="DEL",serial="42"}})"#,
    )?;
    assert!(matches!(
        described.xwayland().primary_output(),
        Some(MonitorSelector::Description(_))
    ));

    for invalid in [
        br#"sweets.xwayland({ enabled = "yes" })"#.as_slice(),
        br#"sweets.xwayland({ primary_output = true })"#.as_slice(),
        br#"sweets.xwayland({ primary_output = 3 })"#.as_slice(),
        br#"sweets.xwayland({ primary_output = "" })"#.as_slice(),
        br#"sweets.xwayland({ primary_output = {} })"#.as_slice(),
        br#"sweets.xwayland({ primary_output = { modle = "panel" } })"#.as_slice(),
        br#"sweets.xwayland({ primary_output = { serial = false } })"#.as_slice(),
        br#"sweets.xwayland({ executable = "Xwayland" })"#.as_slice(),
        br#"sweets.xwayland({}); sweets.xwayland({})"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("invalid XWayland configuration must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn adaptive_sync_modes_are_typed_and_backward_compatible() -> Result<(), sweets_config::ConfigError>
{
    for (source_text, expected) in [
        (
            br#"sweets.monitor("DP-1", { adaptive_sync = false })"#.as_slice(),
            AdaptiveSyncMode::Disabled,
        ),
        (
            br#"sweets.monitor("DP-1", { adaptive_sync = true })"#.as_slice(),
            AdaptiveSyncMode::Always,
        ),
        (
            br#"sweets.monitor("DP-1", { adaptive_sync = "disabled" })"#.as_slice(),
            AdaptiveSyncMode::Disabled,
        ),
        (
            br#"sweets.monitor("DP-1", { adaptive_sync = "always" })"#.as_slice(),
            AdaptiveSyncMode::Always,
        ),
        (
            br#"sweets.monitor("DP-1", { adaptive_sync = "on_demand" })"#.as_slice(),
            AdaptiveSyncMode::OnDemand,
        ),
    ] {
        let config = load_source(source(), source_text)?;
        assert_eq!(config.monitor_rules()[0].adaptive_sync(), Some(expected));
    }
    Ok(())
}

#[test]
fn rgb_range_values_are_typed_and_unknown_values_are_rejected()
-> Result<(), sweets_config::ConfigError> {
    use sweets_config::RgbRange;

    for (value, expected) in [
        ("auto", RgbRange::Auto),
        ("full", RgbRange::Full),
        ("limited", RgbRange::Limited),
    ] {
        let text = format!(r#"sweets.monitor("DP-1", {{ rgb_range = "{value}" }})"#);
        let config = load_source(source(), text.as_bytes())?;
        assert_eq!(config.monitor_rules()[0].rgb_range(), Some(expected));
    }
    for rejected in [
        br#"sweets.monitor("DP-1", { rgb_range = true })"#.as_slice(),
        br#"sweets.monitor("DP-1", { rgb_range = "Full" })"#.as_slice(),
        br#"sweets.monitor("DP-1", { rgb_range = "16-235" })"#.as_slice(),
    ] {
        assert!(load_source(source(), rejected).is_err());
    }
    Ok(())
}

#[test]
fn hdr_fields_are_typed_on_any_rule() -> Result<(), sweets_config::ConfigError> {
    for (selector, nits) in [("DP-1", 50), ("*", 203), ("DP-1", 1000)] {
        let text = format!(r#"sweets.monitor("{selector}", {{ sdr_brightness = {nits} }})"#);
        let config = load_source(source(), text.as_bytes())?;
        assert_eq!(
            config.monitor_rules()[0]
                .sdr_brightness()
                .map(sweets_config::SdrBrightness::nits),
            Some(nits)
        );
    }
    for rejected in ["\"on\"", "true", "49", "1001", "203.5"] {
        let text = format!(r#"sweets.monitor("DP-1", {{ sdr_brightness = {rejected} }})"#);
        let error = load_source(source(), text.as_bytes()).expect_err(rejected);
        assert!(error.to_string().contains("sdr_brightness"), "{error}");
    }
    for (selector, hdr) in [("DP-1", true), ("*", false)] {
        let text = format!(r#"sweets.monitor("{selector}", {{ hdr = {hdr} }})"#);
        let config = load_source(source(), text.as_bytes())?;
        assert_eq!(config.monitor_rules()[0].hdr(), Some(hdr));
    }
    for rejected in ["\"on\"", "\"true\"", "1"] {
        let text = format!(r#"sweets.monitor("DP-1", {{ hdr = {rejected} }})"#);
        let error = load_source(source(), text.as_bytes()).expect_err(rejected);
        assert!(error.to_string().contains("hdr"), "{error}");
    }
    Ok(())
}

#[test]
fn special_workspace_visuals_and_actions_are_typed() -> Result<(), sweets_config::ConfigError> {
    assert_eq!(
        Config::default().special().dim().channels(),
        [0, 0, 0, 0xa6]
    );
    assert!(!Config::default().special().blur());
    assert!(!Config::default().special().hide_on_workspace_change());
    let loaded = load_source(
        source(),
        br##"
            sweets.special({ dim = "#12345678", blur = true, hide_on_workspace_change = true })
            sweets.bind("MOD+s", "special_toggle")
            sweets.bind("MOD+Shift+s", "special_move")
            sweets.bind("MOD+grave", "special_toggle", "notes", {
                spawn = { "foot", "--app-id", "sweets-notes" },
                cooldown = 750,
            })
            sweets.bind("MOD+F12", "special_toggle", { spawn = { "foot" } })
            sweets.bind("MOD+F6", "special_next", "tools")
            sweets.bind("MOD+F7", "special_prev", "tools")
            sweets.bind("MOD+F8", "special_all")
        "##,
    )?;
    assert_eq!(loaded.special().dim().channels(), [0x12, 0x34, 0x56, 0x78]);
    assert!(loaded.special().blur());
    assert!(loaded.special().hide_on_workspace_change());
    assert!(
        loaded
            .special_names()
            .iter()
            .any(|name| name.as_str() == "tools")
    );
    for (trigger, action, argument) in [
        ("SUPER+F6", "special_next", "tools"),
        ("SUPER+F7", "special_prev", "tools"),
        ("SUPER+F8", "special_all", "default"),
    ] {
        let binding = loaded
            .bindings()
            .iter()
            .find(|binding| binding.trigger_text() == trigger)
            .expect("family binding");
        assert_eq!(binding.action().name(), action);
        assert_eq!(
            binding
                .action()
                .argument_text(loaded.binding_modes())
                .as_deref(),
            Some(argument)
        );
    }
    assert!(loaded.bindings().iter().any(|binding| {
        binding.action()
            == &BindingAction::ToggleSpecialWorkspace {
                name: SpecialName::default(),
                spawn: None,
            }
    }));
    assert!(loaded.bindings().iter().any(|binding| {
        binding.action() == &BindingAction::MoveToSpecialWorkspace(SpecialName::default())
    }));
    let launched = loaded
        .bindings()
        .iter()
        .find(|binding| binding.trigger_text() == "SUPER+grave")
        .expect("self-launching scratchpad binding");
    let BindingAction::ToggleSpecialWorkspace {
        name,
        spawn: Some(command),
    } = launched.action()
    else {
        panic!("special toggle should retain its launch command");
    };
    assert_eq!(name.as_str(), "notes");
    assert_eq!(command.argv(), ["foot", "--app-id", "sweets-notes"]);
    assert_eq!(launched.cooldown().interval(), Duration::from_millis(750));
    assert!(loaded.bindings().iter().any(|binding| {
        matches!(
            binding.action(),
            BindingAction::ToggleSpecialWorkspace {
                name,
                spawn: Some(command),
            } if name == &SpecialName::default() && command.argv() == ["foot"]
        )
    }));

    for invalid in [
        br##"sweets.special({ dim = "123456" })"##.as_slice(),
        br#"sweets.special({ blur = "true" })"#.as_slice(),
        br#"sweets.special({ hide_on_workspace_change = 1 })"#.as_slice(),
        br#"sweets.special({ opacity = 50 })"#.as_slice(),
        br#"sweets.special({}); sweets.special({})"#.as_slice(),
        br#"sweets.bind("MOD+x", "close", { spawn = { "foot" } })"#.as_slice(),
        br#"sweets.bind("MOD+x", "special_toggle", { spawn = {} })"#.as_slice(),
        br#"sweets.bind("MOD+x", "special_toggle", { spawn = "foot" })"#.as_slice(),
        br#"sweets.bind("MOD+x", "special_next", "invalid name")"#.as_slice(),
        br#"sweets.bind("MOD+x", "special_prev", 2)"#.as_slice(),
        br#"sweets.bind("MOD+x", "special_all", { spawn = { "foot" } })"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("invalid special workspace configuration must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn empty_workspace_bindings_and_numbered_spawn_validate() -> Result<(), sweets_config::ConfigError>
{
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("MOD+n", "workspace_empty")
            sweets.bind("MOD+Shift+n", "workspace_move_empty")
            sweets.bind("MOD+2", "workspace", 2, {
                spawn = { "foot", "--app-id", "browser" },
                cooldown = 1000,
            })
        "#,
    )?;
    assert!(
        loaded
            .bindings()
            .iter()
            .any(|binding| { binding.action() == &BindingAction::SwitchToEmptyWorkspace })
    );
    assert!(
        loaded
            .bindings()
            .iter()
            .any(|binding| { binding.action() == &BindingAction::MoveToEmptyWorkspace(None) })
    );
    let numbered = loaded
        .bindings()
        .iter()
        .find(|binding| {
            matches!(
                binding.action(),
                BindingAction::SwitchWorkspace { number: 2, .. }
            )
        })
        .expect("numbered workspace binding");
    let BindingAction::SwitchWorkspace {
        spawn: Some(command),
        ..
    } = numbered.action()
    else {
        panic!("workspace spawn command should be retained");
    };
    assert_eq!(command.argv(), ["foot", "--app-id", "browser"]);
    assert_eq!(numbered.cooldown().interval(), Duration::from_millis(1000));
    for invalid in [
        br#"sweets.bind("MOD+n", "workspace_empty", 2)"#.as_slice(),
        br#"sweets.bind("MOD+n", "workspace_move_empty", { spawn = { "foot" } })"#.as_slice(),
        br#"sweets.bind("MOD+n", "workspace_move", 2, { spawn = { "foot" } })"#.as_slice(),
        br#"sweets.bind("MOD+n", "workspace", 2, { spawn = {} })"#.as_slice(),
    ] {
        assert_eq!(
            load_source(source(), invalid)
                .expect_err("invalid binding")
                .kind(),
            ConfigErrorKind::Invalid
        );
    }
    Ok(())
}

#[test]
fn workspace_previous_binds_without_an_argument() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"sweets.bind("MOD+Tab", "workspace_previous")"#.as_slice(),
    )?;
    assert!(
        loaded
            .bindings()
            .iter()
            .any(|binding| { binding.action() == &BindingAction::SwitchToPreviousWorkspace })
    );

    let error = load_source(
        source(),
        br#"sweets.bind("MOD+Tab", "workspace_prev")"#.as_slice(),
    )
    .expect_err("an unknown action name must be rejected");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);

    for (name, expected) in [
        (
            "workspace_relative_next",
            BindingAction::SwitchRelativeWorkspace(CycleDirection::Next),
        ),
        (
            "workspace_relative_prev",
            BindingAction::SwitchRelativeWorkspace(CycleDirection::Previous),
        ),
        (
            "workspace_move_relative_next",
            BindingAction::MoveToRelativeWorkspace(CycleDirection::Next, None),
        ),
        (
            "workspace_move_relative_prev",
            BindingAction::MoveToRelativeWorkspace(CycleDirection::Previous, None),
        ),
    ] {
        let lua = format!(r#"sweets.bind("MOD+Tab", "{name}")"#);
        let loaded = load_source(source(), lua.as_bytes())?;
        assert!(
            loaded
                .bindings()
                .iter()
                .any(|binding| binding.action() == &expected)
        );
    }
    Ok(())
}

#[test]
fn named_output_binding_keeps_description_arguments_and_rejects_invalid_selectors()
-> Result<(), sweets_config::ConfigError> {
    for action in ["focus_output", "move_output"] {
        let loaded = load_source(
            source(),
            format!(
                r#"
                sweets.bind("F7", "{action}", {{ make = "DEL", serial = "ABC" }}, {{ cooldown = 20 }})
                sweets.bind("F8", "{action}", "DP-2")
                sweets.bind("F9", {{ {{ "{action}", {{ model = "Panel" }} }}, {{ "{action}", "DP-1" }} }})
                "#
            )
            .as_bytes(),
        )?;
        let arguments = loaded
            .bindings()
            .iter()
            .filter(|binding| binding.action().name() == action)
            .filter_map(|binding| binding.action().argument_text(loaded.binding_modes()))
            .collect::<Vec<_>>();
        assert!(arguments.contains(&"make = \"DEL\", serial = \"ABC\"".to_owned()));
        assert!(arguments.contains(&"DP-2".to_owned()));
        for argument in [
            "nil",
            "true",
            "42",
            "\"\"",
            "\"*\"",
            "{}",
            "{ make = \"\" }",
            "{ typo = \"DEL\" }",
            "{ \"DP-1\" }",
            "{ model = string.rep(\"x\", 257) }",
        ] {
            let lua = format!("sweets.bind(\"F7\", \"{action}\", {argument})");
            assert!(
                load_source(source(), lua.as_bytes()).is_err(),
                "{action} accepted {argument}"
            );
        }
    }
    Ok(())
}

#[test]
fn focus_and_placement_actions_bind_without_an_argument() -> Result<(), sweets_config::ConfigError>
{
    for (name, expected) in [
        ("hide_cursor", BindingAction::HideCursor),
        ("show_cursor", BindingAction::ShowCursor),
        ("focus_last", BindingAction::FocusLast(None)),
        (
            "focus_prev",
            BindingAction::FocusCycle(CycleDirection::Previous),
        ),
        (
            "focus_urgent",
            BindingAction::FocusUrgent(FocusUrgentFallback::None),
        ),
        ("swap_with_master", BindingAction::SwapWithMaster),
        ("focus_master", BindingAction::FocusMaster),
        (
            "add_master",
            BindingAction::ChangeMasterCount(MasterCountChange::Add),
        ),
        (
            "remove_master",
            BindingAction::ChangeMasterCount(MasterCountChange::Remove),
        ),
        (
            "rotate_next",
            BindingAction::RotateStack(CycleDirection::Next),
        ),
        (
            "rotate_prev",
            BindingAction::RotateStack(CycleDirection::Previous),
        ),
        ("center_window", BindingAction::CenterWindow),
        (
            "center_visible_columns",
            BindingAction::CenterVisibleColumns,
        ),
        // cycles must win over the focus_, move_ and output direction prefixes
        (
            "focus_output_next",
            BindingAction::FocusOutputCycle(CycleDirection::Next),
        ),
        (
            "focus_output_prev",
            BindingAction::FocusOutputCycle(CycleDirection::Previous),
        ),
        (
            "move_output_prev",
            BindingAction::MoveToOutputCycle(CycleDirection::Previous),
        ),
        (
            "focus_output_left",
            BindingAction::FocusOutput(Direction::Left),
        ),
        ("move_output_up", BindingAction::MoveToOutput(Direction::Up)),
        (
            "move_output_keep_number_right",
            BindingAction::MoveToOutputKeepNumber(Direction::Right),
        ),
        (
            "move_output_keep_number_next",
            BindingAction::MoveToOutputCycleKeepNumber(CycleDirection::Next),
        ),
        // column actions must win over the generic focus_ and move_ prefixes
        (
            "consume_or_expel_left",
            BindingAction::ConsumeOrExpel(ColumnSide::Left),
        ),
        (
            "move_column_right",
            BindingAction::MoveColumn(ColumnSide::Right),
        ),
        (
            "focus_column_last",
            BindingAction::FocusColumn(ColumnTarget::Last),
        ),
        (
            "move_column_first",
            BindingAction::MoveColumnTo(ColumnTarget::First),
        ),
        (
            "move_column_last",
            BindingAction::MoveColumnTo(ColumnTarget::Last),
        ),
        (
            "move_floating_left",
            BindingAction::MoveFloating(Direction::Left),
        ),
        (
            "move_floating_down",
            BindingAction::MoveFloating(Direction::Down),
        ),
        (
            "resize_floating_grow",
            BindingAction::ResizeFloating {
                axis: ResizeAxis::Horizontal,
                direction: ResizeDirection::Grow,
            },
        ),
        (
            "resize_floating_shrink_vertical",
            BindingAction::ResizeFloating {
                axis: ResizeAxis::Vertical,
                direction: ResizeDirection::Shrink,
            },
        ),
    ] {
        let source_text = format!(r#"sweets.bind("MOD+Tab", "{name}")"#);
        let loaded = load_source(source(), source_text.as_bytes())?;
        assert!(
            loaded
                .bindings()
                .iter()
                .any(|binding| binding.action() == &expected),
            "`{name}` must bind to its own action"
        );
    }

    for (name, expected) in [
        (
            "move_floating_right",
            BindingAction::MoveFloatingToEdge(Direction::Right),
        ),
        (
            "grow_floating_left",
            BindingAction::GrowFloatingToEdge(Direction::Left),
        ),
    ] {
        let source_text = format!(r#"sweets.bind("MOD+Tab", "{name}", "edge")"#);
        let loaded = load_source(source(), source_text.as_bytes())?;
        let action = loaded
            .bindings()
            .iter()
            .find(|binding| binding.action() == &expected)
            .map(|binding| binding.action())
            .expect("edge binding");
        assert_eq!(action.name(), name);
        assert_eq!(action.argument_text(&[]).as_deref(), Some("edge"));
    }
    for invalid in [
        br#"sweets.bind("MOD+Tab", "focus_latest")"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "focus_last", 1)"#.as_slice(),
        br#"sweets.bind("F6", "hide_cursor", true)"#.as_slice(),
        br#"sweets.bind("F7", "show_cursor", "yes")"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "center_window", "yes")"#.as_slice(),
        // Floating action names must not fall through to the tiled direction prefix.
        br#"sweets.bind("MOD+Tab", "move_floating_out")"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "move_floating_left", "step")"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "grow_floating_left")"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "grow_floating_right", true)"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "resize_floating")"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "resize_floating_grow", 10)"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("an unknown action name or a stray argument must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn focus_urgent_accepts_only_or_last_as_an_argument() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.bind("F7", "focus_urgent", "or_last", { description = "Urgent or last" })
            sweets.bind("F8", "focus_urgent", { description = "Urgent only" })
        "#,
    )?;
    for (fallback, argument, description) in [
        (FocusUrgentFallback::Last, Some("or_last"), "Urgent or last"),
        (FocusUrgentFallback::None, None, "Urgent only"),
    ] {
        let binding = config
            .bindings()
            .iter()
            .find(|binding| binding.action() == &BindingAction::FocusUrgent(fallback))
            .expect("focus_urgent binding");
        assert_eq!(binding.action().name(), "focus_urgent");
        assert_eq!(binding.action().argument_text(&[]).as_deref(), argument);
        assert_eq!(
            binding.description().map(|text| text.as_str()),
            Some(description)
        );
    }
    for argument in ["true", r#""last""#, r#"{ "or_last" }"#] {
        let lua = format!(r#"sweets.bind("F7", "focus_urgent", {argument})"#);
        let error =
            load_source(source(), lua.as_bytes()).expect_err("invalid focus_urgent argument");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn recent_window_styles_reject_unknown_names_and_non_strings() {
    for value in ["\"grid\"", "\"horizontal\"", "true", "12", "{}"] {
        let text = format!("sweets.recent_windows({{ style = {value} }})");
        let error = load_source(source(), text.as_bytes()).expect_err("invalid switcher style");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
        assert!(error.to_string().contains("recent_windows.style"));
    }
}

#[test]
fn recent_window_radii_reject_invalid_values_with_the_field_name() {
    for field in ["corner_radius", "selection_corner_radius"] {
        for value in ["-1", "65", "1.5", "true", "\"12\""] {
            let text = format!("sweets.recent_windows({{ {field} = {value} }})");
            let error =
                load_source(source(), text.as_bytes()).expect_err("radii must be bounded integers");
            assert_eq!(error.kind(), ConfigErrorKind::Invalid);
            assert!(
                error
                    .to_string()
                    .contains(&format!("recent_windows.{field}"))
            );
        }
    }
}

#[test]
fn recent_window_bindings_accept_a_bounded_optional_scope() -> Result<(), sweets_config::ConfigError>
{
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("MOD+1", "recent_next")
            sweets.bind("MOD+2", "recent_previous", "workspace")
            sweets.bind("MOD+3", "recent_next", "MONITOR")
            sweets.bind("MOD+4", "recent_previous", "all", { cooldown = 250 })
            sweets.bind("MOD+5", "recent_next", { cooldown = 500 })
        "#,
    )?;
    let actions = loaded
        .bindings()
        .iter()
        .filter_map(|binding| match binding.action() {
            BindingAction::RecentWindows {
                direction,
                selection,
            } => Some((*direction, selection.scope, binding.cooldown().interval())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actions,
        vec![
            (
                CycleDirection::Next,
                RecentWindowsScope::All,
                Duration::ZERO
            ),
            (
                CycleDirection::Previous,
                RecentWindowsScope::Workspace,
                Duration::ZERO,
            ),
            (
                CycleDirection::Next,
                RecentWindowsScope::Monitor,
                Duration::ZERO,
            ),
            (
                CycleDirection::Previous,
                RecentWindowsScope::All,
                Duration::from_millis(250),
            ),
            (
                CycleDirection::Next,
                RecentWindowsScope::All,
                Duration::from_millis(500),
            ),
        ]
    );

    for invalid in [
        br#"sweets.bind("MOD+Tab", "recent_next", "output")"#.as_slice(),
        br#"sweets.bind("MOD+Tab", "recent_previous", 1)"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("an invalid recent-windows scope must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn focus_last_accepts_scopes_and_defaults_to_the_workspace()
-> Result<(), sweets_config::ConfigError> {
    use sweets_config::{RecentWindowsFilter, RecentWindowsSelection};

    let loaded = load_source(
        source(),
        br#"
        sweets.bind("F6", "focus_last", { cooldown = 250 })
        sweets.bind("F7", "focus_last", "workspace")
        sweets.bind("F8", "focus_last", "MONITOR")
        sweets.bind("F9", "focus_last", "all")
        sweets.bind("F10", "focus_last", { filter = "app_id" })
        "#,
    )?;
    let bindings = loaded
        .bindings()
        .iter()
        .filter_map(|binding| {
            let BindingAction::FocusLast(selection) = binding.action() else {
                return None;
            };
            Some((
                *selection,
                binding.action().argument_text(&[]),
                binding.cooldown().interval(),
            ))
        })
        .collect::<Vec<_>>();
    let expected = [
        (None, None, Duration::from_millis(250)),
        (
            Some((RecentWindowsScope::Workspace, RecentWindowsFilter::None)),
            Some("workspace"),
            Duration::ZERO,
        ),
        (
            Some((RecentWindowsScope::Monitor, RecentWindowsFilter::None)),
            Some("monitor"),
            Duration::ZERO,
        ),
        (
            Some((RecentWindowsScope::All, RecentWindowsFilter::None)),
            Some("all"),
            Duration::ZERO,
        ),
        (
            Some((RecentWindowsScope::Workspace, RecentWindowsFilter::AppId)),
            Some("workspace, app_id"),
            Duration::ZERO,
        ),
    ]
    .map(|(selection, text, cooldown)| {
        (
            selection.map(|(scope, filter)| RecentWindowsSelection { scope, filter }),
            text.map(str::to_owned),
            cooldown,
        )
    });
    assert_eq!(bindings, expected);
    for argument in [
        r#""output""#,
        r#"{ filter = "title" }"#,
        r#"{ scope = "all", extra = true }"#,
    ] {
        let lua = format!(r#"sweets.bind("F7", "focus_last", {argument})"#);
        let error = load_source(source(), lua.as_bytes()).expect_err("invalid focus_last argument");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn recent_window_filter_table_and_existing_options_are_distinct()
-> Result<(), sweets_config::ConfigError> {
    use sweets_config::{RecentWindowsFilter, RecentWindowsSelection};

    let loaded = load_source(
        source(),
        br#"
        sweets.bind("Alt+grave", "recent_next", { scope = "monitor", filter = "app_id" }, { cooldown = 125 })
        sweets.bind("Alt+Tab", "recent_previous", { cooldown = 250 })
    "#,
    )?;
    let recent = loaded
        .bindings()
        .iter()
        .filter(|binding| matches!(binding.action(), BindingAction::RecentWindows { .. }))
        .collect::<Vec<_>>();
    assert_eq!(
        recent[0].action(),
        &BindingAction::RecentWindows {
            direction: CycleDirection::Next,
            selection: RecentWindowsSelection {
                scope: RecentWindowsScope::Monitor,
                filter: RecentWindowsFilter::AppId,
            },
        }
    );
    assert_eq!(recent[0].cooldown().interval(), Duration::from_millis(125));
    assert_eq!(recent[1].cooldown().interval(), Duration::from_millis(250));
    Ok(())
}

#[test]
fn recent_window_filter_rejects_unknown_fields_and_values() {
    for declaration in [
        r#"sweets.bind("Alt+Tab", "recent_next", { filter = "title" })"#,
        r#"sweets.bind("Alt+Tab", "recent_next", { scope = "all", bogus = true })"#,
    ] {
        assert!(load_source(source(), declaration.as_bytes()).is_err());
    }
}

#[test]
fn gap_bindings_accept_a_bounded_optional_target() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("MOD+1", "gaps_grow")
            sweets.bind("MOD+2", "gaps_shrink", "outer")
            sweets.bind("MOD+3", "gaps_grow", "INNER")
            sweets.bind("MOD+4", "toggle_gaps")
        "#,
    )?;
    let actions = loaded
        .bindings()
        .iter()
        .filter_map(|binding| match binding.action() {
            BindingAction::ChangeGaps { target, direction } => Some((*target, *direction)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actions,
        vec![
            (
                sweets_config::GapsTarget::Inner,
                sweets_config::ResizeDirection::Grow,
            ),
            (
                sweets_config::GapsTarget::Outer,
                sweets_config::ResizeDirection::Shrink,
            ),
            (
                sweets_config::GapsTarget::Inner,
                sweets_config::ResizeDirection::Grow,
            ),
        ]
    );
    assert!(
        loaded
            .bindings()
            .iter()
            .any(|binding| matches!(binding.action(), BindingAction::ToggleGaps))
    );

    for invalid in [
        br#"sweets.bind("MOD+1", "gaps_grow", "both")"#.as_slice(),
        br#"sweets.bind("MOD+1", "gaps_shrink", 1)"#.as_slice(),
        br#"sweets.bind("MOD+1", "toggle_gaps", "inner")"#.as_slice(),
    ] {
        let error =
            load_source(source(), invalid).expect_err("an invalid gaps target must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn config_error_bar_style_is_typed_and_layered() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br##"
            sweets.notify({
                background = "#11223344",
                text = "#AABBCC",
                accent = "#DEADBEEF",
                font = "Sans Bold 12",
                position = "bottom",
            })
            sweets.bind("MOD+e", "dismiss_error")
        "##,
    )?;
    assert_eq!(
        loaded.notify().background().channels(),
        [0x11, 0x22, 0x33, 0x44]
    );
    assert_eq!(loaded.notify().text().channels(), [0xaa, 0xbb, 0xcc, 0xff]);
    assert_eq!(
        loaded.notify().accent().channels(),
        [0xde, 0xad, 0xbe, 0xef]
    );
    assert_eq!(loaded.notify().font(), "Sans Bold 12");
    assert_eq!(
        loaded.notify().position(),
        sweets_config::NotifyPosition::Bottom
    );
    assert!(
        loaded
            .bindings()
            .iter()
            .any(|binding| binding.action() == &BindingAction::DismissError)
    );

    for invalid in [
        br##"sweets.notify({ background = "red" })"##.as_slice(),
        br#"sweets.notify({ font = "" })"#.as_slice(),
        br#"sweets.notify({ position = "left" })"#.as_slice(),
        br#"sweets.notify({ position = false })"#.as_slice(),
        br#"sweets.notify({ opacity = 50 })"#.as_slice(),
        br#"sweets.notify({}); sweets.notify({})"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("invalid notification configuration must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn pointer_following_has_a_strict_safe_contract() -> Result<(), sweets_config::ConfigError> {
    assert!(Config::default().pointer().focus_follows_mouse());
    assert!(!Config::default().pointer().swallow_focus_click());
    assert_eq!(
        Config::default().pointer().focus_follows_mouse_threshold(),
        0
    );
    assert!(!Config::default().pointer().follow_focus());
    assert!(!Config::default().pointer().follow_workspace());
    assert!(!Config::default().pointer().follow_new_window());
    assert!(Config::default().pointer().follow_new_window_dialogs());
    assert!(!Config::default().pointer().hide_when_following());
    assert_eq!(
        Config::default().pointer().follow_focus_behavior(),
        FollowFocusBehavior::Center
    );
    let enabled = load_source(
        source(),
        br#"sweets.pointer({ focus_follows_mouse = false, focus_follows_mouse_threshold = 8, swallow_focus_click = true, follow_focus = true, follow_focus_restore = true, follow_workspace = true, follow_new_window = true, follow_new_window_dialogs = false, hide_when_following = true })"#,
    )?;
    assert!(!enabled.pointer().focus_follows_mouse());
    assert!(enabled.pointer().swallow_focus_click());
    assert_eq!(enabled.pointer().focus_follows_mouse_threshold(), 8);
    assert!(enabled.pointer().follow_focus());
    assert!(enabled.pointer().follow_workspace());
    assert!(enabled.pointer().follow_new_window());
    assert!(!enabled.pointer().follow_new_window_dialogs());
    assert!(enabled.pointer().hide_when_following());
    assert_eq!(
        enabled.pointer().follow_focus_behavior(),
        FollowFocusBehavior::Remember
    );
    let centered = load_source(
        source(),
        br#"sweets.pointer({ follow_focus = true, follow_focus_restore = false })"#,
    )?;
    assert_eq!(
        centered.pointer().follow_focus_behavior(),
        FollowFocusBehavior::Center
    );

    for invalid in [
        br#"sweets.pointer({ focus_follows_mouse = "yes" })"#.as_slice(),
        br#"sweets.pointer({ swallow_focus_click = "yes" })"#.as_slice(),
        br#"sweets.pointer({ focus_follows_mouse_threshold = -1 })"#.as_slice(),
        br#"sweets.pointer({ focus_follows_mouse_threshold = 101 })"#.as_slice(),
        br#"sweets.pointer({ focus_follows_mouse_threshold = 1.5 })"#.as_slice(),
        br#"sweets.pointer({ focus_follows_mouse_threshold = "8" })"#.as_slice(),
        br#"sweets.pointer({ follow_focus = "yes" })"#.as_slice(),
        br#"sweets.pointer({ follow_focus_restore = "yes" })"#.as_slice(),
        br#"sweets.pointer({ follow_workspace = "yes" })"#.as_slice(),
        br#"sweets.pointer({ follow_new_window = "yes" })"#.as_slice(),
        br#"sweets.pointer({ follow_new_window_dialogs = "yes" })"#.as_slice(),
        br#"sweets.pointer({ hide_when_following = "yes" })"#.as_slice(),
        br#"sweets.pointer({ follow_focus_behavior = "remember" })"#.as_slice(),
        br#"sweets.pointer({}); sweets.pointer({})"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("invalid pointer configuration must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn unknown_global_reads_fail_instead_of_erasing_typed_fields()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            enabled = true
            local disabled = false
            sweets.pointer({ follow_focus = enabled })
            sweets.input({ natural_scroll = disabled })
        "#,
    )?;
    // the packaged file declares one curve and seeds it through
    // animations.defaults. every family must actually receive it
    let animations = loaded.animations();
    for curve in [
        animations.window_move().curve(),
        animations.window_open().curve(),
        animations.window_close().curve(),
        animations.window_minimize().curve(),
        animations.layer_open().curve(),
        animations.layer_close().curve(),
        animations.special_workspace().curve(),
        animations.workspace_switch().curve(),
    ] {
        assert_eq!(curve.control_points(), [0.33, 1.0, 0.68, 1.0]);
    }
    assert!(loaded.pointer().follow_focus());
    assert_eq!(loaded.input().global().natural_scroll(), Some(false));

    for (source_text, name) in [
        (
            br#"
                sweets.pointer({ follow_focus = trueee })
            "#
            .as_slice(),
            "trueee",
        ),
        (
            br#"
                sweets.input({ natural_scroll = falsed })
            "#
            .as_slice(),
            "falsed",
        ),
    ] {
        let error = load_source(source(), source_text)
            .expect_err("an unknown global must reject the complete candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
        let diagnostic = error.to_string();
        assert!(
            diagnostic.contains(&format!("unknown global `{name}`")),
            "{diagnostic}"
        );
        assert!(diagnostic.contains("`true` or `false`"), "{diagnostic}");
        assert!(diagnostic.contains("]:2:"), "{diagnostic}");
    }
    Ok(())
}

#[test]
fn empty_sections_preserve_emergency_defaults() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.general({})
            sweets.xwayland({})
            sweets.layout({})
            sweets.gaps({})
            sweets.border({})
            sweets.window({})
            sweets.notify({})
            sweets.special({})
            sweets.cursor({})
            sweets.pointer({})
            sweets.keyboard({})
        "#,
    )?;
    assert_eq!(loaded, Config::default());
    assert_eq!(
        loaded.general().background().clear_color().channels(),
        [6, 8, 10, 255]
    );
    assert_eq!(loaded.general().workspace_mode(), WorkspaceMode::Shared);
    assert_eq!(loaded.general().workspace_count(), 10);
    assert!(!loaded.general().workspace_move_follow());
    assert!(!loaded.general().workspace_back_and_forth());
    assert!(!loaded.general().workspace_wrap());
    assert!(!loaded.general().workspace_skip_empty());
    assert!(!loaded.general().focus_direction_only_overlap());
    assert!(loaded.general().drag_center_cursor());
    assert!(!loaded.general().drag_toggle_floating());
    assert!(!loaded.general().snap().enabled());
    assert_eq!(loaded.general().snap().monitor_gap(), 10);
    assert_eq!(loaded.general().snap().window_gap(), 10);
    assert!(!loaded.general().snap().respect_gaps());
    assert!(!loaded.general().border_resize().enabled());
    // the margin is inert while the switch is off, whatever it was written as
    assert_eq!(loaded.general().border_resize().grab(), 0);
    assert_eq!(loaded.general().render_unfocused_fps().value(), 15);
    assert!(loaded.general().lid_switch().disables_panel());
    assert!(!loaded.general().power_key().inhibits_system());
    assert_eq!(
        loaded.general().spawn_origin().timeout(),
        Some(std::time::Duration::from_secs(30))
    );
    assert!(!loaded.xwayland().enabled());
    assert_eq!(loaded.layout().master_percent(), 50);
    assert_eq!(loaded.layout().master_position(), MasterPosition::Left);
    assert_eq!(loaded.layout().master_count().get(), 1);
    assert_eq!(loaded.layout().new_window(), NewWindowPlacement::Master);
    assert_eq!(loaded.layout().cycle(), &sweets_config::LayoutKind::ALL);
    assert_eq!(loaded.gaps().inner(), 8);
    assert_eq!(loaded.gaps().outer(), Edges::uniform(8));
    assert!(!loaded.gaps().smart());
    assert_eq!(loaded.border().width(), 2);
    assert!(!loaded.border().smart());
    assert_eq!(loaded.window().corner_radius().corners(), [0; 4]);
    assert_eq!(
        stops(loaded.border().focused()),
        vec![[0xc2, 0x7a, 0xff, 0xff]]
    );
    assert_eq!(
        stops(loaded.border().unfocused()),
        vec![[0x33, 0x33, 0x38, 0xff]]
    );
    assert_eq!(
        stops(loaded.border().urgent()),
        vec![[0xf7, 0x76, 0x8e, 0xff]]
    );
    assert_eq!(
        loaded.notify().background().channels(),
        [0x6b, 0x12, 0x12, 0xff]
    );
    assert_eq!(loaded.notify().text().channels(), [0xff, 0xff, 0xff, 0xff]);
    assert_eq!(
        loaded.notify().accent().channels(),
        [0xed, 0x45, 0x45, 0xff]
    );
    assert_eq!(loaded.notify().font(), "Monospace 10");
    assert_eq!(loaded.cursor().theme(), None);
    assert_eq!(loaded.cursor().size(), 24);
    assert!(!loaded.cursor().hide_on_key_press());
    assert_eq!(loaded.cursor().inactive_timeout(), None);
    assert!(!loaded.pointer().follow_focus());
    assert!(!loaded.pointer().hide_when_following());
    assert_eq!(
        loaded.pointer().follow_focus_behavior(),
        FollowFocusBehavior::Center
    );
    assert!(loaded.window_rules().is_empty());
    assert!(loaded.layer_rules().is_empty());
    assert_eq!(loaded.keyboard().repeat_delay(), 200);
    assert_eq!(loaded.keyboard().repeat_rate(), 25);
    assert!(loaded.keyboard().numlock());
    assert_eq!(loaded.input().global(), Default::default());
    assert!(loaded.input().rules().is_empty());
    let unique = loaded
        .bindings()
        .iter()
        .map(|binding| binding.sequence().to_vec())
        .collect::<HashSet<_>>();
    assert_eq!(unique.len(), loaded.bindings().len());
    assert!(loaded.window_rules().is_empty());
    assert_eq!(loaded.bindings().len(), 21);
    // the list is most needed when the configuration is what went wrong
    let show_bindings = BindingKey::new(
        BindingModifiers::new(false, true, false, true),
        key::KEY_slash,
    );
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(show_bindings)]
            && binding.action() == &BindingAction::ShowBindings
    }));
    let terminal_key = BindingKey::new(
        BindingModifiers::new(false, false, false, true),
        key::KEY_Return,
    );
    let terminal = loaded
        .bindings()
        .iter()
        .find(|binding| binding.sequence() == [BindingTrigger::Key(terminal_key)])
        .map(sweets_config::Binding::action);
    assert_eq!(terminal, Some(&BindingAction::LaunchTerminal));
    let quit_key = BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_q);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(quit_key)]
            && binding.action() == &BindingAction::Quit(sweets_config::QuitMode::Confirm)
    }));
    let reload_key = BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_r);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(reload_key)]
            && binding.action() == &BindingAction::ReloadConfig
    }));
    let dismiss_key = BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_e);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(dismiss_key)]
            && binding.action() == &BindingAction::DismissError
    }));
    let fullscreen_key =
        BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_f);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(fullscreen_key)]
            && binding.action() == &BindingAction::ToggleFullscreen
    }));
    let maximize_key = BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_f);
    assert!(
        loaded
            .bindings()
            .iter()
            .all(|binding| binding.sequence() != [BindingTrigger::Key(maximize_key)])
    );
    let minimize_key =
        BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_m);
    assert!(
        loaded
            .bindings()
            .iter()
            .all(|binding| binding.sequence() != [BindingTrigger::Key(minimize_key)])
    );
    let restore_key = BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_m);
    assert!(
        loaded
            .bindings()
            .iter()
            .all(|binding| binding.sequence() != [BindingTrigger::Key(restore_key)])
    );
    let shortcut_escape_key = BindingKey::new(
        BindingModifiers::new(false, false, false, true),
        key::KEY_Escape,
    );
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(shortcut_escape_key)]
            && binding.action() == &BindingAction::ToggleShortcutsInhibit
    }));
    let move_left_key =
        BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_h);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(move_left_key)]
            && binding.action() == &BindingAction::MoveDirection(Direction::Left)
    }));
    let resize_key = BindingKey::new(
        BindingModifiers::new(false, false, false, true),
        key::KEY_equal,
    );
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(resize_key)]
            && binding.action()
                == &BindingAction::ResizeFocused {
                    axis: ResizeAxis::Horizontal,
                    direction: ResizeDirection::Grow,
                }
    }));
    assert!(loaded.bindings().iter().all(|binding| {
        !matches!(
            binding.action(),
            BindingAction::FocusOutput(_)
                | BindingAction::MoveToOutput(_)
                | BindingAction::SwitchWorkspace { .. }
                | BindingAction::MoveToWorkspace(..)
        )
    }));
    Ok(())
}

#[test]
fn packaged_config_completes_default_workflow() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        Path::new("/packaged/sweets.lua"),
        include_bytes!("../../../config/sweets.lua"),
    )?;
    let unique = loaded
        .bindings()
        .iter()
        .map(|binding| binding.sequence().to_vec())
        .collect::<HashSet<_>>();

    let overview = BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_o);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(overview)]
            && binding.action() == &BindingAction::ToggleOverview(None)
    }));
    assert!(loaded.switch_bindings().is_empty());
    assert_eq!(loaded.general().workspace_count(), 10);
    assert_eq!(loaded.layout().cycle(), &sweets_config::LayoutKind::ALL);
    assert_eq!(loaded.layout().reorder_ratio().value(), 0.3);
    assert_eq!(loaded.window().corner_radius().corners(), [0; 4]);
    assert_eq!(loaded.special().dim().channels(), [0, 0, 0, 0xa6]);
    assert!(!loaded.special().blur());
    assert!(loaded.bindings().iter().any(|binding| {
        binding.action()
            == &BindingAction::ToggleSpecialWorkspace {
                name: SpecialName::default(),
                spawn: None,
            }
    }));
    assert!(loaded.bindings().iter().any(|binding| {
        binding.action() == &BindingAction::MoveToSpecialWorkspace(SpecialName::default())
    }));
    assert!(loaded.pointer().follow_focus());
    assert!(loaded.pointer().follow_workspace());
    assert!(loaded.pointer().follow_new_window());
    assert!(!loaded.pointer().follow_new_window_dialogs());
    assert!(!loaded.pointer().hide_when_following());
    assert_eq!(
        loaded.pointer().follow_focus_behavior(),
        FollowFocusBehavior::Remember
    );
    assert_eq!(unique.len(), loaded.bindings().len());

    let workspace_ten =
        BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_0);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(workspace_ten)]
            && binding.action()
                == &BindingAction::SwitchWorkspace {
                    number: 10,
                    spawn: None,
                }
    }));

    let keypad_resize = BindingKey::new(
        BindingModifiers::new(false, false, false, true),
        key::KEY_KP_Add,
    );
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(keypad_resize)]
            && binding.action()
                == &BindingAction::ResizeFocused {
                    axis: ResizeAxis::Horizontal,
                    direction: ResizeDirection::Grow,
                }
    }));
    let vertical_resize = BindingKey::new(
        BindingModifiers::new(false, true, false, true),
        key::KEY_equal,
    );
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(vertical_resize)]
            && binding.action()
                == &BindingAction::ResizeFocused {
                    axis: ResizeAxis::Vertical,
                    direction: ResizeDirection::Grow,
                }
    }));
    let vertical_keypad_resize = BindingKey::new(
        BindingModifiers::new(false, true, false, true),
        key::KEY_KP_Add,
    );
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(vertical_keypad_resize)]
            && binding.action()
                == &BindingAction::ResizeFocused {
                    axis: ResizeAxis::Vertical,
                    direction: ResizeDirection::Grow,
                }
    }));

    let clockwise = BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_r);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(clockwise)]
            && binding.action() == &BindingAction::CycleMasterPosition(CycleDirection::Next)
    }));
    let counterclockwise =
        BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_r);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(counterclockwise)]
            && binding.action() == &BindingAction::CycleMasterPosition(CycleDirection::Previous)
    }));
    let cycle_layout =
        BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_c);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(cycle_layout)]
            && binding.action() == &BindingAction::CycleLayout(CycleDirection::Next)
    }));
    let cycle_layout_reverse =
        BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_c);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(cycle_layout_reverse)]
            && binding.action() == &BindingAction::CycleLayout(CycleDirection::Previous)
    }));
    let reset_layout =
        BindingKey::new(BindingModifiers::new(false, false, true, false), key::KEY_r);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(reset_layout)]
            && binding.action() == &BindingAction::ResetLayout(LayoutResetScope::Current)
    }));
    let reset_all_layouts =
        BindingKey::new(BindingModifiers::new(false, true, true, false), key::KEY_r);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(reset_all_layouts)]
            && binding.action() == &BindingAction::ResetLayout(LayoutResetScope::All)
    }));

    let maximize = BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_f);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(maximize)]
            && binding.action() == &BindingAction::ToggleMaximize
    }));
    let minimize = BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_m);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(minimize)]
            && binding.action() == &BindingAction::Minimize
    }));
    let restore = BindingKey::new(BindingModifiers::new(false, true, false, true), key::KEY_m);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(restore)]
            && binding.action() == &BindingAction::RestoreMinimized
    }));
    Ok(())
}

#[test]
fn valid_lua_becomes_complete_owned_types() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br##"
            local master = 40
            for _ = 1, 2 do
                master = master + 5
            end

            sweets.general({
                background = "#123456CC",
                mod_key = "ALT",
                workspace_mode = "per_monitor",
                workspace_count = 5,
                workspace_move_follow = true,
                drag_center_cursor = false,
                drag_toggle_floating = true,
                workspace_back_and_forth = true,
                workspace_wrap = true,
                workspace_skip_empty = true,
                focus_direction_only_overlap = true,
                snap = { enabled = true, monitor_gap = 24, respect_gaps = true },
                resize_on_border = true,
                resize_border_grab = 12,
                render_unfocused_fps = 30,
                lid_switch = "none",
                power_key = "compositor",
                spawn_origin_placement = false,
                spawn_origin_timeout = 90,
            })
            sweets.layout({
                master = master,
                master_position = "right",
                master_count = 3,
                new_window = "stack",
                reorder_ratio = 0.6,
                floating_step = 24,
                gaps_step = 7,
                cycle = { "deck", "tile", "centered" },
            })
            sweets.gaps({
                inner = 12,
                outer = 20,
                smart = true,
            })
            sweets.border({
                width = 4,
                smart = true,
                focused = "#10203040",
                unfocused = "#506070",
                urgent = "#8090A0B0",
            })
            sweets.layout_style("tile", {
                border = { width = 0 },
                gaps = { inner = 3, smart = false },
                window = {
                    corner_radius = {
                        top_left = 1,
                        top_right = 2,
                        bottom_right = 3,
                        bottom_left = 4,
                    },
                },
            })
            sweets.layout_style("monocle", {
                border = { width = 6 },
                gaps = { outer = 0 },
                window = { corner_radius = 0 },
            })
            sweets.window({
                corner_radius = {
                    top_left = 4,
                    top_right = 8,
                    bottom_right = 12,
                    bottom_left = 16,
                },
            })
            sweets.cursor({
                theme = "Breeze_Snow",
                size = 32,
                hide_on_key_press = true,
                inactive_timeout = 30,
            })
            sweets.keyboard({
                rules = "evdev",
                model = "pc105",
                layout = "us,lv",
                variant = ",apostrophe",
                options = "grp:win_space_toggle",
                repeat_delay = 600,
                repeat_rate = 30,
                numlock = false,
            })
            sweets.input({
                natural_scroll = false,
                accel_speed = 0.0,
            })
            sweets.input("pointer", {
                left_handed = false,
            })
            sweets.input("touchpad", {
                tap = true,
                tap_drag = true,
                tap_drag_lock = false,
                natural_scroll = true,
                disable_while_typing = true,
            })
            sweets.input("name:ELAN", {
                accel_speed = -0.25,
                accel_profile = "flat",
                click_method = "clickfinger",
                tap_button_map = "lmr",
                disable_while_trackpointing = false,
                scroll_method = "edge",
                scroll_factor = 0.6,
            })
            sweets.input("mouse", {
                scroll_method = "on_button_down",
                scroll_button = "BTN_SIDE",
                scroll_button_lock = true,
            })
            sweets.input("name:Phantom", { enabled = false })
            sweets.input("name:Clevo", {
                enabled = "disabled_on_external_mouse",
                scroll_factor = { horizontal = 0.5 },
            })
            sweets.env("MOZ_ENABLE_WAYLAND", "1")
            sweets.exec_once({ "waybar" })
            sweets.exec_once({ "dunst", "--startup_notification", "false" })
            sweets.monitor("DP-1", {
                position = { -2560, 0 },
                mode = { 2560, 1440 },
                refresh_hz = 143.997,
                scale = 1.5,
                transform = "flipped-270",
                enabled = true,
                adaptive_sync = true,
            })
            sweets.monitor("eDP-1", {
                position = { 0, 320 },
                enabled = false,
                gaps = { inner = 4, outer = { left = 2 } },
                struts = { top = 0 },
            })
            sweets.workspace(1, { monitor = "eDP-1" })
            sweets.workspace(4, { monitor = "DP-1" })
            sweets.workspace(6, {
                layout = "monocle",
                border = { width = 0 },
                window = { corner_radius = 0 },
            })
        "##,
    )?;

    assert_eq!(
        loaded.general().background().clear_color().channels(),
        [0x12, 0x34, 0x56, 0xcc]
    );
    assert_eq!(loaded.general().mod_key(), ModKey::Alt);
    assert_eq!(loaded.general().workspace_mode(), WorkspaceMode::PerMonitor);
    assert_eq!(loaded.general().workspace_count(), 5);
    assert!(loaded.general().workspace_move_follow());
    assert!(!loaded.general().drag_center_cursor());
    assert!(loaded.general().drag_toggle_floating());
    assert!(loaded.general().workspace_back_and_forth());
    assert!(loaded.general().workspace_wrap());
    assert!(loaded.general().workspace_skip_empty());
    assert!(loaded.general().focus_direction_only_overlap());
    assert!(loaded.general().snap().enabled());
    assert_eq!(loaded.general().snap().monitor_gap(), 24);
    assert!(loaded.general().border_resize().enabled());
    assert_eq!(loaded.general().border_resize().grab(), 12);
    assert_eq!(loaded.general().render_unfocused_fps().value(), 30);
    assert!(!loaded.general().lid_switch().disables_panel());
    assert!(loaded.general().power_key().inhibits_system());
    // off wins over the timeout it keeps, so a timeout alone never enables it
    assert_eq!(loaded.general().spawn_origin().timeout(), None);
    // an omitted field keeps its authoritative default rather than collapsing
    // to zero: these are independent switches, not the sides of one margin
    assert_eq!(loaded.general().snap().window_gap(), 10);
    assert!(loaded.general().snap().respect_gaps());
    assert_eq!(loaded.layout().master_percent(), 50);
    assert_eq!(loaded.layout().master_position(), MasterPosition::Right);
    assert_eq!(loaded.layout().master_count().get(), 3);
    assert_eq!(loaded.layout().new_window(), NewWindowPlacement::Stack);
    assert_eq!(loaded.layout().reorder_ratio().value(), 0.6);
    assert_eq!(loaded.layout().floating_step(), 24);
    assert_eq!(loaded.layout().gaps_step(), 7);
    assert_eq!(
        loaded.layout().cycle(),
        [
            sweets_config::LayoutKind::Deck,
            sweets_config::LayoutKind::Tile,
            sweets_config::LayoutKind::Centered,
        ]
    );
    assert_eq!(loaded.gaps().inner(), 12);
    assert_eq!(loaded.gaps().outer(), Edges::uniform(20));
    assert!(loaded.gaps().smart());
    assert_eq!(loaded.border().width(), 4);
    assert!(loaded.border().smart());
    assert_eq!(
        loaded
            .layout_styles()
            .get(LayoutKind::Tile)
            .border()
            .width(),
        Some(0)
    );
    assert_eq!(
        loaded
            .layout_styles()
            .get(LayoutKind::Monocle)
            .border()
            .width(),
        Some(6)
    );
    assert_eq!(
        loaded
            .layout_styles()
            .get(LayoutKind::Grid)
            .border()
            .width(),
        None
    );
    assert_eq!(
        loaded.layout_styles().get(LayoutKind::Tile).gaps().inner(),
        Some(3)
    );
    assert_eq!(
        loaded.layout_styles().get(LayoutKind::Tile).gaps().outer(),
        None
    );
    assert_eq!(
        loaded.layout_styles().get(LayoutKind::Tile).gaps().smart(),
        Some(false)
    );
    assert_eq!(
        loaded
            .layout_styles()
            .get(LayoutKind::Monocle)
            .gaps()
            .outer(),
        Some(Edges::default())
    );
    assert_eq!(
        loaded
            .layout_styles()
            .get(LayoutKind::Tile)
            .window()
            .corner_radius()
            .map(CornerRadius::corners),
        Some([1, 2, 3, 4])
    );
    assert_eq!(
        loaded
            .layout_styles()
            .get(LayoutKind::Monocle)
            .window()
            .corner_radius()
            .map(CornerRadius::corners),
        Some([0; 4])
    );
    assert_eq!(
        loaded
            .layout_styles()
            .get(LayoutKind::Grid)
            .window()
            .corner_radius(),
        None
    );
    assert_eq!(loaded.window().corner_radius().corners(), [4, 8, 12, 16]);
    assert_eq!(
        stops(loaded.border().focused()),
        vec![[0x10, 0x20, 0x30, 0x40]]
    );
    assert_eq!(
        stops(loaded.border().unfocused()),
        vec![[0x50, 0x60, 0x70, 0xff]]
    );
    assert_eq!(
        stops(loaded.border().urgent()),
        vec![[0x80, 0x90, 0xa0, 0xb0]]
    );
    assert_eq!(loaded.cursor().theme(), Some("Breeze_Snow"));
    assert_eq!(loaded.cursor().size(), 32);
    assert!(loaded.cursor().hide_on_key_press());
    assert_eq!(
        loaded.cursor().inactive_timeout(),
        Some(Duration::from_secs(30))
    );
    assert_eq!(loaded.keyboard().rules(), "evdev");
    assert_eq!(loaded.keyboard().model(), "pc105");
    assert_eq!(loaded.keyboard().layout(), "us,lv");
    assert_eq!(loaded.keyboard().variant(), ",apostrophe");
    assert_eq!(loaded.keyboard().options(), "grp:win_space_toggle");
    assert_eq!(loaded.keyboard().repeat_delay(), 600);
    assert_eq!(loaded.keyboard().repeat_rate(), 30);
    assert!(!loaded.keyboard().numlock());
    let elan = loaded
        .input()
        .resolve("Elan Precision Touchpad", true, true);
    assert_eq!(
        elan.matched_selectors(),
        [
            InputSelector::Pointer,
            InputSelector::Touchpad,
            InputSelector::Name("name:ELAN".to_owned()),
        ]
    );
    assert_eq!(elan.settings().tap(), Some(true));
    assert_eq!(elan.settings().tap_drag(), Some(true));
    assert_eq!(elan.settings().tap_drag_lock(), Some(false));
    assert_eq!(elan.settings().natural_scroll(), Some(true));
    assert_eq!(elan.settings().left_handed(), Some(false));
    assert_eq!(elan.settings().disable_while_typing(), Some(true));
    assert_eq!(
        elan.settings().accel_speed().map(|speed| speed.as_f64()),
        Some(-0.25)
    );
    assert_eq!(elan.settings().accel_profile(), Some(AccelProfile::Flat));
    assert_eq!(
        elan.settings().click_method(),
        Some(ClickMethod::Clickfinger)
    );
    assert_eq!(
        elan.settings().tap_button_map(),
        Some(TapButtonMap::LeftMiddleRight)
    );
    assert_eq!(elan.settings().disable_while_trackpointing(), Some(false));
    assert_eq!(elan.settings().scroll_method(), Some(ScrollMethod::Edge));
    let elan_factor = elan
        .settings()
        .scroll_factor()
        .expect("the ELAN rule sets a scroll factor");
    assert_eq!(elan_factor.horizontal().as_f64(), 0.6);
    assert_eq!(
        elan_factor.vertical().as_f64(),
        0.6,
        "a bare number scales both axes"
    );
    assert_eq!(elan.settings().enabled(), None);
    let trackball = loaded.input().resolve("Logitech Trackball", true, false);
    assert_eq!(
        trackball.settings().scroll_method(),
        Some(ScrollMethod::OnButtonDown)
    );
    assert_eq!(
        trackball.settings().scroll_button().map(ScrollButton::code),
        Some(0x113)
    );
    assert_eq!(trackball.settings().scroll_button_lock(), Some(true));
    assert_eq!(trackball.settings().scroll_factor(), None);
    let phantom = loaded.input().resolve("Phantom Pointer", true, false);
    assert_eq!(phantom.settings().enabled(), Some(InputEnabled::Disabled));
    let clevo = loaded.input().resolve("Clevo Touchpad", true, true);
    assert_eq!(
        clevo.settings().enabled(),
        Some(InputEnabled::DisabledOnExternalMouse)
    );
    let clevo_factor = clevo
        .settings()
        .scroll_factor()
        .expect("the Clevo rule sets a scroll factor");
    assert_eq!(clevo_factor.horizontal().as_f64(), 0.5);
    assert_eq!(
        clevo_factor.vertical().as_f64(),
        1.0,
        "an omitted axis is left unscaled"
    );
    assert_eq!(loaded.environment().len(), 1);
    assert_eq!(loaded.environment()[0].name(), "MOZ_ENABLE_WAYLAND");
    assert_eq!(loaded.environment()[0].value(), Some("1"));
    assert_eq!(loaded.startup_commands().len(), 2);
    assert_eq!(loaded.startup_commands()[0].argv(), ["waybar"]);
    assert_eq!(
        loaded.startup_commands()[1].argv(),
        ["dunst", "--startup_notification", "false"]
    );
    assert_eq!(loaded.monitor_rules().len(), 2);
    assert_eq!(loaded.monitor_rules()[0].connector(), Some("DP-1"));
    assert_eq!(
        loaded.monitor_rules()[0].position(),
        Some(&MonitorPosition::Absolute((-2560, 0)))
    );
    let mode = loaded.monitor_rules()[0].mode().expect("configured mode");
    let mode = mode
        .exact()
        .unwrap_or_else(|| panic!("mode must be an exact size"));
    assert_eq!((mode.width(), mode.height()), (2560, 1440));
    assert_eq!(
        loaded.monitor_rules()[0]
            .refresh()
            .expect("configured refresh")
            .millihertz(),
        143_997
    );
    assert_eq!(
        loaded.monitor_rules()[0]
            .scale()
            .expect("configured scale")
            .fixed()
            .expect("fixed scale")
            .units(),
        180
    );
    assert_eq!(
        loaded.monitor_rules()[0].transform(),
        Some(MonitorTransform::Flipped270)
    );
    assert_eq!(loaded.monitor_rules()[0].enabled(), Some(true));
    assert_eq!(
        loaded.monitor_rules()[0].adaptive_sync(),
        Some(AdaptiveSyncMode::Always)
    );
    assert_eq!(loaded.monitor_rules()[1].connector(), Some("eDP-1"));
    assert_eq!(
        loaded.monitor_rules()[1].position(),
        Some(&MonitorPosition::Absolute((0, 320)))
    );
    assert_eq!(loaded.monitor_rules()[1].enabled(), Some(false));
    assert_eq!(loaded.monitor_rules()[1].adaptive_sync(), None);
    let panel = loaded.monitor_rules()[1].style();
    assert_eq!(panel.gaps().inner(), Some(4));
    let outer = panel.gaps().outer().unwrap_or_default();
    assert_eq!((outer.top(), outer.left(), outer.right()), (0, 2, 0));
    assert_eq!(panel.gaps().smart(), None);
    assert_eq!(panel.border().width(), None);
    assert_eq!(loaded.monitor_rules()[1].struts(), Some(Edges::default()));
    assert_eq!(loaded.monitor_rules()[0].struts(), None);
    assert!(loaded.monitor_rules()[0].style().is_empty());
    assert_eq!(loaded.workspace_rules().len(), 3);
    assert_eq!(loaded.workspace_rules()[0].number(), 1);
    assert_eq!(
        loaded.workspace_rules()[0]
            .monitors()
            .first()
            .and_then(sweets_config::MonitorSelector::connector),
        Some("eDP-1")
    );
    assert_eq!(loaded.workspace_rules()[1].number(), 4);
    assert_eq!(
        loaded.workspace_rules()[1]
            .monitors()
            .first()
            .and_then(sweets_config::MonitorSelector::connector),
        Some("DP-1")
    );
    let sixth = &loaded.workspace_rules()[2];
    assert!(sixth.monitors().is_empty());
    assert_eq!(sixth.layout(), Some(LayoutKind::Monocle));
    assert_eq!(sixth.style().border().width(), Some(0));
    assert!(sixth.style().window().corner_radius().is_some());
    assert_eq!(sixth.style().gaps(), Default::default());
    Ok(())
}

#[test]
fn monitor_positions_accept_relative_selectors_and_reject_cycles() {
    let config = load_source(
        source(),
        br#"
        sweets.monitor("DP-2", {
            position = { right_of = { make = "DEL", serial = "A" }, align = "center" },
        })
    "#,
    )
    .expect("relative monitor position");
    let Some(MonitorPosition::Relative {
        anchor: MonitorSelector::Description(anchor),
        direction: Direction::Right,
        align: MonitorAlignment::Center,
    }) = config.monitor_rules()[0].position()
    else {
        panic!("typed relative monitor position")
    };
    assert_eq!((anchor.make(), anchor.serial()), (Some("DEL"), Some("A")));

    let invalid: &[(&[u8], &str)] = &[
        (
            br#"sweets.monitor("A", { position = { left_of = "A" } })"#,
            "cannot reference itself",
        ),
        (
            br#"
            sweets.monitor("A", { position = { right_of = "B" } })
            sweets.monitor("B", { position = { left_of = "A" } })
        "#,
            "monitor position cycle: A -> B -> A",
        ),
        (
            br#"sweets.monitor("A", { position = { right_of = "B", below = "C" } })"#,
            "exactly one direction",
        ),
        (
            br#"sweets.monitor("A", { position = { right_of = "B", align = "middle" } })"#,
            "align must be",
        ),
        (
            br#"sweets.monitor("A", { position = { right_of = "*" } })"#,
            "cannot reference the fallback rule",
        ),
        (
            br#"sweets.monitor("*", { position = { right_of = "B" } })"#,
            "fallback monitor rule may not set",
        ),
    ];
    for &(text, expected) in invalid {
        let error = load_source(source(), text).expect_err("invalid monitor position");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn workspace_monitor_accepts_selectors_and_validates_ordered_preferences() {
    let configured = load_source(
        source(),
        br#"sweets.workspace(2, { monitor = { make = "DEL", serial = "B" } })"#,
    )
    .expect("description pin is valid");
    assert!(matches!(
        configured.workspace_rules()[0].monitors().first(),
        Some(MonitorSelector::Description(description))
            if description.make() == Some("DEL") && description.serial() == Some("B")
    ));
    assert!(load_source(source(), br#"sweets.workspace(2, { monitor = {} })"#).is_err());
    let ordered = load_source(
        source(),
        br#"sweets.workspace(2, { monitor = {
        { serial = "B", make = "DEL" }, "eDP-1"
    } })"#,
    )
    .expect("ordered monitor choices");
    assert!(matches!(ordered.workspace_rules()[0].monitors(),
        [MonitorSelector::Description(_), MonitorSelector::Connector(name)] if name == "eDP-1"));
    for invalid in [
        r#"{ "DP-1", make = "DEL" }"#,
        r#"{ [2] = "DP-1" }"#,
        r#"{ [0] = "DP-1" }"#,
        r#"{ [9] = "DP-1" }"#,
        r#"{ "DP-1", "DP-1" }"#,
        r#"{ {make="DEL", serial="A"}, {serial="A", make="DEL"} }"#,
        r#"{ {} }"#,
        r#"{ { "DP-1" } }"#,
        r#"{ true }"#,
    ] {
        let source_text = format!("sweets.workspace(2, {{ monitor = {invalid} }})");
        let error = load_source(source(), source_text.as_bytes()).expect_err("invalid choices");
        assert!(error.to_string().contains("workspace 2 monitor"), "{error}");
    }
}

#[test]
fn schema_rejects_unknown_invalid_and_duplicate_values() {
    let cases: &[&[u8]] = &[
        br#"sweets.general({ typo = true })"#,
        br#"sweets.general({ workspace_mode = "per-output" })"#,
        br#"sweets.general({ workspace_mode = true })"#,
        br#"sweets.general({ workspace_count = 0 })"#,
        br#"sweets.general({ workspace_count = 11 })"#,
        br#"sweets.general({ workspace_count = 5.5 })"#,
        br#"sweets.general({ workspace_move_follow = 1 })"#,
        br#"sweets.general({ drag_center_cursor = 1 })"#,
        br#"sweets.general({ drag_toggle_floating = 1 })"#,
        br#"sweets.general({ drag_toggle_floating = "true" })"#,
        br#"sweets.general({ snap = true })"#,
        br#"sweets.general({ snap = { enabled = 1 } })"#,
        br#"sweets.general({ snap = { monitor_gap = -1 } })"#,
        br#"sweets.general({ snap = { window_gap = 257 } })"#,
        br#"sweets.general({ snap = { window_gap = 10.5 } })"#,
        br#"sweets.general({ snap = { respect_gaps = "yes" } })"#,
        br#"sweets.general({ snap = { enable = true } })"#,
        br#"sweets.general({ workspace_back_and_forth = 1 })"#,
        br#"sweets.general({ workspace_wrap = 1 })"#,
        br#"sweets.general({ workspace_skip_empty = 1 })"#,
        br#"sweets.general({ focus_direction_only_overlap = 1 })"#,
        br#"sweets.general({ focus_direction_only_overlap = "true" })"#,
        br#"sweets.general({ exit_cover_on_open = true })"#,
        br#"sweets.general({ exit_cover_on_open = { maximized = "true" } })"#,
        br#"sweets.general({ exit_cover_on_open = { fullscreen = 1 } })"#,
        br#"sweets.general({ exit_cover_on_open = { maximize = true } })"#,
        br#"sweets.general({ resize_on_border = 1 })"#,
        br#"sweets.general({ resize_border_grab = -1 })"#,
        br#"sweets.general({ resize_border_grab = 65 })"#,
        br#"sweets.general({ resize_border_grab = 8.5 })"#,
        br#"sweets.general({ resize_border_grab = "8" })"#,
        // the cap is enforced rather than advisory: a value outside it would
        // make this an unbounded wake-up, which is the one thing it must not be
        // `true` names no colour, so it is not a way to turn the hint on
        br#"sweets.general({ insert_hint = true })"#,
        br#"sweets.general({ insert_hint = "purple" })"#,
        br#"sweets.general({ insert_hint = 1 })"#,
        br#"sweets.general({ render_unfocused_fps = 0 })"#,
        br#"sweets.general({ render_unfocused_fps = 61 })"#,
        br#"sweets.general({ render_unfocused_fps = 15.5 })"#,
        br#"sweets.general({ render_unfocused_fps = "15" })"#,
        br#"sweets.general({ lid_switch = "off" })"#,
        br#"sweets.general({ lid_switch = false })"#,
        br#"sweets.general({ power_key = "logind" })"#,
        br#"sweets.general({ power_key = false })"#,
        br#"sweets.general({ spawn_origin_placement = "yes" })"#,
        br#"sweets.general({ spawn_origin_timeout = 0 })"#,
        br#"sweets.general({ spawn_origin_timeout = 601 })"#,
        br#"sweets.general({ spawn_origin_timeout = 1.5 })"#,
        br#"sweets.layout({ master = "50" })"#,
        br#"sweets.layout({ master = 91 })"#,
        br#"sweets.layout({ master_count = 0 })"#,
        br#"sweets.layout({ master_count = 17 })"#,
        br#"sweets.layout({ master_count = 1.5 })"#,
        br#"sweets.layout({ master_count = "2" })"#,
        br#"sweets.layout({ master_position = true })"#,
        br#"sweets.layout({ master_position = "center" })"#,
        br#"sweets.layout({ new_window = true })"#,
        br#"sweets.layout({ new_window = "top" })"#,
        br#"sweets.layout({ new_window = "before_focused" })"#,
        br#"sweets.layout({ reorder_ratio = "soon" })"#,
        br#"sweets.layout({ reorder_ratio = 0.09 })"#,
        br#"sweets.layout({ reorder_ratio = 0.91 })"#,
        br#"sweets.layout({ reorder_ratio = 0 / 0 })"#,
        br#"sweets.layout({ floating_step = 0 })"#,
        br#"sweets.layout({ floating_step = 1025 })"#,
        br#"sweets.layout({ floating_step = 24.5 })"#,
        br#"sweets.layout({ floating_step = "24" })"#,
        br#"sweets.layout({ gaps_step = 0 })"#,
        br#"sweets.layout({ gaps_step = 4097 })"#,
        br#"sweets.layout({ gaps_step = 7.5 })"#,
        br#"sweets.layout({ gaps_step = "7" })"#,
        br#"sweets.layout({ cycle = "tile" })"#,
        br#"sweets.layout({ cycle = {} })"#,
        br#"sweets.layout({ cycle = { "tile", "tile" } })"#,
        br#"sweets.layout({ cycle = { "tile", "diagonal" } })"#,
        br#"sweets.layout({ cycle = { "tile", true } })"#,
        br#"sweets.layout({ cycle = { [2] = "tile" } })"#,
        br#"sweets.layout({ cycle = { tile = "tile" } })"#,
        br#"sweets.layout_style()"#,
        br#"sweets.layout_style("tile")"#,
        br#"sweets.layout_style("tile", {}, true)"#,
        br#"sweets.layout_style(true, { border = { width = 1 } })"#,
        br#"sweets.layout_style("diagonal", { border = { width = 1 } })"#,
        br#"sweets.layout_style("tile", true)"#,
        br#"sweets.layout_style("tile", {})"#,
        br#"sweets.layout_style("tile", { typo = {} })"#,
        br#"sweets.layout_style("tile", { border = true })"#,
        br#"sweets.layout_style("tile", { border = {} })"#,
        br#"sweets.layout_style("tile", { border = { width = -1 } })"#,
        br#"sweets.layout_style("tile", { border = { width = 65 } })"#,
        br#"sweets.layout_style("tile", { border = { width = 1.5 } })"#,
        br#"sweets.layout_style("tile", { border = { typo = 1 } })"#,
        br#"sweets.layout_style("tile", { gaps = true })"#,
        br#"sweets.layout_style("tile", { gaps = {} })"#,
        br#"sweets.layout_style("tile", { gaps = { inner = -1 } })"#,
        br#"sweets.layout_style("tile", { gaps = { inner = 4097 } })"#,
        br#"sweets.layout_style("tile", { gaps = { outer = 1.5 } })"#,
        br#"sweets.layout_style("tile", { gaps = { smart = 1 } })"#,
        br#"sweets.layout_style("tile", { gaps = { typo = 1 } })"#,
        br#"sweets.layout_style("tile", { window = true })"#,
        br#"sweets.layout_style("tile", { window = {} })"#,
        br#"sweets.layout_style("tile", { window = { corner_radius = -1 } })"#,
        br#"sweets.layout_style("tile", { window = { corner_radius = 1025 } })"#,
        br#"sweets.layout_style("tile", { window = { corner_radius = 1.5 } })"#,
        br#"sweets.layout_style("tile", { window = { corner_radius = { top_left = 1, top_right = 2, bottom_right = 3, bottom_left = 4, middle = 5 } } })"#,
        br#"sweets.layout_style("tile", { window = { corner_radius = { 1, 2, 3, 4 } } })"#,
        br#"sweets.layout_style("tile", { window = { typo = 1 } })"#,
        br#"sweets.layout_style("tile", { border = { width = 1 } }); sweets.layout_style("TILE", { border = { width = 2 } })"#,
        br#"sweets.gaps({ inner = -1 })"#,
        br#"sweets.gaps({ outer = 4097 })"#,
        br#"sweets.gaps({ smart = 1 })"#,
        br#"sweets.gaps({ typo = 8 })"#,
        br#"sweets.gaps({}); sweets.gaps({})"#,
        br#"sweets.border({ width = -1 })"#,
        br#"sweets.border({ width = 65 })"#,
        br#"sweets.border({ smart = 1 })"#,
        br##"sweets.border({ focused = "C27AFF" })"##,
        br##"sweets.border({ unfocused = "#12345" })"##,
        br##"sweets.border({ urgent = "#GG0000" })"##,
        br#"sweets.border({ focused = {} })"#,
        br##"sweets.border({ focused = { "#112233", angle = -1 } })"##,
        br##"sweets.border({ focused = { "#112233", angle = 360 } })"##,
        br##"sweets.border({ focused = { "#112233", angle = 45.5 } })"##,
        br##"sweets.border({ focused = { "#112233", typo = 1 } })"##,
        br##"sweets.border({ focused = { "#112233", 7 } })"##,
        br##"sweets.border({ focused = { [1] = "#112233", [3] = "#445566" } })"##,
        br##"sweets.border({ focused = { "#1", "#2", "#3", "#4", "#5", "#6", "#7", "#8", "#9" } })"##,
        br#"sweets.border({ typo = true })"#,
        br#"sweets.border({}); sweets.border({})"#,
        br#"sweets.window({ corner_radius = -1 })"#,
        br#"sweets.window({ corner_radius = 1025 })"#,
        br#"sweets.window({ corner_radius = 1.5 })"#,
        br#"sweets.window({ corner_radius = { top_left = 1, top_right = 2, bottom_right = 3, bottom_left = 4, middle = 5 } })"#,
        br#"sweets.window({ corner_radius = { 1, 2, 3, 4 } })"#,
        br#"sweets.window({ corner_radius = { top_left = -1, top_right = 2, bottom_right = 3, bottom_left = 4 } })"#,
        br#"sweets.window({ corner_radius = { top_left = 1, top_right = 2.5, bottom_right = 3, bottom_left = 4 } })"#,
        br#"sweets.window({ corner_radius = { top_left = 1, top_right = 2, bottom_right = 1025, bottom_left = 4 } })"#,
        br#"sweets.window({ typo = 12 })"#,
        br#"sweets.window({}); sweets.window({})"#,
        br#"sweets.cursor({ theme = "" })"#,
        br#"sweets.cursor({ theme = "../Adwaita" })"#,
        br#"sweets.cursor({ size = 7 })"#,
        br#"sweets.cursor({ size = 129 })"#,
        br#"sweets.cursor({ hide_on_key_press = 1 })"#,
        br#"sweets.cursor({ inactive_timeout = -1 })"#,
        br#"sweets.cursor({ inactive_timeout = 3601 })"#,
        br#"sweets.cursor({ inactive_timeout = 2.5 })"#,
        br#"sweets.cursor({ typo = 24 })"#,
        br#"sweets.cursor({}); sweets.cursor({})"#,
        br#"sweets.keyboard({ layout = "\0" })"#,
        br#"sweets.keyboard({ numlock = 1 })"#,
        br#"sweets.input({}); sweets.input({})"#,
        br#"sweets.input("trackball", {})"#,
        br#"sweets.input("name:", {})"#,
        br#"sweets.input("pointer")"#,
        br#"sweets.input("pointer", {}, {})"#,
        br#"sweets.input({ natural_scroll = 1 })"#,
        br#"sweets.input({ accel_speed = -1.1 })"#,
        br#"sweets.input({ accel_speed = 0/0 })"#,
        br#"sweets.input({ accel_speed = 1/0 })"#,
        br#"sweets.input({ accel_profile = "linear" })"#,
        br#"sweets.input({ enabled = "no" })"#,
        br#"sweets.input({ scroll_factor = 0 })"#,
        br#"sweets.input({ scroll_factor = -1 })"#,
        br#"sweets.input({ scroll_factor = 10.5 })"#,
        br#"sweets.input({ scroll_factor = 0/0 })"#,
        br#"sweets.input({ enabled = "disabled" })"#,
        br#"sweets.input({ enabled = "DISABLED_ON_EXTERNAL_MOUSE" })"#,
        br#"sweets.input({ scroll_factor = { horizontal = 0 } })"#,
        br#"sweets.input({ scroll_factor = { diagonal = 1.0 } })"#,
        br#"sweets.input({ scroll_factor = { 0.5, 0.5 } })"#,
        br#"sweets.bind("MOD+F1", "toggle_input")"#,
        br#"sweets.bind("MOD+F1", "toggle_input", "trackball")"#,
        br#"sweets.bind("MOD+F1", "toggle_input", "name:")"#,
        br#"sweets.bind("MOD+F1", "keyboard_layout")"#,
        br#"sweets.bind("MOD+F1", "keyboard_layout", "first")"#,
        br#"sweets.bind("MOD+F1", "keyboard_layout", 0)"#,
        br#"sweets.bind("MOD+F1", "keyboard_layout", 5)"#,
        br#"sweets.bind("MOD+F1", "keyboard_layout", 1.5)"#,
        br#"sweets.bind("MOD+F1", "keyboard_layout", { "next" })"#,
        br#"sweets.input({ scroll_method = "wheel" })"#,
        br#"sweets.input({ scroll_button = "BTN_NOPE" })"#,
        br#"sweets.input({ scroll_button = 274 })"#,
        br#"sweets.input({ scroll_button = "SUPER+BTN_MIDDLE" })"#,
        br#"sweets.input({ click_method = "areas" })"#,
        br#"sweets.input({ tap_button_map = "rml" })"#,
        br#"sweets.input("mouse", { scroll_method = "two_finger" })"#,
        br#"sweets.input("mouse", { click_method = "clickfinger" })"#,
        br#"sweets.input("mouse", { tap_button_map = "lmr" })"#,
        br#"sweets.input("mouse", { disable_while_trackpointing = true })"#,
        br#"sweets.input("mouse", { tap = true })"#,
        br#"sweets.input({ typo = true })"#,
        br#"sweets.general({}); sweets.general({})"#,
        br#"sweets.keyboard({ [1] = "us" })"#,
        br#"sweets.env("", "value")"#,
        br#"sweets.env("1INVALID", "value")"#,
        br#"sweets.env("HAS-DASH", "value")"#,
        br#"sweets.env("WAYLAND_DISPLAY", "wrong")"#,
        br#"sweets.env("NAME", "one"); sweets.env("NAME", "two")"#,
        br#"sweets.env("NAME")"#,
        br#"sweets.unset_env()"#,
        br#"sweets.unset_env("NAME", "extra")"#,
        br#"sweets.unset_env(nil)"#,
        br#"sweets.unset_env(false)"#,
        br#"sweets.unset_env("HAS-DASH")"#,
        br#"sweets.unset_env("DISPLAY")"#,
        br#"sweets.unset_env("NAME"); sweets.unset_env("NAME")"#,
        br#"sweets.env("NAME", "one"); sweets.unset_env("NAME")"#,
        br#"sweets.unset_env("NAME"); sweets.env("NAME", "one")"#,
        br#"sweets.exec_once("waybar")"#,
        br#"sweets.exec_once({})"#,
        br#"sweets.exec_once({ "waybar" }, { "dunst" })"#,
        br#"sweets.monitor("", { position = { 0, 0 } })"#,
        br#"sweets.monitor("DP-1", {})"#,
        br#"sweets.monitor("DP-1", { position = { 0 } })"#,
        br#"sweets.monitor("DP-1", { position = { 0, "0" } })"#,
        br#"sweets.monitor("DP-1", { position = { 0, 0 }, typo = true })"#,
        br#"sweets.monitor("DP-1", { mode = { 0, 1080 } })"#,
        br#"sweets.monitor("DP-1", { mode = { 1920, 16385 } })"#,
        br#"sweets.monitor("DP-1", { mode = { 1920 } })"#,
        br#"sweets.monitor("DP-1", { refresh_hz = 60 })"#,
        br#"sweets.monitor("DP-1", { mode = { 1920, 1080 }, refresh_hz = 0 })"#,
        br#"sweets.monitor("DP-1", { mode = { 1920, 1080 }, refresh_hz = 1001 })"#,
        br#"sweets.monitor("DP-1", { mode = { 1920, 1080 }, refresh_hz = 0/0 })"#,
        br#"sweets.monitor("DP-1", { mode = { 1920, 1080 }, refresh_hz = 1/0 })"#,
        br#"sweets.monitor("DP-1", { scale = 0 })"#,
        br#"sweets.monitor("DP-1", { scale = 16.1 })"#,
        br#"sweets.monitor("DP-1", { scale = 0/0 })"#,
        br#"sweets.monitor("DP-1", { scale = 1/0 })"#,
        br#"sweets.monitor("DP-1", { scale = 1.31 })"#,
        br#"sweets.monitor("DP-1", { scale = "1.5" })"#,
        br#"sweets.monitor("DP-1", { transform = "clockwise" })"#,
        br#"sweets.monitor("DP-1", { transform = 90 })"#,
        br#"sweets.monitor("DP-1", { enabled = 1 })"#,
        br#"sweets.monitor("DP-1", { adaptive_sync = "yes" })"#,
        br#"sweets.monitor("DP-1", { position = { 0, 0 } }); sweets.monitor("DP-1", { position = { 1, 0 } })"#,
        br#"sweets.monitor("DP-1", { scale = "automatic" })"#,
        br#"sweets.monitor("DP-1", { scale = true })"#,
        br#"sweets.monitor("DP-1", { background = "101018" })"#,
        br##"sweets.monitor("DP-1", { background = "#10101" })"##,
        br#"sweets.monitor("DP-1", { background = 0x101018 })"#,
        br#"sweets.monitor("DP-1", { focus_at_startup = "yes" })"#,
        br#"sweets.monitor("DP-1", { mode = "highest_resolution" })"#,
        br#"sweets.monitor("DP-1", { mode = true })"#,
        // a keyword ranks the whole list, so a refresh beside it is ambiguous
        br#"sweets.monitor("DP-1", { mode = "highest", refresh_hz = 60 })"#,
        br#"sweets.monitor("DP-1", { mode = "highest_refresh", refresh_hz = 60 })"#,
        br#"sweets.monitor({}, { scale = 1.5 })"#,
        br#"sweets.monitor({ make = "" }, { scale = 1.5 })"#,
        br#"sweets.monitor({ make = 1 }, { scale = 1.5 })"#,
        br#"sweets.monitor({ vendor = "GSM" }, { scale = 1.5 })"#,
        br#"sweets.monitor({ make = "GSM" }, {})"#,
        br#"sweets.monitor({ make = "GSM" }, { scale = 1.5 }); sweets.monitor({ make = "GSM" }, { scale = 2.0 })"#,
        br#"sweets.workspace(0, { monitor = "DP-1" })"#,
        br#"sweets.workspace(1, {})"#,
        br#"sweets.workspace(1, { monitor = "" })"#,
        br#"sweets.workspace(1, { monitor = "DP-1", typo = true })"#,
        br#"sweets.workspace(1, { monitor = "DP-1" }); sweets.workspace(1, { monitor = "DP-2" })"#,
        br#"sweets.workspace(1, { layout = "diagonal" })"#,
        br#"sweets.workspace(1, { gaps = {} })"#,
        br#"sweets.workspace(1, { gaps = { inner = -1 } })"#,
        br#"sweets.workspace(1, { border = { width = 65 } })"#,
        br#"sweets.workspace(1, { struts = { top = 4 } })"#,
        br#"sweets.monitor("DP-1", { gaps = { typo = 1 } })"#,
        br#"sweets.monitor("DP-1", { struts = { top = -1 } })"#,
        br#"sweets.monitor("DP-1", { window = true })"#,
    ];

    for case in cases {
        let result = load_source(source(), case);
        let Err(error) = result else {
            panic!("invalid schema case unexpectedly passed");
        };
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
        assert_eq!(error.path(), Some(source()));
        assert!(error.to_string().len() < 1_024);
        assert!(!error.to_string().contains("stack traceback"));
    }
}

#[test]
fn reorder_ratio_accepts_inclusive_bounds_and_has_a_compatible_default()
-> Result<(), sweets_config::ConfigError> {
    assert_eq!(Config::default().layout().reorder_ratio().value(), 0.3);
    let minimum = load_source(source(), br#"sweets.layout({ reorder_ratio = 0.1 })"#)?;
    let maximum = load_source(source(), br#"sweets.layout({ reorder_ratio = 0.9 })"#)?;
    assert_eq!(minimum.layout().reorder_ratio().value(), 0.1);
    assert_eq!(maximum.layout().reorder_ratio().value(), 0.9);
    Ok(())
}

#[test]
fn emergency_bindings_can_be_replaced() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.general({ mod_key = "ALT" })
            sweets.unbind("MOD+Return")
            sweets.bind("MOD+q", "spawn", { "alacritty", "--class", "daily" })
            sweets.bind("SUPER+Q", "close")
            sweets.bind("MOD+1", "workspace_move", 10)
            sweets.bind("MOD+i", "toggle_shortcuts_inhibit")
        "#,
    )?;

    let alt_return = BindingKey::new(
        BindingModifiers::new(false, false, true, false),
        key::KEY_Return,
    );
    assert!(
        loaded
            .bindings()
            .iter()
            .all(|binding| binding.sequence() != [BindingTrigger::Key(alt_return)])
    );

    let alt_q = BindingKey::new(BindingModifiers::new(false, false, true, false), key::KEY_q);
    let action = loaded
        .bindings()
        .iter()
        .find(|binding| binding.sequence() == [BindingTrigger::Key(alt_q)])
        .map(sweets_config::Binding::action);
    let Some(BindingAction::Spawn(command)) = action else {
        panic!("ALT+q should be the configured spawn");
    };
    assert_eq!(command.argv(), ["alacritty", "--class", "daily"]);

    let super_q = BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_q);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(super_q)]
            && binding.action() == &BindingAction::Close
    }));

    let alt_one = BindingKey::new(BindingModifiers::new(false, false, true, false), key::KEY_1);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(alt_one)]
            && binding.action() == &BindingAction::MoveToWorkspace(10, None)
    }));
    let alt_i = BindingKey::new(BindingModifiers::new(false, false, true, false), key::KEY_i);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(alt_i)]
            && binding.action() == &BindingAction::ToggleShortcutsInhibit
    }));
    Ok(())
}

#[test]
fn hardware_switch_bindings_are_typed_ordered_and_opt_in() -> Result<(), sweets_config::ConfigError>
{
    assert!(Config::default().switch_bindings().is_empty());
    let loaded = load_source(
        source(),
        br#"
            sweets.bind_switch("lid:closed", "spawn", { "veila", "lock" })
            sweets.bind_switch("lid:closed", "SPAWN", { "notify-send", "lid closed" })
            sweets.bind_switch("lid:open", "spawn", { "notify-send", "lid open" })
            sweets.bind_switch("tablet_mode:on", "spawn", { "wvkbd-mobintl" })
            sweets.bind_switch("tablet_mode:off", "spawn", { "pkill", "wvkbd-mobintl" })
        "#,
    )?;

    let bindings = loaded.switch_bindings();
    assert_eq!(bindings.len(), 5);
    assert_eq!(bindings[0].trigger(), SwitchTrigger::LidClosed);
    assert_eq!(bindings[0].command().argv(), ["veila", "lock"]);
    assert_eq!(bindings[1].trigger(), SwitchTrigger::LidClosed);
    assert_eq!(bindings[2].trigger(), SwitchTrigger::LidOpen);
    assert_eq!(bindings[3].trigger(), SwitchTrigger::TabletModeOn);
    assert_eq!(bindings[4].trigger(), SwitchTrigger::TabletModeOff);
    Ok(())
}

#[test]
fn invalid_hardware_switch_bindings_fail_as_a_unit() {
    let cases: &[&[u8]] = &[
        br#"sweets.bind_switch("lid:closed", "spawn")"#,
        br#"sweets.bind_switch("lid:closed", "spawn", { "veila" }, true)"#,
        br#"sweets.bind_switch(true, "spawn", { "veila" })"#,
        br#"sweets.bind_switch("lid:on", "spawn", { "veila" })"#,
        br#"sweets.bind_switch("tablet_mode:closed", "spawn", { "veila" })"#,
        br#"sweets.bind_switch("keypad_slide:on", "spawn", { "veila" })"#,
        br#"sweets.bind_switch("lid:closed", "lock", { "veila" })"#,
        br#"sweets.bind_switch("lid:closed", "spawn", "veila lock")"#,
        br#"sweets.bind_switch("lid:closed", "spawn", {})"#,
    ];

    for case in cases {
        let Err(error) = load_source(source(), case) else {
            panic!("invalid switch binding unexpectedly passed");
        };
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
}

#[test]
fn hardware_switch_binding_count_is_bounded() {
    let source_text = (0..65)
        .map(|_| "sweets.bind_switch(\"lid:closed\", \"spawn\", { \"true\" })")
        .collect::<Vec<_>>()
        .join("\n");
    let Err(error) = load_source(source(), source_text.as_bytes()) else {
        panic!("oversized switch binding set unexpectedly passed");
    };
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn invalid_binding_candidates_fail_as_a_unit() {
    let cases: &[&[u8]] = &[
        br#"sweets.general({ mod_key = "CTRL" })"#,
        br#"sweets.bind("Hyper+q", "close")"#,
        br#"sweets.bind("MOD+NotARealKeysym", "close")"#,
        br#"sweets.bind("MOD+q", "close"); sweets.bind("SUPER+q", "quit")"#,
        br#"sweets.bind("MOD+b", "close"); sweets.bind("MOD+b f", "quit")"#,
        br#"sweets.bind("MOD+b f", "close"); sweets.bind("MOD+b", "quit")"#,
        br#"sweets.bind("MOD+a b c d e f g h i", "close")"#,
        br#"sweets.bind("MOD+q", "spawn", "foot")"#,
        br#"sweets.bind("MOD+q", "spawn", {})"#,
        br#"sweets.bind("MOD+q", "workspace")"#,
        br#"sweets.bind("MOD+q", "workspace", 11)"#,
        br#"sweets.bind("MOD+q", "close", true)"#,
        br#"sweets.unbind("MOD+NotBound")"#,
        br#"sweets.bind("MOD+SUPER+q", "close")"#,
    ];

    for case in cases {
        let Err(error) = load_source(source(), case) else {
            panic!("invalid binding case unexpectedly passed");
        };
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
}

#[test]
fn key_sequences_are_typed_bounded_and_prefix_free() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("MOD+b f", "spawn", { "firefox" })
            sweets.bind("MOD+b c", "spawn", { "chromium" })
            sweets.bind("Ctrl+x Ctrl+s", "reload")
        "#,
    )?;
    let firefox = loaded
        .bindings()
        .iter()
        .find(|binding| {
            matches!(
                binding.action(),
                BindingAction::Spawn(command) if command.program() == "firefox"
            )
        })
        .expect("firefox sequence should be present");
    assert_eq!(firefox.sequence().len(), 2);
    assert_eq!(
        firefox.sequence(),
        [
            BindingTrigger::Key(BindingKey::new(
                BindingModifiers::new(false, false, false, true),
                key::KEY_b,
            )),
            BindingTrigger::Key(BindingKey::new(
                BindingModifiers::new(false, false, false, false),
                key::KEY_f,
            )),
        ]
    );

    let chromium = loaded
        .bindings()
        .iter()
        .find(|binding| {
            matches!(
                binding.action(),
                BindingAction::Spawn(command) if command.program() == "chromium"
            )
        })
        .expect("chromium sequence should be present");
    assert_eq!(chromium.sequence()[0], firefox.sequence()[0]);
    assert_eq!(
        chromium.sequence()[1],
        BindingTrigger::Key(BindingKey::new(
            BindingModifiers::new(false, false, false, false),
            key::KEY_c,
        ))
    );
    Ok(())
}

#[test]
fn window_rule_scroll_factor_accepts_axis_forms_and_rejects_zero()
-> Result<(), sweets_config::ConfigError> {
    use sweets_config::ViewIdentity;

    let loaded = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "scalar", scroll_factor = 0.75 })
            sweets.window_rule({ app_id = "axis", scroll_factor = { vertical = 1.5 } })
        "#,
    )?;
    let scalar = loaded
        .resolve_opening_policy(&ViewIdentity::xdg(
            Some("scalar".into()),
            None,
            false,
            false,
        ))
        .expect("valid scalar rule");
    let axis = loaded
        .resolve_opening_policy(&ViewIdentity::xdg(Some("axis".into()), None, false, false))
        .expect("valid axis rule");
    let scalar_factor = scalar.scroll_factor().expect("scalar rule factor");
    let axis_factor = axis.scroll_factor().expect("axis rule factor");
    assert_eq!(scalar_factor.horizontal().as_f64(), 0.75);
    assert_eq!(scalar_factor.vertical().as_f64(), 0.75);
    assert_eq!(axis_factor.horizontal().as_f64(), 1.0);
    assert_eq!(axis_factor.vertical().as_f64(), 1.5);
    assert!(
        load_source(
            source(),
            br#"sweets.window_rule({ app_id = "bad", scroll_factor = 0 })"#
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn touchpad_scroll_factor_validates_and_overlays_independently_of_scroll_factor()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
        sweets.window_rule({ app_id = "scalar", touchpad_scroll_factor = 0.5 })
        sweets.window_rule({ app_id = "axis", scroll_factor = 0.75, touchpad_scroll_factor = 0.5 })
        sweets.window_rule({ app_id = "axis", touchpad_scroll_factor = { vertical = 1.5 } })
        sweets.window_rule({ app_id = "axis", focus = false })
    "#,
    )?;
    let policy = |app| {
        loaded
            .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
                Some(String::from(app)),
                None,
                false,
                false,
            ))
            .expect("valid opening policy")
    };
    let scalar = policy("scalar")
        .touchpad_scroll_factor()
        .expect("touchpad factor");
    assert_eq!(scalar.horizontal().as_f64(), 0.5);
    assert_eq!(scalar.vertical().as_f64(), 0.5);
    let policy = policy("axis");
    let axis = policy.touchpad_scroll_factor().expect("touchpad factor");
    assert_eq!(axis.horizontal().as_f64(), 1.0);
    assert_eq!(axis.vertical().as_f64(), 1.5);
    assert_eq!(
        policy
            .scroll_factor()
            .expect("regular factor")
            .vertical()
            .as_f64(),
        0.75
    );

    for invalid in ["0", "10.1", "0/0", "true", "{diagonal = 1}", "{0.5, 1}"] {
        let code =
            format!("sweets.window_rule({{ app_id = 'bad', touchpad_scroll_factor = {invalid} }})");
        let error = load_source(source(), code.as_bytes()).expect_err("invalid touchpad factor");
        assert!(
            error.to_string().contains("touchpad_scroll_factor"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn sandbox_and_resource_limits_fail_closed() {
    let unavailable = load_source(
        source(),
        br#"
            assert(rawget(_G, "io") == nil)
            assert(rawget(_G, "os") == nil)
            assert(rawget(_G, "package") == nil)
            assert(rawget(_G, "debug") == nil)
            assert(rawget(_G, "load") == nil)
            assert(rawget(_G, "dofile") == nil)
            sweets.layout({ master = 50 })
        "#,
    );
    assert!(unavailable.is_ok());

    let oversized_source = vec![b' '; 256 * 1024 + 1];
    let Err(error) = load_source(source(), &oversized_source) else {
        panic!("oversized source unexpectedly passed");
    };
    assert_eq!(error.kind(), ConfigErrorKind::SourceTooLarge);

    let Err(error) = load_source(source(), br#"while true do end"#) else {
        panic!("unbounded instruction loop unexpectedly passed");
    };
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);

    let Err(error) = load_source(
        source(),
        br#"local value = string.rep("x", 20 * 1024 * 1024)"#,
    ) else {
        panic!("over-limit memory allocation unexpectedly passed");
    };
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);

    let Err(error) = load_source(
        source(),
        br#"
            local function recurse()
                return 1 + recurse()
            end
            recurse()
        "#,
    ) else {
        panic!("over-limit recursion unexpectedly passed");
    };
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn allow_when_locked_is_opt_in_per_binding() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("XF86AudioMute", "spawn", { "wpctl", "set-mute", "x" }, {
                allow_when_locked = true,
            })
            sweets.bind("XF86AudioPlay", "spawn", { "playerctl", "play-pause" })
        "#,
    )?;

    let locked = BindingKey::new(
        BindingModifiers::new(false, false, false, false),
        0x1008_ff12,
    );
    let unlocked = BindingKey::new(
        BindingModifiers::new(false, false, false, false),
        0x1008_ff14,
    );
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(locked)] && binding.allows_when_locked()
    }));
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(unlocked)] && !binding.allows_when_locked()
    }));

    // emergency bindings remain denied, including automatic terminal selection
    assert!(
        loaded
            .bindings()
            .iter()
            .filter(|binding| binding.sequence() != [BindingTrigger::Key(locked)])
            .all(|binding| !binding.allows_when_locked())
    );

    let overridden = load_source(
        source(),
        br#"sweets.bind("MOD+Return", "spawn", { "foot" }, { allow_when_locked = true })"#,
    )?;
    let mod_return = BindingKey::new(
        BindingModifiers::new(false, false, false, true),
        key::KEY_Return,
    );
    assert!(overridden.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(mod_return)] && binding.allows_when_locked()
    }));
    Ok(())
}

#[test]
fn allow_when_locked_is_rejected_outside_a_single_key_spawn() {
    let cases: &[&[u8]] = &[
        br#"sweets.bind("MOD+q", "close", { allow_when_locked = true })"#,
        br#"sweets.bind("MOD+Return", "launch_terminal", { allow_when_locked = true })"#,
        br#"sweets.bind("MOD+Shift+q", "quit", { allow_when_locked = true })"#,
        br#"sweets.bind("MOD+1", "workspace", 1, { allow_when_locked = true })"#,
        br#"sweets.bind("MOD+b f", "spawn", { "foot" }, { allow_when_locked = true })"#,
        br#"sweets.bind("MOD+q", "spawn", { "foot" }, { allow_while_locked = true })"#,
        br#"sweets.bind("MOD+q", "spawn", { "foot" }, true)"#,
        br#"sweets.bind("MOD+q", "spawn", { "foot" }, { allow_when_locked = 1 })"#,
    ];

    for case in cases {
        let Err(error) = load_source(source(), case) else {
            panic!("an invalid allow_when_locked binding unexpectedly passed");
        };
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
}

#[test]
fn new_window_placement_accepts_after_focused_and_stack_top()
-> Result<(), sweets_config::ConfigError> {
    for (name, placement) in [
        ("after_focused", NewWindowPlacement::AfterFocused),
        ("stack_top", NewWindowPlacement::StackTop),
    ] {
        let lua = format!(r#"sweets.layout({{ new_window = "{name}" }})"#);
        let loaded = load_source(source(), lua.as_bytes())?;
        assert_eq!(loaded.layout().new_window(), placement);
    }
    Ok(())
}

#[test]
fn primary_selection_defaults_on_and_rejects_invalid_values()
-> Result<(), sweets_config::ConfigError> {
    assert!(load_source(source(), b"")?.general().primary_selection());
    assert!(
        !load_source(source(), b"sweets.general({ primary_selection = false })")?
            .general()
            .primary_selection()
    );
    let invalid = load_source(source(), b"sweets.general({ primary_selection = 0 })")
        .expect_err("primary_selection requires a boolean");
    assert!(invalid.to_string().contains("general.primary_selection"));
    Ok(())
}

#[test]
fn allow_inhibiting_defaults_true_and_can_be_disabled_for_a_key()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"sweets.bind("F2", "close", { allow_inhibiting = false })"#,
    )?;
    let f2 = loaded
        .bindings()
        .iter()
        .find(|binding| {
            binding.sequence()
                == [BindingTrigger::Key(BindingKey::new(
                    BindingModifiers::new(false, false, false, false),
                    key::KEY_F2,
                ))]
        })
        .expect("configured F2 binding");
    assert!(!f2.allows_inhibiting());
    assert!(
        loaded
            .bindings()
            .iter()
            .any(|binding| binding.allows_inhibiting())
    );
    Ok(())
}

#[test]
fn allow_inhibiting_rejects_pointer_and_release_bindings() {
    for (entry, source_text) in [
        (
            "sweets.bind_mouse",
            br#"sweets.bind_mouse("MOD+BTN_MIDDLE", "close", { allow_inhibiting = false })"#
                .as_slice(),
        ),
        (
            "sweets.bind_scroll",
            br#"sweets.bind_scroll("MOD+ScrollDown", "close", { allow_inhibiting = false })"#
                .as_slice(),
        ),
        (
            "on = \"release\"",
            br#"sweets.bind("F2", "close", { on = "release", allow_inhibiting = false })"#
                .as_slice(),
        ),
    ] {
        let error =
            load_source(source(), source_text).expect_err("invalid option combination must fail");
        assert!(error.to_string().contains(entry), "{error}");
    }
}

#[test]
fn binding_options_follow_an_argument_and_replace_a_missing_one()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("MOD+n", "close", { allow_when_locked = false })
            sweets.bind("MOD+m", "spawn", { "foot" }, { allow_when_locked = true })
        "#,
    )?;
    let close = BindingKey::new(BindingModifiers::new(false, false, false, true), key::KEY_n);
    assert!(loaded.bindings().iter().any(|binding| {
        binding.sequence() == [BindingTrigger::Key(close)]
            && binding.action() == &BindingAction::Close
    }));

    // an argument-taking action still reports its own argument error rather
    // than mistaking one for options
    let error = load_source(
        source(),
        br#"sweets.bind("MOD+m", "spawn", { allow_when_locked = true })"#,
    )
    .expect_err("an options table must not be accepted as spawn argv");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);

    // an action that takes no argument still refuses a non-table third value
    let error = load_source(source(), br#"sweets.bind("MOD+n", "close", "extra")"#)
        .expect_err("close must still refuse an argument");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    Ok(())
}

#[test]
fn four_sided_lengths_accept_a_scalar_or_a_partial_table() -> Result<(), sweets_config::ConfigError>
{
    let scalar = load_source(source(), br#"sweets.gaps({ outer = 12 })"#)?;
    assert_eq!(scalar.gaps().outer(), Edges::uniform(12));

    let sided = load_source(
        source(),
        br#"sweets.gaps({ outer = { top = 4, bottom = 12, left = 8, right = 8 } })"#,
    )?;
    let outer = sided.gaps().outer();
    assert_eq!(
        (outer.top(), outer.bottom(), outer.left(), outer.right()),
        (4, 12, 8, 8)
    );

    let partial = load_source(source(), br#"sweets.gaps({ outer = { top = 6 } })"#)?;
    let outer = partial.gaps().outer();
    assert_eq!(
        (outer.top(), outer.bottom(), outer.left(), outer.right()),
        (6, 0, 0, 0)
    );

    let styled = load_source(
        source(),
        br#"sweets.layout_style("tile", { gaps = { outer = { left = 48, right = 48 } } })"#,
    )?;
    let outer = styled
        .layout_styles()
        .get(LayoutKind::Tile)
        .gaps()
        .outer()
        .expect("a layout style that writes an outer gap must carry one");
    assert_eq!(
        (outer.top(), outer.bottom(), outer.left(), outer.right()),
        (0, 0, 48, 48)
    );

    let struts = load_source(
        source(),
        br#"sweets.layout({ struts = { left = 48, right = 48 } })"#,
    )?;
    let struts = struts.layout().struts();
    assert_eq!(
        (struts.top(), struts.bottom(), struts.left(), struts.right()),
        (0, 0, 48, 48)
    );
    assert_eq!(
        load_source(source(), br#"sweets.general({})"#)?
            .layout()
            .struts(),
        Edges::default()
    );

    for invalid in [
        br#"sweets.gaps({ outer = { middle = 4 } })"#.as_slice(),
        br#"sweets.gaps({ outer = { top = -1 } })"#.as_slice(),
        br#"sweets.gaps({ outer = { top = 4097 } })"#.as_slice(),
        br#"sweets.gaps({ outer = "8" })"#.as_slice(),
        br#"sweets.gaps({ outer = { top = "4" } })"#.as_slice(),
        br#"sweets.layout({ struts = -1 })"#.as_slice(),
        br#"sweets.layout({ struts = { bottom = 4097 } })"#.as_slice(),
        br#"sweets.layout_style("tile", { gaps = { outer = { middle = 4 } } })"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("an invalid four-sided length must be rejected");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

/// the built-in interactive grabs, so an unconfigured session still drags and
/// resizes with the pointer
#[test]
fn mouse_bindings_start_from_the_built_in_grabs() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(source(), b"")?;
    let button = |code| {
        BindingTrigger::Button(BindingButton::new(
            BindingModifiers::new(false, false, false, true),
            code,
        ))
    };
    let action_for = |trigger| {
        loaded
            .bindings()
            .iter()
            .find(|binding| binding.sequence() == [trigger])
            .map(sweets_config::Binding::action)
    };
    assert_eq!(action_for(button(0x110)), Some(&BindingAction::MoveWindow));
    assert_eq!(
        action_for(button(0x111)),
        Some(&BindingAction::ResizeWindow {
            keep_aspect: false,
            mode: ResizeMode::default(),
        })
    );

    // a declaration replaces one of them, and unbind removes the gesture
    let replaced = load_source(
        source(),
        br#"
            sweets.bind_mouse("MOD+BTN_LEFT", "close")
            sweets.unbind("MOD+BTN_RIGHT")
            sweets.bind_mouse("MOD+Shift+BTN_MIDDLE", "resize_window")
        "#,
    )?;
    let of = |trigger| {
        replaced
            .bindings()
            .iter()
            .find(|binding| binding.sequence() == [trigger])
            .map(sweets_config::Binding::action)
    };
    assert_eq!(of(button(0x110)), Some(&BindingAction::Close));
    assert_eq!(of(button(0x111)), None);
    assert_eq!(
        of(BindingTrigger::Button(BindingButton::new(
            BindingModifiers::new(false, true, false, true),
            0x112,
        ))),
        Some(&BindingAction::ResizeWindow {
            keep_aspect: false,
            mode: ResizeMode::default(),
        })
    );
    Ok(())
}

#[test]
fn aspect_resize_rule_and_binding_keep_their_distinct_scopes()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.window_rule({ app_id = "video", keep_aspect_ratio = true })
            sweets.window_rule({ app_id = "video", keep_aspect_ratio = false })
            sweets.bind_mouse("MOD+Shift+BTN_RIGHT", "resize_window", "keep_aspect")
            sweets.bind_mouse("MOD+BTN_MIDDLE", "resize_window", { description = "Plain resize" })
        "#,
    )?;
    let policy = loaded
        .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
            Some("video".to_owned()),
            None,
            false,
            false,
        ))
        .expect("valid opening policy");
    assert_eq!(policy.keep_aspect_ratio(), Some(false));
    assert!(loaded.bindings().iter().any(|binding| {
        binding.action()
            == &BindingAction::ResizeWindow {
                keep_aspect: true,
                mode: ResizeMode::default(),
            }
    }));
    assert!(loaded.bindings().iter().any(|binding| {
        binding.action()
            == &BindingAction::ResizeWindow {
                keep_aspect: false,
                mode: ResizeMode::default(),
            }
    }));
    assert!(
        load_source(
            source(),
            br#"sweets.bind_mouse("MOD+BTN_RIGHT", "resize_window", "stretch")"#
        )
        .is_err()
    );
    assert!(
        load_source(
            source(),
            br#"sweets.window_rule({ app_id = "video", keep_aspect_ratio = 1 })"#
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn scroll_bindings_carry_a_bounded_cooldown() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind_scroll("MOD+ScrollDown", "focus_next", { cooldown = 150 })
            sweets.bind_scroll("MOD+ScrollUp", "focus_prev")
            sweets.bind_scroll("MOD+Ctrl+ScrollRight", "workspace", 3)
        "#,
    )?;
    let scroll =
        |modifiers, direction| BindingTrigger::Scroll(BindingScroll::new(modifiers, direction));
    let modifier = BindingModifiers::new(false, false, false, true);
    let binding = |trigger| {
        loaded
            .bindings()
            .iter()
            .find(|binding| binding.sequence() == [trigger])
            .unwrap_or_else(|| panic!("the scroll binding should be present"))
    };
    let down = binding(scroll(modifier, ScrollDirection::Down));
    assert_eq!(
        down.action(),
        &BindingAction::FocusCycle(CycleDirection::Next)
    );
    assert_eq!(down.cooldown().interval(), Duration::from_millis(150));
    assert_eq!(
        binding(scroll(modifier, ScrollDirection::Up))
            .cooldown()
            .interval(),
        Duration::ZERO,
        "an unwritten cooldown does not rate limit"
    );
    assert_eq!(
        binding(scroll(
            BindingModifiers::new(true, false, false, true),
            ScrollDirection::Right,
        ))
        .action(),
        &BindingAction::SwitchWorkspace {
            number: 3,
            spawn: None
        }
    );
    Ok(())
}

#[test]
fn every_binding_takes_a_cooldown_and_a_key_binding_may_repeat()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("XF86AudioRaiseVolume", "spawn", { "wpctl" },
                        { repeating = true, cooldown = 80, description = "Volume up" })
            sweets.bind("MOD+d", "spawn", { "fuzzel" }, { description = "Launcher" })
            sweets.bind_mouse("MOD+BTN_MIDDLE", "close", { cooldown = 250 })
        "#,
    )?;
    let find = |trigger| {
        loaded
            .bindings()
            .iter()
            .find(|binding| binding.sequence() == [trigger])
            .unwrap_or_else(|| panic!("the binding should be present"))
    };
    let none = BindingModifiers::new(false, false, false, false);
    let logo = BindingModifiers::new(false, false, false, true);
    let volume = find(BindingTrigger::Key(BindingKey::new(
        none,
        key::KEY_XF86AudioRaiseVolume,
    )));
    assert!(volume.repeats());
    assert_eq!(volume.cooldown().interval(), Duration::from_millis(80));
    assert_eq!(
        volume.description().map(|text| text.as_str()),
        Some("Volume up")
    );
    let launcher = find(BindingTrigger::Key(BindingKey::new(logo, key::KEY_d)));
    assert!(!launcher.repeats(), "repeating is opt-in");
    assert_eq!(launcher.cooldown().interval(), Duration::ZERO);
    let middle = find(BindingTrigger::Button(BindingButton::new(logo, 0x112)));
    assert_eq!(middle.cooldown().interval(), Duration::from_millis(250));

    let refused: &[&[u8]] = &[
        br#"sweets.bind_mouse("MOD+BTN_MIDDLE", "close", { repeating = true })"#,
        br#"sweets.bind_scroll("MOD+ScrollDown", "close", { repeating = true })"#,
        br#"sweets.bind("MOD+b f", "close", { repeating = true })"#,
        br#"sweets.bind_mouse("MOD+BTN_LEFT", "move_window", { cooldown = 100 })"#,
        br#"sweets.bind("MOD+q", "close", { repeating = "yes" })"#,
        br#"sweets.bind("MOD+q", "close", { description = "" })"#,
        br#"sweets.bind("MOD+q", "close", { description = "two\nlines" })"#,
        br#"sweets.bind("MOD+q", "close", { description = string.rep("x", 129) })"#,
        br#"sweets.bind("MOD+q", "close", { description = 3 })"#,
        br#"sweets.bind("F2", "close", { show_in_overlay = "false" })"#,
        br#"sweets.bind_mouse("BTN_SIDE", "close", { show_in_overlay = 0 })"#,
        br#"sweets.bind_scroll("ScrollDown", "close", { show_in_overlay = {} })"#,
        br#"sweets.bind("F2", "close", { show_in_overlay = false }); sweets.bind("F2", "close")"#,
        br#"sweets.bind("F2", "close", { show_in_overlay = false }); sweets.bind("F2 F3", "close")"#,
    ];
    for case in refused {
        let Err(error) = load_source(source(), case) else {
            panic!(
                "an invalid binding option unexpectedly passed: {}",
                String::from_utf8_lossy(case)
            );
        };
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn a_single_key_can_run_on_release_without_changing_press_defaults()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind("Super_L", "spawn", { "fuzzel" }, { on = "release" })
            sweets.bind("MOD+d", "spawn", { "foot" })
        "#,
    )?;
    let release = loaded
        .bindings()
        .iter()
        .find(|binding| binding.trigger_text() == "Super_L")
        .expect("release binding");
    let press = loaded
        .bindings()
        .iter()
        .find(|binding| binding.trigger_text() == "SUPER+d")
        .expect("press binding");
    assert!(release.on_release());
    assert!(!press.on_release());
    Ok(())
}

#[test]
fn release_option_rejects_sequences_pointer_triggers_and_repeat() {
    let cases: &[&[u8]] = &[
        br#"sweets.bind("MOD+b f", "spawn", { "fuzzel" }, { on = "release" })"#,
        br#"sweets.bind_mouse("MOD+BTN_LEFT", "close", { on = "release" })"#,
        br#"sweets.bind_scroll("MOD+ScrollDown", "close", { on = "release" })"#,
        br#"sweets.bind("Super_L", "close", { on = "release", repeating = true })"#,
        br#"sweets.bind("Super_L", "close", { on = "up" })"#,
    ];
    for case in cases {
        let error = load_source(source(), case).expect_err("invalid release option");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
}

#[test]
fn a_trigger_is_bound_only_through_its_own_entry_point() {
    let cases: &[&[u8]] = &[
        // a pointer trigger reports the entry point it should have used
        br#"sweets.bind("MOD+BTN_LEFT", "close")"#,
        br#"sweets.bind("MOD+ScrollDown", "close")"#,
        br#"sweets.bind_mouse("MOD+q", "close")"#,
        br#"sweets.bind_scroll("MOD+BTN_LEFT", "close")"#,
        br#"sweets.bind_mouse("MOD+BTN_NOPE", "close")"#,
        br#"sweets.bind_scroll("MOD+ScrollSideways", "close")"#,
        // a grab holds the button that started it
        br#"sweets.bind("MOD+q", "move_window")"#,
        br#"sweets.bind_scroll("MOD+ScrollDown", "resize_window")"#,
        br#"sweets.bind_scroll("MOD+ScrollDown", "close", { cooldown = 5001 })"#,
        // a pointer trigger is one combination, never a sequence
        br#"sweets.bind_mouse("MOD+b BTN_LEFT", "close")"#,
        // a duplicate is reported whichever entry point declared it
        br#"
            sweets.bind_mouse("MOD+BTN_MIDDLE", "close")
            sweets.bind_mouse("MOD+BTN_MIDDLE", "quit")
        "#,
        br#"sweets.unbind("MOD+BTN_TASK")"#,
    ];

    for case in cases {
        let Err(error) = load_source(source(), case) else {
            panic!(
                "an invalid pointer binding unexpectedly passed: {}",
                String::from_utf8_lossy(case)
            );
        };
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
    }
}

/// a mouse binding reaches the locked session under exactly the rule a key
/// binding follows
#[test]
fn a_mouse_spawn_may_run_while_locked() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.bind_mouse("MOD+BTN_SIDE", "spawn", { "foot" }, { allow_when_locked = true })
            sweets.bind_mouse("MOD+BTN_EXTRA", "close")
        "#,
    )?;
    let button = |code| {
        BindingTrigger::Button(BindingButton::new(
            BindingModifiers::new(false, false, false, true),
            code,
        ))
    };
    let allows = |trigger| {
        loaded
            .bindings()
            .iter()
            .find(|binding| binding.sequence() == [trigger])
            .map(sweets_config::Binding::allows_when_locked)
    };
    assert_eq!(allows(button(0x113)), Some(true));
    assert_eq!(allows(button(0x114)), Some(false));

    assert!(
        load_source(
            source(),
            br#"sweets.bind_mouse("MOD+BTN_SIDE", "close", { allow_when_locked = true })"#,
        )
        .is_err(),
        "only a spawn may run while the session is locked"
    );
    Ok(())
}

#[test]
fn binding_modes_replace_the_default_set_without_leaking_into_it()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.bind("MOD+r", "mode", "resize")
            sweets.mode("resize", function()
                sweets.bind("Left", "resize_shrink")
                sweets.bind("Escape", "mode", "default")
            end)
        "#,
    )?;

    let modes = config.binding_modes();
    assert_eq!(modes.len(), 1);
    assert_eq!(modes[0].name().as_str(), "resize");
    assert_eq!(
        modes[0].unmatched(),
        sweets_config::BindingModeUnmatched::Forward
    );

    let enter = BindingTrigger::Key(BindingKey::new(
        BindingModifiers::new(false, false, false, true),
        key::KEY_r,
    ));
    let Some(BindingAction::SetMode(index)) = binding_action(config.bindings(), enter) else {
        panic!("the default set should enter the mode");
    };
    assert_eq!(index.named_position(), Some(0));

    let bare_left = BindingTrigger::Key(BindingKey::new(
        BindingModifiers::new(false, false, false, false),
        key::KEY_Left,
    ));
    assert!(
        binding_action(config.bindings(), bare_left).is_none(),
        "a mode's bindings must not leak into the default set"
    );
    assert_eq!(
        binding_action(modes[0].bindings(), bare_left),
        Some(&BindingAction::ResizeFocused {
            axis: ResizeAxis::Horizontal,
            direction: ResizeDirection::Shrink,
        })
    );

    let escape = BindingTrigger::Key(BindingKey::new(
        BindingModifiers::new(false, false, false, false),
        key::KEY_Escape,
    ));
    assert_eq!(
        binding_action(modes[0].bindings(), escape),
        Some(&BindingAction::SetMode(
            sweets_config::BindingModeIndex::DEFAULT
        ))
    );

    // every mode inherits the emergency set, so a reload is reachable from it
    // even when the user's own exit binding is wrong
    let reload = BindingTrigger::Key(BindingKey::new(
        BindingModifiers::new(false, true, false, true),
        key::KEY_r,
    ));
    assert_eq!(
        binding_action(modes[0].bindings(), reload),
        Some(&BindingAction::ReloadConfig)
    );
    Ok(())
}

#[test]
fn all_modes_bindings_merge_under_mode_overrides_and_unbinds()
-> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.bind("F6", "close", { all_modes = true })
            sweets.bind("F7", "close")
            sweets.bind_scroll("ScrollUp", "close", { all_modes = true })
            sweets.mode("resize", function()
                sweets.bind("F6", "minimize")
                sweets.bind("Escape", "mode", "default")
            end)
            sweets.mode("quiet", function()
                sweets.unbind("ScrollUp")
                sweets.bind("Escape", "mode", "default")
            end)
        "#,
    )?;
    let f6 = BindingTrigger::Key(BindingKey::new(
        BindingModifiers::new(false, false, false, false),
        key::KEY_F6,
    ));
    let f7 = BindingTrigger::Key(BindingKey::new(
        BindingModifiers::new(false, false, false, false),
        key::KEY_F7,
    ));
    let scroll = BindingTrigger::Scroll(BindingScroll::new(
        BindingModifiers::new(false, false, false, false),
        ScrollDirection::Up,
    ));
    assert_eq!(
        binding_action(config.bindings(), f6),
        Some(&BindingAction::Close)
    );
    assert_eq!(
        binding_action(config.binding_modes()[0].bindings(), f6),
        Some(&BindingAction::Minimize)
    );
    assert_eq!(
        binding_action(config.binding_modes()[0].bindings(), scroll),
        Some(&BindingAction::Close)
    );
    assert!(binding_action(config.binding_modes()[0].bindings(), f7).is_none());
    assert!(binding_action(config.binding_modes()[1].bindings(), scroll).is_none());
    Ok(())
}

#[test]
fn all_modes_rejects_nested_mode_entries_and_reports_merged_ambiguity() {
    for source_text in [
        r#"sweets.mode("resize", function()
                sweets.bind("Escape", "mode", "default")
                sweets.bind("F6", "close", { all_modes = false })
            end)"#,
        r#"sweets.bind("F6", "mode", "resize", { all_modes = true })
            sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end)"#,
    ] {
        assert!(
            load_source(source(), source_text.as_bytes()).is_err(),
            "{source_text}"
        );
    }
    let error = load_source(
        source(),
        br#"
            sweets.bind("MOD+B", "close", { all_modes = true })
            sweets.mode("resize", function()
                sweets.bind("Escape", "mode", "default")
                sweets.bind("MOD+B f", "close")
            end)
        "#,
    )
    .expect_err("shared prefix and mode sequence must be rejected");
    let message = error.to_string();
    assert!(message.contains("resize"), "{message}");
    assert!(message.contains("ambiguous"), "{message}");

    // The default set can remove a built-in key before adding a longer shared
    // sequence, but the built-in key still exists in each named mode.
    let error = load_source(
        source(),
        br#"
            sweets.unbind("MOD+Q")
            sweets.bind("MOD+Q f", "close", { all_modes = true })
            sweets.mode("resize", function()
                sweets.bind("Escape", "mode", "default")
            end)
        "#,
    )
    .expect_err("shared sequence must conflict with the mode's built-in key");
    let message = error.to_string();
    assert!(message.contains("resize"), "{message}");
    assert!(message.contains("ambiguous"), "{message}");

    load_source(
        source(),
        br#"
            sweets.unbind("MOD+Q")
            sweets.bind("MOD+Q f", "close", { all_modes = true })
            sweets.mode("resize", function()
                sweets.unbind("MOD+Q")
                sweets.bind("Escape", "mode", "default")
            end)
        "#,
    )
    .expect("removing the conflicting built-in key in the mode resolves the prefix");
}

#[test]
fn binding_modes_fail_closed_on_stuck_states_and_bad_names() {
    for (source_text, reason) in [
        (
            r#"sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end, { unmatched = "swallow" })"#,
            "unknown unmatched policy",
        ),
        (
            r#"sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end, { unmatched = false })"#,
            "non-string unmatched policy",
        ),
        (
            r#"sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end, { typo = "exit" })"#,
            "unknown mode option",
        ),
        (
            r#"sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end, false)"#,
            "non-table mode options",
        ),
        (
            r#"sweets.mode("resize", function() sweets.bind("Left", "resize_shrink") end)"#,
            "a mode with no way back to the default set",
        ),
        (
            r#"sweets.mode("default", function() sweets.bind("Escape", "mode", "default") end)"#,
            "the reserved default name",
        ),
        (
            r#"sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end)
               sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end)"#,
            "one name declared twice in a source",
        ),
        (
            r#"sweets.mode("resize", function()
                   sweets.bind("Escape", "mode", "default")
                   sweets.mode("inner", function() sweets.bind("Escape", "mode", "default") end)
               end)"#,
            "nested modes",
        ),
        (
            r#"sweets.mode("outer", function()
                   sweets.bind("Escape", "mode", "default")
                   sweets.bind("Tab", "mode", "other")
               end)
               sweets.mode("other", function() sweets.bind("Escape", "mode", "default") end)"#,
            "a mode entering another mode",
        ),
        (
            r#"sweets.bind("MOD+r", "mode", "resize")"#,
            "a reference to an undeclared mode",
        ),
        (
            r#"sweets.mode("2fast", function() sweets.bind("Escape", "mode", "default") end)"#,
            "a name that is not an identifier",
        ),
        (
            r#"sweets.mode("resize")"#,
            "a mode with no declaration body",
        ),
    ] {
        assert!(
            load_source(source(), source_text.as_bytes()).is_err(),
            "{reason} should be rejected"
        );
    }
}

#[test]
fn a_mode_body_that_fails_does_not_capture_later_bindings() {
    // the body is closed whether or not it succeeded, so a later declaration
    // cannot silently land inside a mode
    let error = load_source(
        source(),
        br#"
            sweets.mode("resize", function()
                sweets.bind("Escape", "mode", "default")
                sweets.bind("Left", "not_an_action")
            end)
            sweets.bind("MOD+r", "mode", "resize")
        "#,
    )
    .expect_err("an invalid action inside a mode should fail the candidate");
    assert_eq!(error.kind(), ConfigErrorKind::Invalid);
}

#[test]
fn the_mode_indicator_is_styled_independently_of_the_error_bar()
-> Result<(), sweets_config::ConfigError> {
    let defaults = load_source(source(), b"")?;
    assert!(defaults.mode_indicator().enabled());
    assert_eq!(
        defaults.mode_indicator().position(),
        sweets_config::ModeIndicatorPosition::TopCenter
    );
    assert_ne!(
        defaults.mode_indicator().background(),
        defaults.notify().background(),
        "a mode is an ordinary state and must not be dressed as a failure"
    );

    let configured = load_source(
        source(),
        br##"
            sweets.mode_indicator({
                enabled = false,
                position = "bottom_right",
                margin = 24,
                accent = "#ff8800",
            })
        "##,
    )?;
    assert!(!configured.mode_indicator().enabled());
    assert_eq!(
        configured.mode_indicator().position(),
        sweets_config::ModeIndicatorPosition::BottomRight
    );
    assert_eq!(configured.mode_indicator().margin(), 24);
    assert_eq!(
        configured.notify().background(),
        defaults.notify().background(),
        "the indicator block must not restyle the error bar"
    );

    for rejected in [
        r#"sweets.mode_indicator({ position = "middle" })"#,
        r#"sweets.mode_indicator({ margin = -1 })"#,
        r#"sweets.mode_indicator({ font = "" })"#,
        r#"sweets.mode_indicator({ unknown = 1 })"#,
        r#"sweets.mode_indicator({}) sweets.mode_indicator({})"#,
    ] {
        assert!(
            load_source(source(), rejected.as_bytes()).is_err(),
            "`{rejected}` should be rejected"
        );
    }
    Ok(())
}

fn binding_action(
    bindings: &[sweets_config::Binding],
    trigger: BindingTrigger,
) -> Option<&BindingAction> {
    bindings
        .iter()
        .find(|binding| binding.sequence() == [trigger])
        .map(sweets_config::Binding::action)
}

#[test]
fn column_positions_require_positive_integers_and_keep_the_public_argument()
-> Result<(), sweets_config::ConfigError> {
    for action in ["move_column_to", "focus_column"] {
        let parsed = load_source(
            source(),
            format!(r#"sweets.bind("F8", "{action}", 23, {{ cooldown = 50 }})"#).as_bytes(),
        )?;
        let binding = parsed
            .bindings()
            .iter()
            .find(|binding| binding.action().name() == action)
            .expect("column binding");
        assert_eq!(
            binding
                .action()
                .argument_text(parsed.binding_modes())
                .as_deref(),
            Some("23")
        );
        for argument in ["nil", "0", "-1", "1.5", "\"2\""] {
            let input = format!(r#"sweets.bind("F8", "{action}", {argument})"#);
            assert!(load_source(source(), input.as_bytes()).is_err(), "{input}");
        }
    }
    Ok(())
}

#[test]
fn strip_steps_require_a_direction_for_keys_and_wheels() -> Result<(), sweets_config::ConfigError> {
    let parsed = load_source(
        source(),
        br#"
            sweets.bind("F9", "strip_step", "prev")
            sweets.bind_scroll("Alt+ScrollDown", "strip_step", "next")
        "#,
    )?;
    let directions: std::collections::BTreeSet<_> = parsed
        .bindings()
        .iter()
        .filter(|binding| binding.action().name() == "strip_step")
        .filter_map(|binding| binding.action().argument_text(parsed.binding_modes()))
        .collect();
    assert_eq!(directions, ["next".to_owned(), "prev".to_owned()].into());
    for value in ["nil", "1", "\"right\""] {
        let lua = format!(r#"sweets.bind("F9", "strip_step", {value})"#);
        assert!(load_source(source(), lua.as_bytes()).is_err(), "{lua}");
    }
    Ok(())
}

#[test]
fn published_binding_text_is_what_sweets_bind_accepts() -> Result<(), sweets_config::ConfigError> {
    const PLAIN: [&str; 91] = [
        "noop",
        "close",
        "force_close",
        "close_recent_selection",
        "quit",
        "reload",
        "dismiss_error",
        "show_bindings",
        "toggle_shortcuts_inhibit",
        "toggle_floating",
        "raise_floating",
        "lower_floating",
        "toggle_pin",
        "workspace_previous",
        "workspace_empty",
        "workspace_move_empty",
        "workspace_relative_next",
        "workspace_relative_prev",
        "workspace_move_relative_next",
        "workspace_move_relative_prev",
        "toggle_fullscreen",
        "toggle_windowed_fullscreen",
        "toggle_maximize",
        "minimize",
        "restore_minimized",
        "focus_next",
        "focus_prev",
        "focus_last",
        "recent_next",
        "recent_previous",
        "focus_urgent",
        "swap_with_master",
        "move_next",
        "move_prev",
        "rotate_next",
        "rotate_prev",
        "focus_master",
        "focus_output_next",
        "focus_output_prev",
        "move_output_next",
        "move_output_prev",
        "center_window",
        "cycle_layout",
        "cycle_layout_reverse",
        "reset_layout",
        "reset_all_layouts",
        "gaps_grow",
        "gaps_shrink",
        "toggle_gaps",
        "cycle_master_position",
        "cycle_master_position_reverse",
        "add_master",
        "remove_master",
        "consume_or_expel_left",
        "consume_or_expel_right",
        "move_column_left",
        "move_column_right",
        "move_column_first",
        "move_column_last",
        "focus_column_first",
        "focus_column_last",
        "cycle_column_width",
        "cycle_column_width_reverse",
        "toggle_full_width",
        "expand_column",
        "focus_left",
        "focus_right",
        "focus_up",
        "focus_down",
        "focus_or_workspace_left",
        "focus_or_workspace_right",
        "focus_or_workspace_up",
        "focus_or_workspace_down",
        "focus_output_left",
        "focus_output_right",
        "focus_output_up",
        "focus_output_down",
        "move_output_left",
        "move_output_right",
        "move_output_up",
        "move_output_down",
        "move_floating_left",
        "move_floating_right",
        "move_floating_up",
        "move_floating_down",
        "move_left",
        "move_right",
        "move_up",
        "move_down",
        "resize_grow",
        "resize_shrink",
    ];
    const EXTRA: [&str; 6] = [
        "resize_grow_vertical",
        "resize_shrink_vertical",
        "resize_floating_grow",
        "resize_floating_shrink",
        "resize_floating_grow_vertical",
        "resize_floating_shrink_vertical",
    ];
    let mut lua = String::new();
    let mut expected = Vec::new();
    for (index, name) in PLAIN.iter().chain(EXTRA.iter()).enumerate() {
        let (modifiers, shown) = [
            ("Ctrl+Alt", "CTRL+ALT"),
            ("Ctrl+Shift", "CTRL+SHIFT"),
            ("Alt+Shift", "ALT+SHIFT"),
            ("Ctrl+Alt+Shift", "CTRL+ALT+SHIFT"),
        ][index / 30];
        let key = format!("F{}", index % 30 + 1);
        lua.push_str(&format!("sweets.bind(\"{modifiers}+{key}\", \"{name}\")\n"));
        let argument = if matches!(*name, "recent_next" | "recent_previous") {
            Some("all")
        } else if matches!(*name, "gaps_grow" | "gaps_shrink") {
            Some("inner")
        } else {
            None
        };
        expected.push((format!("{shown}+{key}"), *name, argument));
    }
    lua.push_str(
        r#"
        sweets.mode("resize", function()
            sweets.bind("Escape", "mode", "default")
        end)
        sweets.bind("MOD+Shift+Return", "spawn", { "foot", "-e", "htop" })
        sweets.bind("Mod4+3", "workspace", 3)
        sweets.bind("win+Shift+4", "workspace_move", 4)
        sweets.bind("MOD+Ctrl+m", "layout", "monocle")
        sweets.bind("MOD+grave", "special_toggle")
        sweets.bind("MOD+Shift+grave", "special_move", "scratch")
        sweets.bind("MOD+r", "mode", "resize")
        sweets.bind("MOD+a MOD+b", "close")
        sweets.bind_mouse("Ctrl+BTN_SIDE", "move_window")
        sweets.bind_mouse("Ctrl+BTN_EXTRA", "resize_window")
        sweets.bind_scroll("Alt+ScrollDown", "focus_next")
        sweets.bind("MOD+Shift+F12", "toggle_input", "touchpad")
        sweets.bind("MOD+Shift+F11", "toggle_input", "name:Synaptics")
        sweets.bind("MOD+space", "keyboard_layout", "next")
        sweets.bind("MOD+Shift+space", "keyboard_layout", "PREV")
        sweets.bind("MOD+F9", "keyboard_layout", 2)
        "#,
    );
    for (trigger, name, argument) in [
        ("SUPER+SHIFT+Return", "spawn", Some("foot -e htop")),
        ("SUPER+3", "workspace", Some("3")),
        ("SUPER+SHIFT+4", "workspace_move", Some("4")),
        ("SUPER+CTRL+m", "layout", Some("monocle")),
        ("SUPER+grave", "special_toggle", Some("default")),
        ("SUPER+SHIFT+grave", "special_move", Some("scratch")),
        ("SUPER+r", "mode", Some("resize")),
        ("SUPER+a SUPER+b", "close", None),
        ("CTRL+BTN_SIDE", "move_window", None),
        ("CTRL+BTN_EXTRA", "resize_window", None),
        ("ALT+ScrollDown", "focus_next", None),
        ("SUPER+SHIFT+F12", "toggle_input", Some("touchpad")),
        ("SUPER+SHIFT+F11", "toggle_input", Some("name:Synaptics")),
        ("SUPER+space", "keyboard_layout", Some("next")),
        ("SUPER+SHIFT+space", "keyboard_layout", Some("prev")),
        ("SUPER+F9", "keyboard_layout", Some("2")),
    ] {
        expected.push((trigger.to_owned(), name, argument));
    }
    let loaded = load_source(source(), lua.as_bytes())?;

    for (trigger, name, argument) in &expected {
        let binding = loaded
            .bindings()
            .iter()
            .find(|binding| binding.trigger_text() == *trigger)
            .unwrap_or_else(|| panic!("no binding is published as `{trigger}`"));
        assert_eq!(binding.action().name(), *name, "{trigger}");
        assert_eq!(
            binding
                .action()
                .argument_text(loaded.binding_modes())
                .as_deref(),
            *argument,
            "{trigger}"
        );
    }

    // every mode inherits the built-in list binding, so a mode whose exit key
    // is forgotten can still be read
    let resize = loaded
        .binding_mode_index("resize")
        .expect("the declared mode resolves");
    let mode_set = loaded.binding_set(resize);
    assert!(mode_set.iter().any(|binding| {
        binding.action() == &BindingAction::ShowBindings
            && binding.trigger_text() == "SUPER+SHIFT+slash"
    }));
    assert!(mode_set.iter().any(|binding| {
        binding.trigger_text() == "Escape"
            && binding
                .action()
                .argument_text(loaded.binding_modes())
                .as_deref()
                == Some("default")
    }));

    // the published trigger reads back as the same trigger
    let mut reparsed = String::new();
    for binding in loaded.bindings() {
        let (function, action) = match binding.sequence() {
            [BindingTrigger::Button(_)] => ("bind_mouse", "move_window"),
            [BindingTrigger::Scroll(_)] => ("bind_scroll", "close"),
            _ => ("bind", "close"),
        };
        reparsed.push_str(&format!(
            "sweets.{function}(\"{}\", \"{action}\")\n",
            binding.trigger_text()
        ));
    }
    let again = load_source(source(), reparsed.as_bytes())?;
    let triggers = |config: &Config| {
        config
            .bindings()
            .iter()
            .map(|binding| binding.sequence().to_vec())
            .collect::<HashSet<_>>()
    };
    assert_eq!(triggers(&again), triggers(&loaded));
    Ok(())
}

#[test]
fn quit_confirms_by_default_and_now_is_explicit() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
            sweets.bind("MOD+Ctrl+Shift+Q", "quit", "now")
            sweets.bind_mouse("MOD+BTN_MIDDLE", "quit")
            sweets.bind("MOD+Z", "quit", { on = "release" })
            sweets.bind("MOD+Shift+Delete", "quit", "close_windows")
        "#,
    )?;
    assert!(config.bindings().iter().any(|binding| {
        binding.trigger_text() == "SUPER+CTRL+SHIFT+q"
            && binding.action() == &BindingAction::Quit(sweets_config::QuitMode::Now)
    }));
    assert!(config.bindings().iter().any(|binding| {
        binding.trigger_text() == "SUPER+BTN_MIDDLE"
            && binding.action() == &BindingAction::Quit(sweets_config::QuitMode::Confirm)
    }));
    assert!(config.bindings().iter().any(|binding| {
        binding.display_trigger_text() == "SUPER+z (release)"
            && binding.action() == &BindingAction::Quit(sweets_config::QuitMode::Confirm)
    }));
    assert!(load_source(source(), br#"sweets.bind("MOD+Y", "quit", "later")"#).is_err());
    assert!(config.bindings().iter().any(|binding| {
        binding.action() == &BindingAction::Quit(sweets_config::QuitMode::CloseWindows)
    }));
    assert!(
        load_source(
            source(),
            br#"sweets.bind("MOD+Y", {{"close"}, {"quit", "close_windows"}}, {repeating=true})"#,
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn binding_categories_reject_invalid_headings() {
    let oversized = format!("{:?}", "x".repeat(129));
    for value in ["true", r#""  ""#, r#""two\nlines""#, &oversized] {
        let lua = format!(r#"sweets.bind("F1", "close", {{ category = {value} }})"#);
        let error = load_source(source(), lua.as_bytes()).expect_err("invalid binding category");
        assert!(
            error.to_string().contains("binding option category"),
            "{error}"
        );
    }
}

#[test]
fn the_bindings_overlay_is_validated_at_the_boundary() -> Result<(), sweets_config::ConfigError> {
    let defaults = load_source(source(), b"")?;
    assert_eq!(defaults.bindings_overlay().columns(), 2);

    let configured = load_source(
        source(),
        br##"
sweets.bindings_overlay({
    columns = 3,
    background = "#10101080",
    category_color = "#91B5DC80",
    font = "Sans 12",
})
"##,
    )?;
    assert_eq!(configured.bindings_overlay().columns(), 3);
    assert_eq!(
        configured.bindings_overlay().background().channels(),
        [0x10, 0x10, 0x10, 0x80]
    );
    assert_eq!(
        configured.bindings_overlay().category_color().channels(),
        [0x91, 0xb5, 0xdc, 0x80]
    );
    assert_eq!(configured.bindings_overlay().font(), "Sans 12");

    for rejected in [
        r#"sweets.bindings_overlay({ columns = 0 })"#,
        r#"sweets.bindings_overlay({ columns = 5 })"#,
        r#"sweets.bindings_overlay({ text = "white" })"#,
        r#"sweets.bindings_overlay({ category_color = "white" })"#,
        r#"sweets.bindings_overlay({ font = " " })"#,
        r#"sweets.bindings_overlay({ page = 1 })"#,
        "sweets.bindings_overlay({}) sweets.bindings_overlay({})",
    ] {
        assert!(
            load_source(source(), rejected.as_bytes()).is_err(),
            "`{rejected}` should be rejected"
        );
    }
    Ok(())
}

#[test]
fn permission_rules_parse_into_a_policy_and_reject_what_would_weaken_it()
-> Result<(), sweets_config::ConfigError> {
    use sweets_config::{PermissionProtocol, PermissionSet};

    let default = load_source(source(), b"")?;
    assert!(!default.permissions().enforce());
    assert_eq!(
        default.permissions().grants(Some("/usr/bin/foot")),
        PermissionSet::ALL
    );

    let loaded = load_source(
        source(),
        br#"
        sweets.permissions({ enforce = true })
        sweets.permission({ program = { prefix = "/usr/bin/" }, protocol = { "screencopy", "data_control" }, mode = "allow" })
        sweets.permission({ program = "/usr/bin/evil", protocol = "screencopy", mode = "deny" })
        "#,
    )?;
    let policy = loaded.permissions();
    assert!(policy.enforce());
    assert_eq!(policy.rules().len(), 2);
    let evil = policy.grants(Some("/usr/bin/evil"));
    assert!(!evil.contains(PermissionProtocol::Screencopy));
    assert!(evil.contains(PermissionProtocol::DataControl));
    assert_eq!(policy.grants(Some("/opt/tool")), PermissionSet::NONE);

    for invalid in [
        // a misspelled protocol must not be dropped silently
        br#"sweets.permission({ program = "/a", protocol = "screen_copy", mode = "allow" })"#
            .as_slice(),
        br#"sweets.permission({ program = "/a", protocol = "screencopy" })"#.as_slice(),
        br#"sweets.permission({ program = "/a", protocol = {}, mode = "allow" })"#.as_slice(),
        br#"sweets.permission({ program = "/a", protocol = { "screencopy", "screencopy" }, mode = "allow" })"#.as_slice(),
        br#"sweets.permission({ program = "/a", protocol = "screencopy", mode = "ask" })"#
            .as_slice(),
        br#"sweets.permission({ program = "", protocol = "screencopy", mode = "allow" })"#
            .as_slice(),
        br#"sweets.permissions({ enforce = true }) sweets.permissions({ enforce = false })"#
            .as_slice(),
        br#"sweets.permissions({ enforced = true })"#.as_slice(),
    ] {
        let error = load_source(source(), invalid)
            .expect_err("an invalid permission must reject the complete candidate");
        assert_eq!(
            error.kind(),
            ConfigErrorKind::Invalid,
            "{}",
            String::from_utf8_lossy(invalid)
        );
    }
    Ok(())
}

#[test]
fn the_power_key_is_seen_wherever_it_is_bound() -> Result<(), sweets_config::ConfigError> {
    // `power_key = "compositor"` is inert with nothing bound to the key, so
    // the compositor warns; every set has to be searched or it warns wrongly
    assert!(!load_source(source(), br#"sweets.bind("MOD+q", "close")"#)?.binds_power_key());
    assert!(load_source(source(), br#"sweets.bind("XF86PowerOff", "quit")"#)?.binds_power_key());
    assert!(
        load_source(
            source(),
            br#"sweets.bind("MOD+Shift+XF86PowerOff", "quit")"#
        )?
        .binds_power_key()
    );
    assert!(
        load_source(
            source(),
            br#"
                sweets.mode("power", function()
                    sweets.bind("XF86PowerOff", "quit")
                    sweets.bind("Escape", "mode", "default")
                end)
            "#,
        )?
        .binds_power_key()
    );
    Ok(())
}

#[test]
fn set_column_width_uses_scrolling_lengths_in_bindings() -> Result<(), sweets_config::ConfigError> {
    use sweets_config::{BindingAction, ColumnWidth};

    let loaded = load_source(
        source(),
        br#"
            sweets.bind("MOD+Alt+4", "set_column_width", 0.333, { description = "One third" })
            sweets.bind("MOD+Alt+5", "set_column_width", 1)
            sweets.bind_scroll("MOD+ScrollUp", "set_column_width", 1200)
            sweets.bind("MOD+Alt+6", { { "set_column_width", 0.5 } })
        "#,
    )?;
    for (width, text) in [
        (ColumnWidth::Proportion(3_330), "0.333"),
        (ColumnWidth::Proportion(10_000), "1"),
        (ColumnWidth::Fixed(1_200), "1200"),
    ] {
        let action = loaded
            .bindings()
            .iter()
            .map(|binding| binding.action())
            .find(|action| **action == BindingAction::SetColumnWidth(width))
            .expect("width is retained in the binding");
        assert_eq!(action.name(), "set_column_width");
        assert_eq!(
            action.argument_text(loaded.binding_modes()).as_deref(),
            Some(text)
        );
    }
    assert!(loaded.bindings().iter().any(|binding| {
        matches!(binding.action(), BindingAction::Actions(actions)
            if actions.as_ref() == [BindingAction::SetColumnWidth(ColumnWidth::Proportion(5_000))])
    }));

    for invalid in ["nil", "0.01", "1.5", "16385", "0/0", "'0.5'", "{}"] {
        let config = format!(r#"sweets.bind("MOD+Alt+4", "set_column_width", {invalid})"#);
        let error = load_source(source(), config.as_bytes()).expect_err("invalid width");
        assert!(
            error.to_string().contains("set_column_width argument"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn tabs_validate_geometry_paints_and_typed_actions() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(source(), br##"
        sweets.tabs({ new_window = "group", new_tab_position = "end", height = 30, gap = 6, spacing = 8, corner_radius = 8, hide_when_single = true,
            middle_click_close = false, scroll_to_switch = false, titles = false,
            border = { width = 3, color = {"#00FFFF80", "#FF00FF80", angle = 45} },
            colors = { focused = {"#FF000080", "#00FF0080", angle = 90}, active = "#aaaaaa", inactive = "#222222", urgent = "#ffff00" },
            locked = { focused = {"#F7768E", "#7D0D2D", angle = 45}, active = "#7D0D2D" } })
        sweets.bind("MOD+G", "group_toggle")
        sweets.bind("MOD+Alt+G", "group_leave")
        sweets.bind("MOD+Alt+Left", "group_join_left")
        sweets.bind("MOD+Tab", "tab", "next")
        sweets.bind("MOD+Shift+Tab", "tab", 2)
        sweets.bind("MOD+Alt+Tab", "tab_move", "prev")
    "##)?;
    assert_eq!(
        loaded.tabs().new_window(),
        sweets_config::TabNewWindow::Group
    );
    assert_eq!(
        loaded.tabs().new_tab_position(),
        sweets_config::NewTabPosition::End
    );
    assert_eq!(
        sweets_config::TabsConfig::default().new_tab_position(),
        sweets_config::NewTabPosition::Next
    );
    assert_eq!(loaded.tabs().height(), 30);
    assert_eq!(loaded.tabs().gap(), 6);
    assert_eq!(loaded.tabs().spacing(), 8);
    assert!(!loaded.tabs().middle_click_close());
    assert!(!loaded.tabs().scroll_to_switch());
    assert!(!loaded.tabs().titles());
    assert!(sweets_config::TabsConfig::default().titles());
    assert!(sweets_config::TabsConfig::default().scroll_to_switch());
    assert!(sweets_config::TabsConfig::default().middle_click_close());
    assert_eq!(sweets_config::TabsConfig::default().spacing(), 0);
    assert_eq!(loaded.tabs().focused(false).angle(), 90);
    assert_eq!(loaded.tabs().focused(true).angle(), 45);
    assert_eq!(loaded.tabs().focused(true).stops().len(), 2);
    assert_eq!(
        stops(loaded.tabs().active(true)),
        vec![[0x7d, 0x0d, 0x2d, 0xff]]
    );
    assert_eq!(loaded.tabs().inactive(true), loaded.tabs().inactive(false));
    assert_eq!(loaded.tabs().border_width(), 3);
    assert_eq!(loaded.tabs().border_color().stops().len(), 2);
    assert_eq!(loaded.tabs().border_color().angle(), 45);
    assert_eq!(sweets_config::TabsConfig::default().border_width(), 0);
    let actions = loaded
        .bindings()
        .iter()
        .map(|binding| binding.action().name())
        .collect::<Vec<_>>();
    assert!(actions.contains(&"group_join_left"));
    assert!(actions.contains(&"tab_move"));
    for invalid in [
        "sweets.tabs({new_window = true})",
        "sweets.tabs({new_window = 'tab'})",
        "sweets.tabs({new_tab_position = true})",
        "sweets.tabs({new_tab_position = 'last'})",
        "sweets.window_rule({app_id='app', group=1})",
        "sweets.tabs({height = 0})",
        "sweets.tabs({gap = 65})",
        "sweets.tabs({spacing = -1})",
        "sweets.tabs({spacing = 65})",
        "sweets.tabs({spacing = 1.5})",
        "sweets.tabs({spacing = true})",
        "sweets.tabs({corner_radius = -1})",
        "sweets.tabs({border = true})",
        "sweets.tabs({border = {width = -1}})",
        "sweets.tabs({border = {width = 65}})",
        "sweets.tabs({border = {width = 1.5}})",
        "sweets.tabs({border = {width = true}})",
        "sweets.tabs({border = {color = 'invalid'}})",
        "sweets.tabs({border = {color = false}})",
        "sweets.tabs({border = {colors = '#ffffff'}})",
        "sweets.tabs({hide_when_single = 1})",
        "sweets.tabs({scroll_to_switch = 0})",
        "sweets.tabs({scroll_to_switch = 'false'})",
        "sweets.tabs({titles = 'false'})",
        "sweets.tabs({middle_click_close = 0})",
        "sweets.tabs({middle_click_close = 'false'})",
        "sweets.tabs({unknown = true})",
        "sweets.tabs({colors = {foo = '#ffffff'}})",
        "sweets.tabs({locked = true})",
        "sweets.tabs({locked = {urgent = '#ffffff'}})",
        "sweets.tabs({locked = {inactive = false}})",
        "sweets.tabs({}); sweets.tabs({})",
        "sweets.bind('MOD+Tab', 'tab', 0)",
        "sweets.bind('MOD+Tab', 'tab_move', 2)",
    ] {
        assert!(
            load_source(source(), invalid.as_bytes()).is_err(),
            "{invalid}"
        );
    }
    Ok(())
}

#[test]
fn tab_label_style_rejects_unknown_fields_and_unbounded_fonts() {
    for source_text in [
        "sweets.tabs({font=''})".to_owned(),
        format!("sweets.tabs({{font='{}'}})", "x".repeat(257)),
        "sweets.tabs({align='right'})".to_owned(),
        "sweets.tabs({icons=1})".to_owned(),
        "sweets.tabs({text={misspelled='#ffffff'}})".to_owned(),
        "sweets.tabs({text={urgent='bad'}})".to_owned(),
    ] {
        assert!(
            load_source(source(), source_text.as_bytes()).is_err(),
            "{source_text}"
        );
    }
    let config = load_source(
        source(),
        br##"sweets.tabs({font='Sans 12',align='center',icons=false,text={focused='#12345678'}})"##,
    )
    .expect("valid label style");
    assert_eq!(config.tabs().align(), sweets_config::TabAlign::Center);
    assert_eq!(config.tabs().text()[0].channels(), [0x12, 0x34, 0x56, 0x78]);
}

#[test]
fn custom_acceleration_curves_validate_and_overlay() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"
        sweets.input({ accel_profile = "custom", accel_speed = 0.5,
            accel_curve = { step = 1, points = { 0, 1, 2.5 } } })
        sweets.input("mouse", { accel_profile = "custom",
            scroll_curve = { step = 0.1, points = { 0, 0.015 } } })
        sweets.input("name:Precise", { accel_profile = "custom",
            accel_curve = { step = 0.5, points = { 0, 0.25 } } })
    "#,
    )?;
    let mouse = config
        .input()
        .resolve("Precise mouse", true, false)
        .settings();
    assert_eq!(mouse.accel_profile(), Some(AccelProfile::Custom));
    let curve = mouse.accel_curve().expect("name overlay curve");
    assert_eq!(curve.step(), 0.5);
    assert_eq!(curve.points().collect::<Vec<_>>(), [0.0, 0.25]);
    assert_eq!(
        mouse.scroll_curve().expect("mouse scroll curve").step(),
        0.1
    );
    let touchpad = config.input().resolve("touchpad", true, true).settings();
    assert_eq!(
        touchpad.accel_curve().expect("global motion curve").step(),
        1.0
    );
    assert!(touchpad.scroll_curve().is_none());
    let maximum = format!(
        "sweets.input({{ accel_profile = 'custom', accel_curve = {{ step = 1, points = {{ {} }} }} }})",
        vec!["0"; 64].join(",")
    );
    assert!(load_source(source(), maximum.as_bytes()).is_ok());
    Ok(())
}

#[test]
fn custom_acceleration_rejects_malformed_curves_with_field_errors() {
    let curves = [
        "false",
        "{}",
        "{ step = 1 }",
        "{ points = {0,1} }",
        "{ step = 0, points = {0,1} }",
        "{ step = -1, points = {0,1} }",
        "{ step = 1/0, points = {0,1} }",
        "{ step = 0/0, points = {0,1} }",
        "{ step = 1, points = {} }",
        "{ step = 1, points = {0} }",
        "{ step = 1, points = {0,-1} }",
        "{ step = 1, points = {0,1/0} }",
        "{ step = 1, points = {0,0/0} }",
        "{ step = 1, points = {0,'1'} }",
        "{ step = 1, points = {[1]=0,[3]=1} }",
        "{ step = 1, points = {0,1, typo=2} }",
        "{ step = 1, points = {[0]=0,[1]=1} }",
        "{ step = 1, points = {0,1}, typo = 1 }",
    ];
    for field in ["accel_curve", "scroll_curve"] {
        for curve in curves
            .into_iter()
            .map(str::to_owned)
            .chain(std::iter::once(format!(
                "{{ step = 1, points = {{ {} }} }}",
                vec!["0"; 65].join(",")
            )))
        {
            let text = format!("sweets.input({{ accel_profile = 'custom', {field} = {curve} }})");
            let error = load_source(source(), text.as_bytes()).expect_err(&text);
            assert!(error.to_string().contains(field), "{error}");
        }
        for profile in ["", "accel_profile = 'flat',", "accel_profile = 'adaptive',"] {
            let text =
                format!("sweets.input({{ {profile} {field} = {{ step = 1, points = {{0,1}} }} }})");
            let error = load_source(source(), text.as_bytes()).expect_err(&text);
            assert!(error.to_string().contains(field), "{error}");
            assert!(error.to_string().contains("custom"), "{error}");
        }
    }
}

#[test]
fn render_budget_rejects_unusable_values_and_a_known_refresh_overrun()
-> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"sweets.monitor("DP-1", { max_render_time = 3 })"#,
    )?;
    assert_eq!(
        loaded.monitor_rules()[0]
            .max_render_time()
            .map(sweets_config::MaxRenderTime::milliseconds),
        Some(3)
    );
    for value in ["0", "-1", "1001", "1.5", "true", "'3'", "0/0", "math.huge"] {
        let text = format!("sweets.monitor('DP-1', {{ max_render_time = {value} }})");
        assert!(load_source(source(), text.as_bytes()).is_err(), "{value}");
    }
    assert!(load_source(source(), br#"sweets.monitor("DP-1", { mode = {2560, 1440}, refresh_hz = 144, max_render_time = 7 })"#).is_err());
    Ok(())
}

#[test]
fn workspace_move_actions_keep_their_follow_override() -> Result<(), Box<dyn std::error::Error>> {
    for follow in [None, Some(true), Some(false)] {
        let options = follow.map_or(String::new(), |follow| format!(", {{ follow = {follow} }}"));
        for (action, expected) in [
            (
                r#""workspace_move", 2"#,
                BindingAction::MoveToWorkspace(2, follow),
            ),
            (
                r#""workspace_move_column", 2"#,
                BindingAction::MoveColumnToWorkspace(2, follow),
            ),
            (
                r#""workspace_move_empty""#,
                BindingAction::MoveToEmptyWorkspace(follow),
            ),
            (
                r#""workspace_move_relative_next""#,
                BindingAction::MoveToRelativeWorkspace(CycleDirection::Next, follow),
            ),
            (
                r#""workspace_move_relative_prev""#,
                BindingAction::MoveToRelativeWorkspace(CycleDirection::Previous, follow),
            ),
            (
                r#""move_or_workspace_left""#,
                BindingAction::MoveOrWorkspace(Direction::Left, follow),
            ),
        ] {
            let lua = format!(r#"sweets.bind("F10", {action}{options})"#);
            let config = load_source(source(), lua.as_bytes())?;
            assert!(
                config
                    .bindings()
                    .iter()
                    .any(|binding| binding.action() == &expected),
                "{lua}"
            );
        }
    }
    Ok(())
}

#[test]
fn workspace_move_follow_rejects_unsupported_options() {
    for (lua, message) in [
        (
            r#"sweets.bind("F10", "workspace_move", 2, { follow = "false" })"#,
            "boolean",
        ),
        (
            r#"sweets.bind("F10", "workspace", 2, { follow = false })"#,
            "accepted only by",
        ),
        (
            r#"sweets.bind("F10", { {"workspace_move", 2} }, { follow = false })"#,
            "action list",
        ),
    ] {
        let error = load_source(source(), lua.as_bytes()).expect_err(lua);
        assert!(
            error.to_string().contains("binding option follow"),
            "{error}"
        );
        assert!(error.to_string().contains(message), "{error}");
    }
}

#[test]
fn monitors_and_rules_share_the_pair_check_and_keep_their_own_wording() {
    for (declaration, field, entries) in [
        (
            r#"sweets.monitor("A", { position = PAIR })"#,
            "monitor position",
            "integers",
        ),
        (
            r#"sweets.monitor("A", { mode = PAIR })"#,
            "monitor mode",
            "integers",
        ),
        (
            r#"sweets.window_rule({ app_id = "a", floating = true, size = PAIR })"#,
            "window rule size",
            "values",
        ),
    ] {
        let load = |pair: &str| {
            sweets_config::load_source("pair.lua", declaration.replace("PAIR", pair).as_bytes())
        };
        load("{ 800, 600 }").expect("a plain pair is valid");
        for (pair, problem) in [
            ("{ 800 }", format!("must contain exactly two {entries}")),
            ("{ nil, 600 }", "must not contain holes".to_owned()),
            (
                "{ 800, 600, x = 1 }",
                "keys must be consecutive integers".to_owned(),
            ),
        ] {
            let error = load(pair).expect_err(pair).to_string();
            assert!(error.contains(&format!("{field} {problem}")), "{error}");
        }
    }
}
