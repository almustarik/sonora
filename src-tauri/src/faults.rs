//! Keeps a report when something goes wrong. Reports stay on this computer: nothing is sent.

use std::{
    backtrace::Backtrace,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

use sonora_core::now_ms;

/// A fault that repeats would otherwise fill the folder.
const MAX_PER_RUN: u32 = 5;
const KEEP: usize = 10;
/// Reports the listener has not been told about.
const NEW: &str = "fault-new-";
const TOLD: &str = "fault-";

static WRITTEN: AtomicU32 = AtomicU32::new(0);

/// Writes a report for every panic from here on, then does what Rust would have done anyway.
pub fn watch(logs: PathBuf) {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let what = format!(
            "{info}\nthread: {}\n\n{}",
            thread.name().unwrap_or("unnamed"),
            Backtrace::force_capture()
        );
        tracing::error!(%info, "panic");
        keep(&logs, &what);
        usual(info);
    }));
}

pub fn keep(logs: &Path, what: &str) {
    if WRITTEN.fetch_add(1, Relaxed) >= MAX_PER_RUN {
        return;
    }
    let text = format!(
        "Sonora {} on {} {}\n{what}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    // Nothing useful can be done if this fails.
    let _ = std::fs::write(logs.join(format!("{NEW}{}.txt", now_ms())), text);
}

/// True if there are reports from an earlier run that have not been mentioned yet.
pub fn take_new(logs: &Path) -> bool {
    let mut all: Vec<PathBuf> = std::fs::read_dir(logs)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| name(path).starts_with(TOLD))
        .collect();
    let mut found = false;
    for path in &mut all {
        if let Some(rest) = name(path).strip_prefix(NEW) {
            let told = path.with_file_name(format!("{TOLD}{rest}"));
            if std::fs::rename(&path, &told).is_ok() {
                found = true;
                *path = told;
            }
        }
    }
    all.sort();
    for old in all.iter().rev().skip(KEEP) {
        let _ = std::fs::remove_file(old);
    }
    found
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_mentioned_once_and_old_ones_go() {
        let dir = std::env::temp_dir().join(format!("sonora-faults-{}", now_ms()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("sonora.log"), "").unwrap();
        assert!(!take_new(&dir));
        for n in 10..25 {
            std::fs::write(dir.join(format!("{NEW}{n}.txt")), "").unwrap();
        }
        assert!(take_new(&dir));
        assert!(!take_new(&dir));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP + 1);
        assert!(dir.join("fault-24.txt").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
