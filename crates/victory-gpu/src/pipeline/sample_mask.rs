//! The masked twin of a title pipeline, made on first use by a worker.
//! Reimplemented from mandy 0807f9cbac (SAMPLE_MASK, GPL-3.0).

use std::sync::{Arc, Mutex, OnceLock};

use victory_shader::emit::PixelMask;

use super::{Pipeline, Shader, Translated, pipeline};
use crate::object::This;

impl Shader {
    /// The translation if it is made, without making it.
    fn translation_made(&self) -> Option<&Translated> {
        self.translated.get()?.as_ref()
    }

    /// This pixel shader as translated for draws under the console's sample
    /// mask: another shader to pipelines and to the pipeline library, made
    /// once for each form. Its hash stays the title shader's, so skip lists,
    /// sampler scopes and bake detection still see it as that shader.
    fn masked(&self, mask: PixelMask) -> Arc<Shader> {
        let mut twins = self.masked_twins.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(twin) = twins.iter().find(|t| t.mask == Some(mask)) {
            return twin.clone();
        }
        let twin = Arc::new(Shader {
            stage: self.stage,
            hash: self.hash.clone(),
            container: self.container.clone(),
            ambient: None,
            program: self.program,
            stock: self.stock.clone(),
            translated: OnceLock::new(),
            mask: Some(mask),
            masked_twins: Mutex::new(Vec::new()),
        });
        twins.push(twin.clone());
        twin
    }
}

/// The host pipeline of a title pipeline for a draw under the sample mask:
/// its pixel shader discards the pixels the mask leaves out. `None` while it
/// is being made (its first use starts that, and the draw does not wait),
/// when there is no pixel shader, or when it cannot be made; the draw then
/// takes the title's pipeline, which draws every pixel.
pub(crate) fn host_pipeline_masked<'a>(this: This) -> Option<&'a super::host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    let p: &Pipeline = pipeline(this);
    let pending = match p.masked.get() {
        Some(masked) => masked.as_ref()?,
        None => {
            let ps = p.shaders.iter().position(|s| s.stage == "pixel")?;
            let before = p.shaders.iter().find(|s| matches!(s.stage, "vertex" | "mesh"));
            // A stage not translated yet leaves the twin for a later draw.
            let position_row = match before {
                Some(before) => {
                    let translated = before.translation_made()?;
                    victory_shader::emit::position_row(&translated.host.dxil)
                }
                None => None,
            };
            p.masked
                .get_or_init(|| {
                    let mut shaders = p.shaders.clone();
                    shaders[ps] = shaders[ps].masked(PixelMask { position_row });
                    let graphics = p.host.graphics.as_deref().map(|g| Box::new(g.clone()));
                    Some(Arc::new(super::make::Pending::new(shaders, graphics)))
                })
                .as_ref()?
        }
    };
    super::make::masked_ready(pending)
}
