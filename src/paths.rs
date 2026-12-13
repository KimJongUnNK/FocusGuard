//! Wo die App ihre Daten ablegt.

use std::path::PathBuf;

pub const APP_DIR: &str = "FocusGuard";

/// %APPDATA%\FocusGuard (Windows) bzw. ~/.focusguard. Überschreibbar mit FOCUSGUARD_HOME (Tests).
pub fn data_dir() -> PathBuf {
    let p = if let Some(o) = std::env::var_os("FOCUSGUARD_HOME") {
        PathBuf::from(o)
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(APP_DIR)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support")
            .join(APP_DIR)
    } else {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".focusguard")
    };
    let _ = std::fs::create_dir_all(&p);
    p
}

/// Schreibt atomar: erst .tmp, dann umbenennen. Ein Absturz hinterlässt nie eine halbe Datei.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}
