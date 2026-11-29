//! What the F1 menu saved, taken at the start: its settings over the environment of a `run`
//! (`victory play` reads them itself), and the shader cache clearing its "CLEAR SHADER CACHE"
//! line asks for (`victory_gpu::saved_settings`). Reimplemented from reading
//! trustno1-coder/VIctory-NVIDIA's `clear_shaders` (GPL-3.0).

use victory_hle::saved_settings as saved;

use crate::Command;

/// Called first thing in `main`, before any thread of ours runs.
pub(crate) fn at_start(command: &Command) {
    let run = matches!(command, Command::Run { .. });
    #[cfg(windows)]
    let play = matches!(command, Command::Play(_));
    #[cfg(not(windows))]
    let play = false;
    if !run && !play {
        return;
    }
    if run {
        saved::apply_to_env();
        // F1's FRAME GEN TYPE, FORCE 3X ...: the switches the layer reads.
        crate::menu_env::apply();
    }
    if saved::take_clear_request() {
        match victory_core::Config::load() {
            Ok(cfg) => match saved::clear_shader_folders(&cfg.cache_dir) {
                Ok(freed) => eprintln!("Shader cache cleared in {}: {:.0} MB freed.", cfg.cache_dir.display(), freed as f64 / 1e6),
                Err(e) => eprintln!("The shader cache was not cleared: {e}. Starting the game."),
            },
            Err(e) => eprintln!("The shader cache was not cleared: {e:#}. Starting the game."),
        }
    }
}
