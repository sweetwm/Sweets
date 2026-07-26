use std::path::Path;

use sweets_config::{Config, ConfigErrorKind, load_source};

fn source() -> &'static Path {
    Path::new("/test/sweets.lua")
}

#[test]
fn empty_sections_preserve_authoritative_defaults() -> Result<(), sweets_config::ConfigError> {
    let loaded = load_source(
        source(),
        br#"
            sweets.general({})
            sweets.layout({})
            sweets.keyboard({})
        "#,
    )?;
    assert_eq!(loaded, Config::default());
    assert_eq!(loaded.general().background().channels(), [6, 8, 10, 255]);
    assert_eq!(loaded.layout().master_percent(), 50);
    assert_eq!(loaded.keyboard().repeat_delay(), 200);
    assert_eq!(loaded.keyboard().repeat_rate(), 25);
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

            sweets.general({ background = "#123456CC" })
            sweets.layout({ master = master })
            sweets.keyboard({
                rules = "evdev",
                model = "pc105",
                layout = "us,lv",
                variant = ",apostrophe",
                options = "grp:win_space_toggle",
                repeat_delay = 600,
                repeat_rate = 30,
            })
        "##,
    )?;

    assert_eq!(
        loaded.general().background().channels(),
        [0x12, 0x34, 0x56, 0xcc]
    );
    assert_eq!(loaded.layout().master_percent(), 50);
    assert_eq!(loaded.keyboard().rules(), "evdev");
    assert_eq!(loaded.keyboard().model(), "pc105");
    assert_eq!(loaded.keyboard().layout(), "us,lv");
    assert_eq!(loaded.keyboard().variant(), ",apostrophe");
    assert_eq!(loaded.keyboard().options(), "grp:win_space_toggle");
    assert_eq!(loaded.keyboard().repeat_delay(), 600);
    assert_eq!(loaded.keyboard().repeat_rate(), 30);
    Ok(())
}

#[test]
fn schema_rejects_unknown_invalid_and_duplicate_values() {
    let cases: &[&[u8]] = &[
        br#"sweets.general({ typo = true })"#,
        br#"sweets.layout({ master = "50" })"#,
        br#"sweets.layout({ master = 91 })"#,
        br#"sweets.keyboard({ layout = "\0" })"#,
        br#"sweets.general({}); sweets.general({})"#,
        br#"sweets.keyboard({ [1] = "us" })"#,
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
fn sandbox_and_resource_limits_fail_closed() {
    let unavailable = load_source(
        source(),
        br#"
            assert(io == nil)
            assert(os == nil)
            assert(package == nil)
            assert(debug == nil)
            assert(load == nil)
            assert(dofile == nil)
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
