use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
};

pub(super) fn section(text: &str, wanted: &str) -> HashMap<String, String> {
    let mut active = false;
    let mut values = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            active = line == format!("[{wanted}]");
        } else if active
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            values.insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    values
}

pub(super) fn find(
    roots: &[PathBuf],
    name: &str,
    selected: &str,
    size: i32,
    scale: i32,
) -> Option<PathBuf> {
    let mut visited = HashSet::new();
    if let Some(path) = in_theme(roots, name, selected, size, scale, &mut visited) {
        return Some(path);
    }
    if let Some(path) = in_theme(roots, name, "hicolor", size, scale, &mut visited) {
        return Some(path);
    }
    roots.iter().find_map(|root| file_in(root, name))
}

fn in_theme(
    roots: &[PathBuf],
    name: &str,
    theme: &str,
    size: i32,
    scale: i32,
    visited: &mut HashSet<String>,
) -> Option<PathBuf> {
    if visited.len() >= 32 || !super::safe_name(theme) || !visited.insert(theme.to_owned()) {
        return None;
    }
    let themed_roots = roots
        .iter()
        .map(|root| root.join(theme))
        .filter(|root| root.is_dir())
        .collect::<Vec<_>>();
    let index = themed_roots
        .iter()
        .find_map(|root| super::read_file(&root.join("index.theme")))?;
    let index = std::str::from_utf8(&index).ok()?;
    let fields = section(index, "Icon Theme");
    let mut closest = None;
    let mut minimum = i64::MAX;
    for dir in fields
        .get("Directories")
        .into_iter()
        .chain(fields.get("ScaledDirectories"))
        .flat_map(|s| s.split(','))
        .take(256)
    {
        if !Path::new(dir)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
            || dir.is_empty()
        {
            continue;
        }
        let info = section(index, dir);
        let number = |key: &str, default: i64| {
            info.get(key)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(default)
                .clamp(0, 4096)
        };
        let nominal = number("Size", 0);
        let dir_scale = number("Scale", 1);
        if nominal == 0 || dir_scale == 0 {
            continue;
        }
        let (low, high) = match info.get("Type").map(String::as_str).unwrap_or("Threshold") {
            "Fixed" => (nominal, nominal),
            "Scalable" => (number("MinSize", nominal), number("MaxSize", nominal)),
            _ => (
                nominal - number("Threshold", 2),
                nominal + number("Threshold", 2),
            ),
        };
        let wanted = i64::from(size) * i64::from(scale);
        let distance = (low * dir_scale - wanted)
            .max(wanted - high * dir_scale)
            .max(0);
        for root in &themed_roots {
            if let Some(path) = file_in(&root.join(dir), name) {
                if dir_scale == i64::from(scale) && distance == 0 {
                    return Some(path);
                }
                if distance < minimum {
                    minimum = distance;
                    closest = Some(path);
                }
            }
        }
    }
    if closest.is_some() {
        return closest;
    }
    fields
        .get("Inherits")
        .into_iter()
        .flat_map(|s| s.split(','))
        .find_map(|parent| in_theme(roots, name, parent.trim(), size, scale, visited))
}

fn file_in(directory: &Path, name: &str) -> Option<PathBuf> {
    ["png", "svg"]
        .iter()
        .map(|ext| directory.join(format!("{name}.{ext}")))
        .find(|path| path.is_file())
}
