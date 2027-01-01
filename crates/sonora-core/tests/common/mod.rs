#![allow(dead_code)]
use std::{path::PathBuf, process::Command, sync::Once};

/// Path of a generated fixture, creating the set on first use.
pub fn fixture(name: &str) -> PathBuf {
    static MAKE: Once = Once::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = root.join("fixtures/generated");
    MAKE.call_once(|| {
        if !dir.join(".complete-v1").exists() {
            let bash = ["C:/Program Files/Git/bin/bash.exe", "bash"]
                .into_iter()
                .find(|b| !b.contains('/') || std::path::Path::new(b).exists())
                .unwrap();
            let done = Command::new(bash)
                .arg("scripts/make-fixtures.sh")
                .current_dir(&root)
                .status();
            assert!(
                done.is_ok_and(|s| s.success()),
                "run scripts/make-fixtures.sh (needs ffmpeg)"
            );
        }
    });
    dir.join(name)
}

pub fn hash(path: &std::path::Path) -> blake3::Hash {
    blake3::hash(&std::fs::read(path).unwrap())
}
