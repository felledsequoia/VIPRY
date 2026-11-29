//! The settings the F1 menu saves, and how a start takes them back.
//!
//! The menu writes `VICTORY_...=value` lines to one file at once on every change. Where the file
//! is: `VICTORY_MENU_FILE` (set by `victory play`); else, as under Proton through
//! `linux/steam-launch` where nothing sets it, `victory-settings.txt` in `VICTORY_DATA_DIR`
//! (the data folder `steam-launch` names), `VICTORY_HOME` or `%LOCALAPPDATA%\victory`.
//! `victory play` reads the file itself; every other start (`victory run`) puts it over the
//! environment with [`apply_to_env`], so a saved value wins over the switch file's. An empty
//! value means unset.
//!
//! "CLEAR SHADER CACHE" asks for the clearing by a marker file next to the settings: the game
//! cannot delete the cache it is using, so the next start does ([`take_clear_request`]).
//!
//! Reimplemented from reading trustno1-coder/VIctory-NVIDIA's menu (GPL-3.0); the Proton
//! paths and the marker are ours.

use std::path::{Path, PathBuf};

/// The file the settings are saved in, if a folder for it is known.
pub fn path() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set("VICTORY_MENU_FILE")
        .or_else(|| set("VICTORY_DATA_DIR").map(|dir| dir.join("victory-settings.txt")))
        .or_else(|| set("VICTORY_HOME").map(|dir| dir.join("victory-settings.txt")))
        .or_else(|| set("LOCALAPPDATA").map(|base| base.join("victory").join("victory-settings.txt")))
}

/// The marker that asks the next start to clear the shader cache.
pub fn clear_marker() -> Option<PathBuf> {
    path().map(|p| p.with_file_name("victory-clear-shaders.flag"))
}

/// `KEY=value` lines of the file, `VICTORY_` keys only, the last of a key counted.
pub fn parse(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if !k.starts_with("VICTORY_") {
            continue;
        }
        out.retain(|(have, _)| have != k);
        out.push((k.to_owned(), v.to_owned()));
    }
    out
}

/// Puts the saved settings over this process's environment (`VICTORY_MENU_FILE` names the file
/// of a start that `victory play` made: it applied them already, so nothing is done then).
/// Called first thing in `main`, before any thread of ours runs. Returns how many were applied.
pub fn apply_to_env() -> usize {
    if std::env::var_os("VICTORY_MENU_FILE").is_some() {
        return 0;
    }
    let Some(path) = path() else { return 0 };
    let Ok(text) = std::fs::read_to_string(&path) else { return 0 };
    let saved = parse(&text);
    // SAFETY: the first thing this process does: no other thread of ours runs yet.
    unsafe {
        for (k, v) in &saved {
            if v.is_empty() {
                std::env::remove_var(k);
            } else {
                std::env::set_var(k, v);
            }
        }
    }
    saved.len()
}

/// Asks the next start to clear the shader cache.
pub fn request_clear() -> std::io::Result<()> {
    let marker = clear_marker().ok_or_else(|| std::io::Error::other("no folder for the marker"))?;
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(marker, "the F1 menu asked for the shader cache to be cleared at the next start\r\n")
}

/// Whether a clearing was asked for; the request is used up.
pub fn take_clear_request() -> bool {
    clear_marker().is_some_and(|m| std::fs::remove_file(m).is_ok())
}

/// The cache's folders a clearing deletes: the translated shaders, and the pipelines made of
/// them. The translated title (`images`) is left: making it again takes a while.
pub const SHADER_FOLDERS: [&str; 2] = ["shaders", "pipelines"];

/// Deletes [`SHADER_FOLDERS`] in `cache`; returns the bytes their files held.
pub fn clear_shader_folders(cache: &Path) -> std::io::Result<u64> {
    fn size(dir: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
        entries
            .flatten()
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => size(&e.path()),
                Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
                _ => 0,
            })
            .sum()
    }
    let mut freed = 0;
    for folder in SHADER_FOLDERS {
        let dir = cache.join(folder);
        if !dir.is_dir() {
            continue;
        }
        let held = size(&dir);
        std::fs::remove_dir_all(&dir)?;
        freed += held;
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_the_last_value_and_only_victory_keys() {
        let saved = parse("# note\r\nVICTORY_A=1\r\nOTHER=2\r\nVICTORY_B=\r\nVICTORY_A=3\r\n");
        assert_eq!(saved, vec![("VICTORY_B".to_owned(), String::new()), ("VICTORY_A".to_owned(), "3".to_owned())]);
    }

    #[test]
    fn clearing_deletes_the_shader_folders_and_keeps_the_rest() {
        let cache = std::env::temp_dir().join(format!("victory-saved-settings-{}", std::process::id()));
        for (folder, name) in [("shaders", "a.bin"), ("pipelines", "b.bin"), ("images", "c.bin")] {
            std::fs::create_dir_all(cache.join(folder)).unwrap();
            std::fs::write(cache.join(folder).join(name), [0u8; 4]).unwrap();
        }
        assert_eq!(clear_shader_folders(&cache).unwrap(), 8);
        assert!(!cache.join("shaders").exists() && !cache.join("pipelines").exists());
        assert!(cache.join("images").join("c.bin").is_file());
        assert_eq!(clear_shader_folders(&cache).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&cache);
    }
}
