use std::{fs, path::Path};

use super::{IconLookup, IconResolver, desktop::DataPaths};

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("fixture parent")).expect("icon fixture");
    fs::write(path, text).expect("icon fixture");
}

#[test]
fn icon_fallback_respects_identity_theme_and_cache_precedence() {
    let directory = std::env::temp_dir().join(format!(
        "sweets-icons-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("icon fixture")
            .as_nanos()
    ));
    fs::create_dir(&directory).expect("icon fixture");
    let root = directory.as_path();
    let index =
        "[Icon Theme]\nDirectories=32/apps\nInherits=parent\n[32/apps]\nSize=32\nType=Fixed\n";
    write(root, "icons/chosen/index.theme", index);
    write(
        root,
        "icons/parent/index.theme",
        index.replace("parent", "chosen").as_str(),
    );
    write(root, "icons/hicolor/index.theme", index);
    let svg = |color| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"32\" height=\"32\"><rect width=\"32\" height=\"32\" fill=\"{color}\"/></svg>"
        )
    };
    for (path, color) in [
        ("chosen/named", "#ff0000"),
        ("chosen/exact", "#00ff00"),
        ("parent/last", "#0000ff"),
        ("hicolor/class", "#ffff00"),
    ] {
        write(
            root,
            &format!(
                "icons/{}/32/apps/{}.svg",
                path.split('/').next().expect("theme"),
                path.split('/').nth(1).expect("icon name")
            ),
            &svg(color),
        );
    }
    for (id, icon, class) in [
        ("org.test.App", "exact", "other"),
        ("another.App", "last", "unused"),
        ("legacy", "class", "LegacyClass"),
    ] {
        write(
            root,
            &format!("applications/{id}.desktop"),
            &format!("[Desktop Entry]\nIcon={icon}\nStartupWMClass={class}\n"),
        );
    }
    write(
        root,
        "applications/org.hidden.App.desktop",
        "[Desktop Entry]\nHidden=true\nIcon=exact\n",
    );
    write(
        root,
        "applications/org.missing.App.desktop",
        "[Desktop Entry]\nIcon=not-installed\n",
    );
    let data_dirs = std::env::join_paths(
        (0..85)
            .map(|index| root.join(format!("missing-{index}")))
            .chain(std::iter::once(root.to_owned())),
    )
    .expect("data directory list");
    let paths = DataPaths::from_environment_values(None, None, Some(data_dirs));
    let mut resolver = IconResolver::new(paths);
    let lookup = |name: Option<&str>, app: &str| IconLookup {
        name: name.map(str::to_owned),
        app_id: app.to_owned(),
    };
    let resolve = |resolver: &mut IconResolver, key: &IconLookup| {
        resolver
            .resolve(key, Some("chosen"), 32, 1)
            .expect("icon fixture")
    };
    assert_eq!(
        &resolve(&mut resolver, &lookup(Some("named"), "org.test.App")).pixels[..4],
        &[255, 0, 0, 255]
    );
    assert_eq!(
        &resolve(&mut resolver, &lookup(None, "org.test.App")).pixels[..4],
        &[0, 255, 0, 255]
    );
    assert_eq!(
        &resolve(&mut resolver, &lookup(None, "aPP")).pixels[..4],
        &[0, 0, 255, 255]
    );
    assert_eq!(
        &resolve(&mut resolver, &lookup(None, "LegacyClass")).pixels[..4],
        &[255, 255, 0, 255]
    );
    assert!(
        resolver
            .resolve(&lookup(Some("../named"), "../App"), Some("chosen"), 32, 1)
            .is_none()
    );
    assert!(
        resolver
            .resolve(&lookup(None, "org.hidden.App"), Some("chosen"), 32, 1)
            .is_none()
    );
    assert!(
        resolver
            .resolve(&lookup(None, "org.missing.App"), Some("chosen"), 32, 1)
            .is_none()
    );
    assert!(
        resolver
            .resolve(&lookup(None, "LegacyClas"), Some("chosen"), 32, 1)
            .is_none()
    );
    let missing = lookup(Some("new"), "absent");
    assert!(resolver.resolve(&missing, Some("chosen"), 32, 1).is_none());
    write(root, "icons/chosen/32/apps/new.svg", &svg("#ff0000"));
    assert!(resolver.resolve(&missing, Some("chosen"), 32, 1).is_none());
    assert!(resolver.resolve(&missing, None, 32, 1).is_none());
    assert!(resolver.resolve(&missing, Some("chosen"), 32, 1).is_some());
    let coalesced = lookup(Some("coalesced"), "absent");
    assert!(
        resolver
            .resolve(&coalesced, Some("chosen"), 32, 1)
            .is_none()
    );
    write(root, "icons/chosen/32/apps/coalesced.svg", &svg("#ff0000"));
    resolver.set_theme(Some("chosen"), 2);
    assert!(
        resolver
            .resolve(&coalesced, Some("chosen"), 32, 1)
            .is_some()
    );
    fs::remove_dir_all(directory).expect("icon fixture");
}
