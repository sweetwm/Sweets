use std::path::Path;

use sweets_config::{BackgroundBase, ConfigError, load_source};

#[test]
fn background_artwork_rejects_invalid_types_paths_and_bounds() {
    for value in [
        "true",
        "220",
        "'logo.svg'",
        "{ source = '' }",
        "{ source = 'builtin:other' }",
        "{ source = 'https://example.com/logo.svg' }",
        "{ source = '~other/logo.svg' }",
        "{ width = 0 }",
        "{ width = 1025 }",
        "{ width = 2.5 }",
        "{ opacity = -1 }",
        "{ opacity = 101 }",
        "{ opacity = 0/0 }",
        "{ position = 'left' }",
    ] {
        let source = format!("sweets.general({{ background_artwork = {value} }})");
        let error = load_source(Path::new("artwork.lua"), source.as_bytes()).expect_err(value);
        assert!(error.to_string().contains("background_artwork"), "{error}");
    }
    for value in [
        "false",
        "{}",
        "{ source = '~/logo.svg', width = 8, opacity = 0 }",
        "{ source = '/logo.svg', width = 1024, opacity = 100 }",
    ] {
        let source = format!("sweets.general({{ background_artwork = {value} }})");
        load_source(Path::new("artwork.lua"), source.as_bytes()).expect(value);
    }
}

#[test]
fn generated_backgrounds_validate_nested_modes_and_resource_bounds() {
    for paint in [
        r##"{ mode = "gradient", top_left = "#ff0000", top_right = "#00ff00", bottom_left = "#0000ff" }"##,
        r##"{ mode = "radial", center = "#ffffff", edge = "#000000", radius = 0 }"##,
        r##"{ mode = "radial", center = "#ffffff", edge = "#000000", center_x = 101 }"##,
        r##"{ mode = "radial", center = "#ffffff", edge = "#000000", radius = 0/0 }"##,
        r##"{ mode = "radial", center = "#ffffff80", edge = "#000000" }"##,
        r##"{ mode = "solid", color = "#000000", radius = 20 }"##,
        r##"{ mode = "layered", base = { mode = "layered", base = "#000000", blobs = {} }, blobs = {} }"##,
        r##"{ mode = "layered", base = "#00000080", blobs = {} }"##,
        r##"{ mode = "layered", base = "#000000", blobs = { [2] = { color = "#ffffff" } } }"##,
        r##"{ mode = "layered", base = "#000000", blobs = { named = { color = "#ffffff" } } }"##,
        r##"{ mode = "layered", base = "#000000", blobs = { { color = "#ffffff", opacity = 101 } } }"##,
        r##"{ mode = "layered", base = "#000000", blobs = { { color = "#ffffff", radius = 401 } } }"##,
        r##"(function() local blobs = {}; for i = 1, 9 do blobs[i] = { color = "#ffffff" } end; return { mode = "layered", base = "#000000", blobs = blobs } end)()"##,
    ] {
        for assignment in [
            format!("sweets.general({{ background = {paint} }})"),
            format!("sweets.monitor(\"BG-1\", {{ background = {paint} }})"),
        ] {
            let error = load_source(Path::new("background.lua"), assignment.as_bytes())
                .expect_err(&assignment);
            assert!(error.to_string().contains("background"), "{error}");
        }
    }
}

#[test]
fn monitor_background_replaces_the_complete_paint() -> Result<(), ConfigError> {
    let loaded = load_source(
        Path::new("background.lua"),
        br##"
        sweets.general({ background = {
            mode = "layered",
            base = { mode = "gradient", top_left = "#ff0000", top_right = "#00ff00",
                     bottom_left = "#0000ff", bottom_right = "#ffffff" },
            blobs = { { color = "#ffffff80", opacity = 50, x = 0, y = 100, radius = 400 } },
        } })
        sweets.monitor("BG-1", { background = {
            mode = "radial", center = "#ffffff", edge = "#000000",
        } })
    "##,
    )?;
    let global = loaded.general().background();
    assert!(matches!(global.base(), BackgroundBase::Gradient(_)));
    assert_eq!(global.blobs().len(), 1);
    let monitor = loaded.monitor_rules()[0]
        .background()
        .expect("explicit paint");
    assert!(matches!(monitor.base(), BackgroundBase::Radial(_)));
    assert!(monitor.blobs().is_empty());
    Ok(())
}
