use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

use sweets_config::{
    CONFIG_INCLUDE_DEPTH_LIMIT, CONFIG_SOURCE_FILE_LIMIT, ConfigErrorKind, Edges, load_explicit,
    load_explicit_attempt,
};

static FIXTURE_ID: AtomicU64 = AtomicU64::new(0);

#[test]
fn nested_includes_execute_inline_and_report_the_source_graph() -> Result<(), Box<dyn Error>> {
    let fixture = Fixture::new("nested")?;
    fixture.write(
        "sweets.lua",
        r#"
            sweets.include("parts/layout.lua")
            sweets.include("rules.lua")
            sweets.window_rule({ app_id = "foot", workspace = 3 })
            sweets.window_rule({ app_id = "foot", opacity = 0.7 })
        "#,
    )?;
    fixture.write(
        "parts/layout.lua",
        r#"
            sweets.layout({ master = 62 })
            sweets.include("bindings.lua")
        "#,
    )?;
    fixture.write("parts/bindings.lua", r#"sweets.bind("MOD+F12", "close")"#)?;
    fixture.write(
        "rules.lua",
        r#"
            sweets.window_rule({ app_id = "foot", floating = true })
            sweets.window_rule({ backend = "xdg", opacity = 0.8 })
        "#,
    )?;

    let attempt = load_explicit_attempt(fixture.path("sweets.lua"))?;
    let sources = attempt
        .source_graph()
        .sources()
        .iter()
        .map(|source| {
            source
                .canonical()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sources,
        ["sweets.lua", "layout.lua", "bindings.lua", "rules.lua"]
    );
    let loaded = attempt.into_result()?;
    assert_eq!(loaded.config().layout().master_percent(), 62);
    assert_eq!(loaded.config().window_rules().len(), 4);
    let identity = sweets_config::ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
    assert_eq!(
        loaded
            .config()
            .resolve_view_appearance(&identity)
            .opacity()
            .value(),
        0.7
    );
    Ok(())
}

#[test]
fn repeats_cycles_and_escaped_paths_are_rejected() -> Result<(), Box<dyn Error>> {
    let fixture = Fixture::new("trust")?;
    fixture.write("leaf.lua", "sweets.gaps({ inner = 7 })")?;

    fixture.write(
        "repeat.lua",
        r#"sweets.include("leaf.lua"); sweets.include("leaf.lua")"#,
    )?;
    assert_error_contains(&fixture.path("repeat.lua"), "more than once");

    fixture.write("cycle-a.lua", r#"sweets.include("cycle-b.lua")"#)?;
    fixture.write("cycle-b.lua", r#"sweets.include("cycle-a.lua")"#)?;
    assert_error_contains(&fixture.path("cycle-a.lua"), "include cycle");

    fixture.write("escape.lua", r#"sweets.include("../outside.lua")"#)?;
    assert_error_contains(&fixture.path("escape.lua"), "must not contain `..`");

    let absolute = fixture.path("leaf.lua");
    fixture.write("absolute.lua", &format!("sweets.include({absolute:?})"))?;
    assert_error_contains(&fixture.path("absolute.lua"), "must be relative");

    fs::create_dir(fixture.path("directory.lua"))?;
    fixture.write("special.lua", r#"sweets.include("directory.lua")"#)?;
    assert_error_contains(&fixture.path("special.lua"), "regular file");
    Ok(())
}

#[test]
fn missing_and_symlinked_sources_stay_inside_the_root() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new("source-graph")?;
    fixture.write("sweets.lua", r#"sweets.include("missing.lua")"#)?;
    let attempt = load_explicit_attempt(fixture.path("sweets.lua"))?;
    let missing = fixture.path("missing.lua");
    assert!(
        attempt
            .watch_paths()
            .iter()
            .any(|candidate| candidate == &missing)
    );
    let retry_paths = attempt.source_graph().retry_paths();
    assert_eq!(retry_paths.len(), 1);
    assert_eq!(retry_paths[0], missing);
    assert!(attempt.into_result().is_err());

    fixture.write("missing.lua", "sweets.gaps({ inner = 19 })")?;
    let recovered = load_explicit(fixture.path("sweets.lua"))?;
    assert_eq!(recovered.gaps().inner(), 19);

    fixture.write("inside.lua", "sweets.gaps({ outer = 23 })")?;
    symlink(fixture.path("inside.lua"), fixture.path("inside-link.lua"))?;
    fixture.write("inside-root.lua", r#"sweets.include("inside-link.lua")"#)?;
    assert_eq!(
        load_explicit(fixture.path("inside-root.lua"))?
            .gaps()
            .outer(),
        Edges::uniform(23)
    );

    let outside = fixture.root.parent().unwrap_or(&fixture.root).join(format!(
        "outside-{}-{}.lua",
        process::id(),
        FIXTURE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&outside, "sweets.gaps({ inner = 1 })")?;
    symlink(&outside, fixture.path("outside-link.lua"))?;
    fixture.write("outside-root.lua", r#"sweets.include("outside-link.lua")"#)?;
    assert_error_contains(&fixture.path("outside-root.lua"), "escapes permitted root");
    fs::remove_file(outside)?;
    Ok(())
}

#[test]
fn include_resource_limits_are_candidate_wide() -> Result<(), Box<dyn Error>> {
    let deep = Fixture::new("deep")?;
    for index in 0..=CONFIG_INCLUDE_DEPTH_LIMIT {
        let body = format!(r#"sweets.include("{}.lua")"#, index + 1);
        deep.write(&format!("{index}.lua"), &body)?;
    }
    deep.write(
        &format!("{}.lua", CONFIG_INCLUDE_DEPTH_LIMIT + 1),
        "sweets.gaps({ inner = 3 })",
    )?;
    assert_error_contains(
        &deep.path("0.lua"),
        &format!("{CONFIG_INCLUDE_DEPTH_LIMIT}-file depth limit"),
    );

    let many = Fixture::new("count")?;
    let mut root = String::new();
    for index in 0..CONFIG_SOURCE_FILE_LIMIT {
        root.push_str(&format!("sweets.include(\"part-{index}.lua\")\n"));
        many.write(&format!("part-{index}.lua"), "-- bounded source")?;
    }
    many.write("sweets.lua", &root)?;
    assert_error_contains(&many.path("sweets.lua"), "source count exceeds");
    let missing = (0..CONFIG_SOURCE_FILE_LIMIT)
        .map(|index| format!("sweets.include('absent-{index}.lua', {{ optional = true }})\n"))
        .collect::<String>();
    many.write("sweets.lua", &missing)?;
    assert_error_contains(&many.path("sweets.lua"), "source count exceeds");

    let aggregate = Fixture::new("aggregate")?;
    aggregate.write(
        "sweets.lua",
        r#"
            sweets.include("one.lua")
            sweets.include("two.lua")
            sweets.include("three.lua")
        "#,
    )?;
    let large_comment = format!("--{}", "x".repeat(180 * 1024));
    for name in ["one.lua", "two.lua", "three.lua"] {
        aggregate.write(name, &large_comment)?;
    }
    let error = load_explicit(aggregate.path("sweets.lua"))
        .expect_err("aggregate source bytes must be bounded");
    assert_eq!(error.kind(), ConfigErrorKind::SourceTooLarge);

    let slow = Fixture::new("slow")?;
    slow.write(
        "sweets.lua",
        r#"sweets.include("loop.lua", { optional = true })"#,
    )?;
    slow.write("loop.lua", "while true do end")?;
    assert_error_contains(&slow.path("sweets.lua"), "configuration resource limit");
    Ok(())
}

#[test]
fn included_validation_errors_identify_leaf_line_and_root() -> Result<(), Box<dyn Error>> {
    let fixture = Fixture::new("diagnostic")?;
    fixture.write("sweets.lua", r#"sweets.include("leaf.lua")"#)?;
    fixture.write("leaf.lua", "sweets.general({})\nsweets.general({})\n")?;
    let error = load_explicit(fixture.path("sweets.lua"))
        .expect_err("duplicate singleton section must reject the candidate");
    assert_eq!(error.path(), Some(fixture.path("leaf.lua").as_path()));
    let diagnostic = error.to_string();
    assert!(diagnostic.contains("leaf.lua"));
    assert!(diagnostic.contains("]:2:"), "{diagnostic}");
    assert!(diagnostic.contains("root "));
    Ok(())
}

#[test]
fn included_unknown_globals_identify_the_failing_leaf() -> Result<(), Box<dyn Error>> {
    let fixture = Fixture::new("unknown-global")?;
    fixture.write("sweets.lua", r#"sweets.include("leaf.lua")"#)?;
    fixture.write("leaf.lua", "sweets.input({ natural_scroll = falsed })\n")?;

    let error = load_explicit(fixture.path("sweets.lua"))
        .expect_err("an unknown include global must reject the candidate");
    assert_eq!(error.path(), Some(fixture.path("leaf.lua").as_path()));
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains("unknown global `falsed`"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("leaf.lua"), "{diagnostic}");
    assert!(diagnostic.contains("]:1:"), "{diagnostic}");
    assert!(diagnostic.contains("root "), "{diagnostic}");
    Ok(())
}

#[test]
fn animation_shaders_load_through_the_source_boundary() -> Result<(), Box<dyn Error>> {
    let fixture = Fixture::new("shader")?;
    let shader = "vec4 sweets_window(vec2 c) { return sweets_sample(c); }\n";
    fixture.write("shaders/open.glsl", shader)?;
    let open = |fields: &str| {
        format!("sweets.animations({{ window_open = {{ type = \"shader\", {fields} }} }})")
    };
    // travel fields are ignored under a shader, as they are under a fade
    fixture.write(
        "sweets.lua",
        &open(r#"shader = "shaders/open.glsl", scale = 0.2, direction = "auto""#),
    )?;
    let attempt = load_explicit_attempt(fixture.path("sweets.lua"))?;
    assert!(attempt.source_graph().sources().iter().any(|source| {
        source
            .canonical()
            .is_some_and(|path| path.ends_with("shaders/open.glsl"))
    }));
    let loaded = attempt.into_result()?;
    let open_shader = loaded.config().animation_shaders().window_open();
    assert_eq!(open_shader.map(|shader| &**shader.source()), Some(shader));
    assert_eq!(
        loaded.config().animations().window_open().effect(),
        sweets_config::WindowAnimationType::Shader
    );

    fixture.write(
        "sweets.lua",
        r#"sweets.animations({ window_close = { type = "shader", shader = "shaders/open.glsl" } })"#,
    )?;
    let loaded = load_explicit(fixture.path("sweets.lua"))?;
    assert!(loaded.animation_shaders().window_close().is_some());
    assert!(loaded.animation_shaders().window_open().is_none());

    fixture.write("shaders/versioned.glsl", "// wipe\n#version 300 es\n")?;
    fixture.write("big.glsl", &"/".repeat(64 * 1024 + 1))?;
    let rejected = [
        (open(r#"shader = "missing.glsl""#), "cannot resolve"),
        (open(r#"shader = "../outside.glsl""#), "must not contain `..`"),
        (open(r#"shader = "shaders/versioned.glsl""#), "versioned.glsl:2:"),
        (open(r#"shader = "big.glsl""#), "byte per-file limit"),
        (open(""), "requires shader"),
        (
            r#"sweets.animations({ window_open = { shader = "shaders/open.glsl" } })"#.to_owned(),
            "requires type = \"shader\"",
        ),
        (
            r#"sweets.animations({ window_minimize = { type = "shader" } })"#.to_owned(),
            "cannot be shader",
        ),
        (
            r#"sweets.window_rule({ app_id = "foot", animation = { open = { type = "shader" } } })"#
                .to_owned(),
            "cannot be shader",
        ),
    ];
    for (source, expected) in rejected {
        fixture.write("sweets.lua", &source)?;
        assert_error_contains(&fixture.path("sweets.lua"), expected);
    }
    Ok(())
}

#[test]
fn optional_absence_retains_safe_creation_dependencies() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new("optional")?;
    fixture.write(
        "sweets.lua",
        r#"sweets.include("alias.lua", { optional = true })"#,
    )?;
    symlink("parts/machine.lua", fixture.path("alias.lua"))?;
    let attempt = load_explicit_attempt(fixture.path("sweets.lua"))?;
    let graph = attempt.source_graph();
    assert_eq!(graph.sources().len(), 2);
    assert!(graph.sources()[1].canonical().is_none());
    assert!(graph.sources()[1].retry_on_creation());
    assert!(
        attempt
            .watch_paths()
            .contains(&fixture.path("parts/machine.lua"))
    );
    assert!(attempt.into_result().is_ok());

    fixture.write("parts/machine.lua", "sweets.gaps({ inner = 23 })")?;
    let loaded = load_explicit(fixture.path("sweets.lua"))?;
    assert_eq!(loaded.gaps().inner(), 23);
    fixture.write("parts/machine.lua", "sweets.gaps({ inner = 'invalid' })")?;
    assert_error_contains(&fixture.path("sweets.lua"), "inner");

    fs::remove_file(fixture.path("parts/machine.lua"))?;
    fs::remove_file(fixture.path("alias.lua"))?;
    fixture.write("parts/inside.lua", "sweets.gaps({ inner = 29 })")?;
    symlink("parts/absent/../inside.lua", fixture.path("alias.lua"))?;
    let attempt = load_explicit_attempt(fixture.path("sweets.lua"))?;
    assert!(
        attempt
            .watch_paths()
            .contains(&fixture.path("parts/absent"))
    );
    assert!(attempt.into_result().is_ok());
    fs::create_dir(fixture.path("parts/absent"))?;
    assert_eq!(
        load_explicit(fixture.path("sweets.lua"))?.gaps().inner(),
        29
    );
    fs::remove_file(fixture.path("alias.lua"))?;
    symlink("../missing-outside.lua", fixture.path("alias.lua"))?;
    let attempt = load_explicit_attempt(fixture.path("sweets.lua"))?;
    assert!(
        attempt
            .watch_paths()
            .iter()
            .all(|path| path.starts_with(&fixture.root))
    );
    assert!(
        attempt
            .into_result()
            .expect_err("missing escape")
            .to_string()
            .contains("escapes permitted root")
    );
    Ok(())
}

#[test]
fn optional_only_ignores_missing_sources_and_validates_its_options() -> Result<(), Box<dyn Error>> {
    use std::os::unix::{
        fs::{PermissionsExt, symlink},
        net::UnixListener,
    };

    let fixture = Fixture::new("optional-errors")?;
    for call in [
        "sweets.include()",
        "sweets.include('absent', {}, true)",
        "sweets.include('absent', true)",
        "sweets.include('absent', {optional='yes'})",
        "sweets.include('absent', {typo=true})",
        "sweets.include('absent', {[1]=true})",
        "sweets.include('absent', {optional=false})",
        "sweets.include('../absent', {optional=true})",
    ] {
        fixture.write("sweets.lua", call)?;
        assert!(load_explicit(fixture.path("sweets.lua")).is_err(), "{call}");
    }
    fixture.write("sweets.lua", "sweets.include('leaf', {optional=true})")?;
    fs::create_dir(fixture.path("leaf"))?;
    assert_error_contains(&fixture.path("sweets.lua"), "regular file");
    fs::remove_dir(fixture.path("leaf"))?;
    let socket = UnixListener::bind(fixture.path("leaf"))?;
    assert_error_contains(&fixture.path("sweets.lua"), "regular file");
    drop(socket);
    fs::remove_file(fixture.path("leaf"))?;
    symlink("leaf", fixture.path("leaf"))?;
    assert!(load_explicit(fixture.path("sweets.lua")).is_err());
    fs::remove_file(fixture.path("leaf"))?;
    fixture.write("leaf", "not valid Lua !")?;
    assert!(load_explicit(fixture.path("sweets.lua")).is_err());
    fs::set_permissions(fixture.path("leaf"), fs::Permissions::from_mode(0o000))?;
    if fs::File::open(fixture.path("leaf")).is_err() {
        assert_error_contains(&fixture.path("sweets.lua"), "cannot open");
    }
    Ok(())
}

fn assert_error_contains(path: &Path, expected: &str) {
    let error = load_explicit(path).expect_err("configuration unexpectedly loaded");
    assert!(
        error.to_string().contains(expected),
        "expected `{expected}` in `{error}`"
    );
}

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Result<Self, Box<dyn Error>> {
        let id = FIXTURE_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "sweets-config-include-{label}-{}-{id}",
            process::id()
        ));
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn write(&self, relative: &str, source: &str) -> Result<(), Box<dyn Error>> {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, source)?;
        Ok(())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
