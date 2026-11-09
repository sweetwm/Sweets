use std::{fs::File, io::Read};

use sweets_ipc::OsInfo;

use super::text;

pub(super) fn collect() -> OsInfo {
    let uname = rustix::system::uname();
    let mut info = OsInfo {
        kernel: text(&uname.sysname().to_string_lossy()),
        kernel_release: text(&uname.release().to_string_lossy()),
        architecture: text(&uname.machine().to_string_lossy()),
        distribution: None,
        distribution_id: None,
        distribution_version: None,
    };
    // os-release is data, never a shell program. No nodename or kernel build string
    if let Some(contents) =
        read_release("/etc/os-release").or_else(|| read_release("/usr/lib/os-release"))
    {
        apply_release(&mut info, &contents);
    }
    info
}

fn read_release(path: &str) -> Option<String> {
    const LIMIT: u64 = 64 * 1024;
    let mut contents = String::new();
    File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut contents)
        .ok()?;
    (contents.len() <= LIMIT as usize).then_some(contents)
}

fn apply_release(info: &mut OsInfo, contents: &str) {
    for line in contents.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let target = match key {
            "PRETTY_NAME" => &mut info.distribution,
            "ID" => &mut info.distribution_id,
            "VERSION_ID" => &mut info.distribution_version,
            _ => continue,
        };
        if let Some(value) = value_text(value.trim()) {
            *target = (!value.is_empty()).then_some(value);
        }
    }
}

fn value_text(value: &str) -> Option<String> {
    if let Some(value) = value.strip_prefix('\'') {
        return value
            .strip_suffix('\'')
            .filter(|value| !value.contains('\''))
            .map(text);
    }
    if let Some(value) = value.strip_prefix('"') {
        let value = value.strip_suffix('"')?;
        let mut decoded = String::new();
        let mut characters = value.chars();
        while let Some(character) = characters.next() {
            match character {
                '"' => return None,
                '\\' => {
                    let escaped = characters.next()?;
                    if !matches!(escaped, '"' | '\\' | '$' | '`') {
                        decoded.push('\\');
                    }
                    decoded.push(escaped);
                }
                _ => decoded.push(character),
            }
        }
        return Some(text(&decoded));
    }
    (!value.contains(['\'', '"', '\\']) && !value.chars().any(char::is_whitespace))
        .then(|| text(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    // real-world os-release quoting must not turn into evaluation or leak other keys
    #[test]
    fn release_parses_only_identification_without_evaluating_shell() {
        let mut info = OsInfo {
            kernel: "Linux".into(),
            kernel_release: "test".into(),
            architecture: "test".into(),
            distribution: None,
            distribution_id: None,
            distribution_version: None,
        };
        apply_release(
            &mut info,
            "# comment\nID=nixos\nVERSION_ID='26.11'\nPRETTY_NAME=\"Test \\\"OS\\\" $(id)\"\nHOSTNAME=private\n",
        );
        assert_eq!(info.distribution.as_deref(), Some("Test \"OS\" $(id)"));
        assert_eq!(info.distribution_id.as_deref(), Some("nixos"));
        assert_eq!(info.distribution_version.as_deref(), Some("26.11"));
        assert!(value_text("\"unterminated").is_none());
        assert!(value_text("\"embedded\"quote\"").is_none());
        assert!(value_text("\"trailing\\\"").is_none());
        assert_eq!(
            text(&"é".repeat(256)).len(),
            sweets_ipc::MAX_SYSTEM_INFO_STRING_BYTES
        );
        assert!(!text("hello\n\u{1b}world").chars().any(char::is_control));
    }
}
