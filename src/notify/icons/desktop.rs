use std::{
    collections::{HashSet, VecDeque},
    ffi::OsString,
    path::PathBuf,
};

pub(super) struct DataPaths {
    pub(super) data: Vec<PathBuf>,
    pub(super) icons: Vec<PathBuf>,
}

impl DataPaths {
    pub(super) fn from_environment() -> Self {
        Self::from_environment_values(
            std::env::var_os("HOME"),
            std::env::var_os("XDG_DATA_HOME"),
            std::env::var_os("XDG_DATA_DIRS"),
        )
    }

    pub(super) fn from_environment_values(
        home: Option<OsString>,
        data_home: Option<OsString>,
        data_dirs: Option<OsString>,
    ) -> Self {
        let home = home.map(PathBuf::from).filter(|path| path.is_absolute());
        let mut data = Vec::new();
        if let Some(path) = data_home
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home.as_ref().map(|p| p.join(".local/share")))
        {
            data.push(path);
        }
        data.extend(
            std::env::split_paths(
                &data_dirs
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
            )
            .filter(|p| p.is_absolute())
            .take(256),
        );
        let mut observed = HashSet::new();
        data.retain(|path| observed.insert(path.clone()));
        let mut icons = home.map(|p| vec![p.join(".icons")]).unwrap_or_default();
        icons.extend(data.iter().map(|p| p.join("icons")));
        icons.extend(data.iter().map(|p| p.join("pixmaps")));
        Self { data, icons }
    }
}

pub(super) struct DesktopEntry {
    pub(super) id: String,
    pub(super) class: String,
    pub(super) icon: String,
}

pub(super) fn scan(roots: &[PathBuf]) -> Vec<DesktopEntry> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut inspected = 0;
    let mut bytes = 0;
    for root in roots {
        let base = root.join("applications");
        let mut pending = VecDeque::from([(base.clone(), 0)]);
        while let Some((directory, depth)) = pending.pop_front() {
            let Ok(children) = std::fs::read_dir(&directory) else {
                continue;
            };
            let mut children = children
                .take(4096 - inspected)
                .filter_map(Result::ok)
                .collect::<Vec<_>>();
            children.sort_by_key(std::fs::DirEntry::file_name);
            for child in children {
                inspected += 1;
                let path = child.path();
                if child.file_type().is_ok_and(|kind| kind.is_dir()) && depth < 4 {
                    pending.push_back((path, depth + 1));
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "desktop") {
                    continue;
                }
                let Some(id) = path.strip_prefix(&base).ok().and_then(|p| p.to_str()) else {
                    continue;
                };
                let id = id.trim_end_matches(".desktop").replace('/', "-");
                if !seen.insert(id.clone()) {
                    continue;
                }
                let Some(data) = super::read_file(&path).and_then(|b| String::from_utf8(b).ok())
                else {
                    continue;
                };
                let fields = super::theme::section(&data, "Desktop Entry");
                bytes += data.len();
                if bytes > 4 * 1024 * 1024 {
                    return entries;
                }
                let hidden = fields.get("Hidden").is_some_and(|value| value == "true");
                entries.push(DesktopEntry {
                    id,
                    class: if hidden {
                        String::new()
                    } else {
                        fields.get("StartupWMClass").cloned().unwrap_or_default()
                    },
                    icon: if hidden {
                        String::new()
                    } else {
                        fields
                            .get("Icon")
                            .map(|icon| unescape(icon))
                            .unwrap_or_default()
                    },
                });
            }
            if inspected >= 4096 {
                return entries;
            }
        }
    }
    entries
}

pub(super) fn matching<'a>(entries: &'a [DesktopEntry], app_id: &str) -> Option<&'a DesktopEntry> {
    let id = app_id.strip_suffix(".desktop").unwrap_or(app_id);
    let last = id.rsplit('.').next().unwrap_or(id);
    for rank in 0..3 {
        if let Some(entry) = entries.iter().find(|entry| match rank {
            0 => entry.id == id,
            1 => entry
                .id
                .rsplit('.')
                .next()
                .is_some_and(|value| value.eq_ignore_ascii_case(last)),
            _ => entry.class == id,
        }) {
            return Some(entry);
        }
    }
    None
}

fn unescape(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('s') => result.push(' '),
                Some('n') => result.push('\n'),
                Some('t') => result.push('\t'),
                Some('r') => result.push('\r'),
                Some(c) => result.push(c),
                None => {}
            }
        } else {
            result.push(c);
        }
    }
    result
}
