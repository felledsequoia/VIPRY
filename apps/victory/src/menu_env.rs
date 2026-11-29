//! What F1's FRAME GEN TYPE, MFG UNLOCKER and FORCE 3X rows mean to a start by `victory run` (as
//! under Proton): `victory play` turns them into settings itself; here the saved rows
//! (`VICTORY_MENU_*`, put into the environment by `saved::at_start`) are turned into the switches
//! the layer reads. Only a row that was saved does anything, and a switch set by hand
//! (`VICTORY_FSR_FRAMEGEN`, `VICTORY_FRAMEGEN`, ...) is left as it is.
//!
//! - `VICTORY_MENU_FG_TYPE=fsr` (and `auto`, where DLSS frame generation does not run): AMD FSR 3,
//!   `VICTORY_FSR_FRAMEGEN=1`; `fsr4`: its experimental FSR 4, `VICTORY_FSR_FRAMEGEN=4` with the
//!   host FidelityFX upscaler (`VICTORY_PC_FSR=1`); `dlss`: DLSS frame generation only. The
//!   amount is the FRAME GENERATION row's (`VICTORY_FRAMEGEN_X`, 2 at least).
//! - `VICTORY_FORCE_MFG_RTX40=1`: MFG Unlocker on, and 3x where frame generation was at 2x.
//! - MFG Unlocker's DLL ([`mfg_dll`]) is loaded before the device and Streamline, as `victory
//!   play` loads it, only with DLSS frame generation asked for (the one thing it unlocks).
//!   Nothing is downloaded: the DLL is put in `mfg-unlocker` of the data folder by hand.
//!
//! Reimplemented from reading trustno1-coder/VIctory-NVIDIA's `play.rs` (GPL-3.0).

use std::path::PathBuf;

/// What to put into the environment (`Some`) or take out of it (`None`).
type Changes = Vec<(&'static str, Option<String>)>;

/// The switches the saved rows ask for, given the environment as `get` reads it.
fn derive(get: &dyn Fn(&str) -> Option<String>) -> Changes {
    let set = |k: &str| get(k).is_some_and(|v| !v.is_empty());
    let mut out: Changes = Vec::new();
    let amount = get("VICTORY_MENU_FRAMEGEN").and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| (1..=6).contains(n));
    let mut x = amount.map(|n| n.max(2));
    let kind = get("VICTORY_MENU_FG_TYPE").map(|t| t.trim().to_ascii_lowercase()).unwrap_or_default();
    let dlss_mode = get("VICTORY_MENU_DLSS").filter(|d| matches!(d.as_str(), "quality" | "balanced" | "performance"));
    if x.is_some() {
        match kind.as_str() {
            "fsr" | "fsr4" if !set("VICTORY_FSR_FRAMEGEN") => {
                let fsr4 = kind == "fsr4";
                out.push(("VICTORY_FSR_FRAMEGEN", Some(if fsr4 { "4" } else { "1" }.to_owned())));
                // DLSS frame generation is not asked beside it: never both.
                if !set("VICTORY_FRAMEGEN") {
                    out.push(("VICTORY_FRAMEGEN", None));
                }
                if fsr4 {
                    out.push(("VICTORY_PC_FSR", Some("1".to_owned())));
                    out.push(("VICTORY_DLSS", None));
                    if !set("VICTORY_DLSS_MODE") {
                        out.push(("VICTORY_DLSS_MODE", Some("quality".to_owned())));
                    }
                } else if !set("VICTORY_DLSS") {
                    // FSR 3 takes the scene of DLSS's upscaling: DLSS on, at the mode the DLSS row has.
                    out.push(("VICTORY_DLSS", Some("1".to_owned())));
                    if let (false, Some(mode)) = (set("VICTORY_DLSS_MODE"), &dlss_mode) {
                        out.push(("VICTORY_DLSS_MODE", Some(mode.clone())));
                    }
                }
            }
            "dlss" | "auto" | "" => {
                if !set("VICTORY_FRAMEGEN") {
                    out.push(("VICTORY_FRAMEGEN", Some("1".to_owned())));
                }
                // Auto: DLSS frame generation where the card runs it, else FSR 3 (the layer picks).
                if kind == "auto" && !set("VICTORY_FSR_FRAMEGEN") && (set("VICTORY_DLSS") || dlss_mode.is_some()) {
                    out.push(("VICTORY_FSR_FRAMEGEN", Some("1".to_owned())));
                }
                if !set("VICTORY_DLSS") && dlss_mode.is_some() {
                    out.push(("VICTORY_DLSS", Some("1".to_owned())));
                    if let (false, Some(mode)) = (set("VICTORY_DLSS_MODE"), &dlss_mode) {
                        out.push(("VICTORY_DLSS_MODE", Some(mode.clone())));
                    }
                }
            }
            _ => {}
        }
    }
    // FORCE 3X ON RTX 40: the mod on, and 3x where it was 2x.
    let mut raised = false;
    if get("VICTORY_FORCE_MFG_RTX40").is_some_and(|v| v.trim() == "1") {
        out.push(("VICTORY_MFG_UNLOCKER", Some("1".to_owned())));
        let current = get("VICTORY_FRAMEGEN_X").and_then(|v| v.trim().parse::<u32>().ok()).or(x);
        if current == Some(2) {
            (x, raised) = (Some(3), true);
        }
    }
    if let Some(x) = x
        && (raised || !set("VICTORY_FRAMEGEN_X"))
    {
        out.push(("VICTORY_FRAMEGEN_X", Some(x.to_string())));
    }
    out
}

/// Puts the saved rows' switches into the environment. Called at the start of a `run`, after the
/// saved settings are in, before any thread of ours runs.
pub(crate) fn apply() {
    let changes = derive(&|k| std::env::var(k).ok());
    // SAFETY: the first thing this process does: no other thread of ours runs yet.
    unsafe {
        for (key, value) in changes {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

/// MFG Unlocker's DLL: the one `VICTORY_MFG_UNLOCKER_DLL` names, else `MFGUnlocker.dll` in
/// `mfg-unlocker` of the data folder (`VICTORY_DATA_DIR`), or beside the exe.
fn mfg_dll() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("VICTORY_MFG_UNLOCKER_DLL").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(named));
    }
    let mut folders = Vec::new();
    if let Some(data) = std::env::var_os("VICTORY_DATA_DIR").filter(|v| !v.is_empty()) {
        folders.push(PathBuf::from(&data).join("mfg-unlocker"));
        folders.push(PathBuf::from(data));
    }
    folders.extend(std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)));
    folders.into_iter().map(|d| d.join("MFGUnlocker.dll")).find(|p| p.is_file())
}

/// Loads MFG Unlocker where the saved rows and the settings ask for it: on (unless `=0`) with
/// DLSS frame generation asked for. It wraps NVIDIA's frame generation, so it goes in before the
/// device and Streamline. Says what it did and why not; a DLL that is not there is not fetched.
#[cfg(windows)]
pub(crate) fn load_mfg() {
    let on = |k: &str| std::env::var(k).is_ok_and(|v| v.trim() == "1");
    if std::env::var("VICTORY_MFG_UNLOCKER").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    // Only while DLSS frame generation is asked for (the one thing it unlocks): else it would be
    // someone else's hooks in the game's DirectX for nothing.
    if !on("VICTORY_FRAMEGEN") {
        if on("VICTORY_MFG_UNLOCKER") || on("VICTORY_FORCE_MFG_RTX40") {
            println!("MFG Unlocker is on but not loaded: this start has no DLSS frame generation (off, or AMD's FSR 3 picked), the one thing it unlocks.");
        }
        return;
    }
    let Some(dll) = mfg_dll() else {
        // Unset means on: a missing DLL is only worth saying where it was asked for.
        if on("VICTORY_MFG_UNLOCKER") || on("VICTORY_FORCE_MFG_RTX40") {
            println!("MFG Unlocker is on but MFGUnlocker.dll was not found (VICTORY_MFG_UNLOCKER_DLL, `mfg-unlocker` in the data folder, or beside the exe): running without it. Nothing is downloaded.");
        }
        return;
    };
    match victory_hle::streamline::load_mod("MFG Unlocker (F1, MFG UNLOCKER)", &dll) {
        Ok(()) => println!("MFG Unlocker loaded ({}). Backspace opens its menu.", dll.display()),
        Err(code) => println!("MFG Unlocker did not load (Windows error {code}): running without it."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn run(pairs: &[(&str, &str)]) -> HashMap<&'static str, Option<String>> {
        let env: HashMap<String, String> = pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        derive(&|k| env.get(k).cloned()).into_iter().collect()
    }

    #[test]
    fn nothing_saved_changes_nothing() {
        assert!(run(&[]).is_empty());
        assert!(run(&[("VICTORY_MENU_FG_TYPE", "fsr")]).is_empty());
    }

    #[test]
    fn fsr_three_asks_for_fsr_beside_dlss_upscaling_and_not_dlss_generation() {
        let s = run(&[("VICTORY_MENU_FG_TYPE", "fsr"), ("VICTORY_MENU_FRAMEGEN", "2"), ("VICTORY_MENU_DLSS", "balanced")]);
        assert_eq!(s["VICTORY_FSR_FRAMEGEN"].as_deref(), Some("1"));
        assert_eq!(s["VICTORY_FRAMEGEN"], None);
        assert_eq!(s["VICTORY_DLSS"].as_deref(), Some("1"));
        assert_eq!(s["VICTORY_DLSS_MODE"].as_deref(), Some("balanced"));
        assert_eq!(s["VICTORY_FRAMEGEN_X"].as_deref(), Some("2"));
    }

    #[test]
    fn fsr_four_uses_the_host_upscaler() {
        let s = run(&[("VICTORY_MENU_FG_TYPE", "fsr4"), ("VICTORY_MENU_FRAMEGEN", "3")]);
        assert_eq!(s["VICTORY_FSR_FRAMEGEN"].as_deref(), Some("4"));
        assert_eq!(s["VICTORY_PC_FSR"].as_deref(), Some("1"));
        assert_eq!(s["VICTORY_DLSS"], None);
    }

    #[test]
    fn a_switch_set_by_hand_stays() {
        let s = run(&[("VICTORY_MENU_FG_TYPE", "fsr"), ("VICTORY_MENU_FRAMEGEN", "2"), ("VICTORY_FSR_FRAMEGEN", "4")]);
        assert!(!s.contains_key("VICTORY_FSR_FRAMEGEN"));
    }

    #[test]
    fn force_three_x_raises_two_x() {
        let s = run(&[("VICTORY_MENU_FG_TYPE", "dlss"), ("VICTORY_MENU_FRAMEGEN", "2"), ("VICTORY_FORCE_MFG_RTX40", "1")]);
        assert_eq!(s["VICTORY_MFG_UNLOCKER"].as_deref(), Some("1"));
        assert_eq!(s["VICTORY_FRAMEGEN_X"].as_deref(), Some("3"));
        let s = run(&[("VICTORY_MENU_FG_TYPE", "dlss"), ("VICTORY_MENU_FRAMEGEN", "4"), ("VICTORY_FORCE_MFG_RTX40", "1")]);
        assert_eq!(s["VICTORY_FRAMEGEN_X"].as_deref(), Some("4"));
    }
}
