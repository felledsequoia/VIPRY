//! Where AMD's FidelityFX DLLs (`amd_fidelityfx_*.dll`) are looked for, and whether we run under
//! Wine. Nothing is downloaded: the files are put in place by hand.
//!
//! The folders, in order (the first with `amd_fidelityfx_loader_dx12.dll` in it wins):
//! 1. `VICTORY_FIDELITYFX_DIR`;
//! 2. `ffx` in the data folder (`VICTORY_DATA_DIR`; `~/Games/victory/data/ffx` under Proton);
//! 3. the folder of our exe, and its `fidelityfx` folder;
//! 4. the game folder (`VICTORY_GAME_DIR`).
//!
//! Reimplemented from reading trustno1-coder/VIctory-NVIDIA's `dir_from_env` (GPL-3.0).

use std::path::{Path, PathBuf};

const LOADER: &str = "amd_fidelityfx_loader_dx12.dll";

/// The folders looked in, in order.
pub(crate) fn candidates() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut out = Vec::new();
    out.extend(var("VICTORY_FIDELITYFX_DIR"));
    out.extend(var("VICTORY_DATA_DIR").map(|d| d.join("ffx")));
    if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        out.push(exe.join("fidelityfx"));
        out.push(exe);
    }
    out.extend(var("VICTORY_GAME_DIR"));
    out
}

/// The folder with the loader in it; else the first folder looked in (what the warning names),
/// else `fidelityfx`.
pub(crate) fn find() -> PathBuf {
    let all = candidates();
    all.iter().find(|d| d.join(LOADER).is_file()).or_else(|| all.first()).cloned().unwrap_or_else(|| PathBuf::from("fidelityfx"))
}

/// Says, once, where AMD's files were looked for when `dir` has none of them (the loading then
/// fails with the missing file's name, which this adds the way out to).
pub(crate) fn note_missing(dir: &Path) {
    if dir.join(LOADER).is_file() {
        return;
    }
    let looked: Vec<String> = candidates().iter().map(|d| d.display().to_string()).collect();
    tracing::warn!(
        looked = %looked.join("; "),
        "FSR frame generation: AMD's FidelityFX DLLs (amd_fidelityfx_loader_dx12.dll, amd_fidelityfx_framegeneration_dx12.dll; for FSR 4 also amd_fidelityfx_upscaler_dx12.dll) were not found. \
         Put them in the data folder's `ffx` (~/Games/victory/data/ffx under Proton), next to the exe, or name the folder with VICTORY_FIDELITYFX_DIR. Nothing is downloaded"
    );
}

/// Whether this process runs under Wine (its ntdll exports `wine_get_version`).
pub(crate) fn under_wine() -> bool {
    use std::sync::OnceLock;
    static WINE: OnceLock<bool> = OnceLock::new();
    *WINE.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        // SAFETY: plain lookups in ntdll, always loaded.
        unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_folder_comes_first() {
        // SAFETY: a test that sets a variable of its own name only.
        unsafe { std::env::set_var("VICTORY_FIDELITYFX_DIR", "C:\\ffx-test") };
        assert_eq!(candidates().first(), Some(&PathBuf::from("C:\\ffx-test")));
        assert_eq!(find(), PathBuf::from("C:\\ffx-test"));
    }
}
