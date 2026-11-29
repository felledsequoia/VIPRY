//! Where the mouse-and-keyboard bindings file is (`bindings.ini`, F1's MOUSE AND KEYBOARD), and
//! the shipped layout it starts from.
//!
//! `VICTORY_MNK_BINDINGS` names the file when it is set; else `bindings.ini` lies next to the
//! settings file (`crate::saved_settings::path`), as under Proton, where no launcher sets the
//! variable. [`ensure`] writes the shipped layout there when there is no file yet, so the
//! rows of F1's KEY BINDINGS and the input module read one file that exists.
//!
//! Reimplemented from reading trustno1-coder/VIctory-NVIDIA's launcher (GPL-3.0), which sets the
//! variable and writes the file itself; here the game does, as no launcher runs under Proton.

use std::path::PathBuf;

/// The layout the file starts as.
pub const DEFAULT: &str = include_str!("../../../bindings.ini");

/// The file, if a place for it is known.
pub fn path() -> Option<PathBuf> {
    if let Some(file) = std::env::var_os("VICTORY_MNK_BINDINGS").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(file));
    }
    crate::saved_settings::path().map(|p| p.with_file_name("bindings.ini"))
}

/// The file, written from [`DEFAULT`] first when it is not there; `None` when no place is known
/// or it cannot be written.
pub fn ensure() -> Option<PathBuf> {
    let file = path()?;
    if !file.exists() {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&file, DEFAULT).ok()?;
        tracing::info!(file = %file.display(), "mouse and keyboard bindings: the shipped layout written");
    }
    Some(file)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shipped_layout_binds_the_triggers() {
        assert!(super::DEFAULT.lines().any(|l| l.starts_with("RT = Mouse1")));
    }
}
