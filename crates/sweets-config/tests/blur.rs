use std::path::Path;

use sweets_config::{BlurMode, BlurNoise, BlurStrength, ConfigErrorKind, load_source};

fn source() -> &'static Path {
    Path::new("/test/blur.lua")
}

#[test]
fn scene_blur_uses_typed_bounded_values() -> Result<(), sweets_config::ConfigError> {
    let config = load_source(
        source(),
        br#"sweets.blur({ enabled = true, mode = "scene", strength = 15, noise = 0.25 })"#,
    )?;
    assert!(config.blur().enabled());
    assert_eq!(config.blur().mode(), BlurMode::Scene);
    assert_eq!(
        config.blur().strength(),
        BlurStrength::new(15).expect("test strength is valid")
    );
    assert_eq!(
        config.blur().noise(),
        BlurNoise::new(0.25).expect("test noise is valid")
    );
    Ok(())
}

#[test]
fn optimized_mode_is_the_enabled_default_and_invalid_values_are_rejected() {
    let optimized = load_source(source(), br#"sweets.blur({ enabled = true })"#)
        .expect("optimized mode should be available");
    assert_eq!(optimized.blur().mode(), BlurMode::Optimized);

    for invalid in [
        r#"sweets.blur({ enabled = true, mode = "fast" })"#,
        r#"sweets.blur({ enabled = true, mode = "scene", strength = 0 })"#,
        r#"sweets.blur({ enabled = true, mode = "scene", strength = 16 })"#,
        r#"sweets.blur({ enabled = true, mode = "scene", noise = -0.01 })"#,
        r#"sweets.blur({ enabled = true, mode = "scene", noise = 0.26 })"#,
        r#"sweets.blur({ enabled = true, mode = "scene", noise = 0/0 })"#,
    ] {
        let error = load_source(source(), invalid.as_bytes())
            .expect_err("invalid blur configuration must reject the complete candidate");
        assert_eq!(error.kind(), ConfigErrorKind::Invalid, "{invalid}");
    }
}
