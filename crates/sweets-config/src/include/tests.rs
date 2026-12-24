use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};

use super::SourceLoader;

static TEST_ID: AtomicU64 = AtomicU64::new(0);

#[test]
fn source_replacement_during_evaluation_is_retryable() {
    use std::os::unix::fs::symlink;

    let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "sweets-config-source-stamp-{}-{id}",
        std::process::id()
    ));
    fs::create_dir(&directory).unwrap_or_else(|error| panic!("failed to create fixture: {error}"));
    let _cleanup = TestDirectory(directory.clone());
    let path = directory.join("sweets.lua");
    fs::write(&path, "sweets.gaps({ inner = 1 })")
        .unwrap_or_else(|error| panic!("failed to write fixture: {error}"));

    let mut loader = SourceLoader::new();
    loader
        .enter_root(&path)
        .unwrap_or_else(|error| panic!("failed to read fixture: {error}"));
    fs::write(&path, "sweets.gaps({ inner = 222 })")
        .unwrap_or_else(|error| panic!("failed to replace fixture: {error}"));
    assert!(loader.graph().verify_unchanged().is_err());

    let first = directory.join("first.lua");
    let second = directory.join("second.lua");
    let link = directory.join("linked.lua");
    fs::write(&first, "sweets.gaps({ inner = 1 })")
        .unwrap_or_else(|error| panic!("failed to write first target: {error}"));
    fs::write(&second, "sweets.gaps({ inner = 2 })")
        .unwrap_or_else(|error| panic!("failed to write second target: {error}"));
    symlink(&first, &link).unwrap_or_else(|error| panic!("failed to create source link: {error}"));
    let mut linked_loader = SourceLoader::new();
    linked_loader
        .enter_root(&link)
        .unwrap_or_else(|error| panic!("failed to read linked fixture: {error}"));
    fs::remove_file(&link).unwrap_or_else(|error| panic!("failed to remove source link: {error}"));
    symlink(&second, &link)
        .unwrap_or_else(|error| panic!("failed to retarget source link: {error}"));
    assert!(linked_loader.graph().verify_unchanged().is_err());

    let mut missing_loader = SourceLoader::new();
    missing_loader.enter_root(&path).expect("root");
    assert!(
        missing_loader
            .enter_include("optional.lua", true)
            .expect("optional absence")
            .is_none()
    );
    fs::write(directory.join("optional.lua"), "sweets.gaps({inner=3})").expect("appearing source");
    assert!(missing_loader.graph().verify_unchanged().is_err());

    let missing_link = directory.join("missing-link.lua");
    symlink("absent-first.lua", &missing_link).expect("missing link");
    let mut retargeted = SourceLoader::new();
    retargeted.enter_root(&path).expect("root");
    assert!(
        retargeted
            .enter_include("missing-link.lua", true)
            .expect("missing target")
            .is_none()
    );
    fs::remove_file(&missing_link).expect("unlink target");
    symlink("absent-second.lua", &missing_link).expect("retarget missing link");
    assert!(retargeted.graph().verify_unchanged().is_err());
}

struct TestDirectory(std::path::PathBuf);

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
