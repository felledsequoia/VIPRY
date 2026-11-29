//! A copy of the graphics state for a pipeline's masked twin. The input
//! elements name bytes in `names`, so a plain field copy would leave them
//! pointing at this state's `names`.

use windows::core::PCSTR;

use super::GraphicsState;

impl Clone for GraphicsState {
    fn clone(&self) -> Self {
        let mut g = GraphicsState {
            blend: self.blend.clone(),
            sample_mask: self.sample_mask,
            rasterizer: self.rasterizer.clone(),
            depth: self.depth.clone(),
            depth_bounds: self.depth_bounds,
            inputs: self.inputs.clone(),
            names: self.names.clone(),
            strip_cut: self.strip_cut,
            topology: self.topology,
            targets: self.targets,
            depth_format: self.depth_format,
            samples: self.samples,
        };
        for (e, name) in g.inputs.iter_mut().zip(&g.names) {
            e.SemanticName = PCSTR(name.as_ptr().cast());
        }
        g
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use windows::core::PCSTR;

    #[test]
    fn a_copy_points_its_input_names_at_its_own_names() {
        let name = CString::new("TEXCOORD").unwrap();
        let mut original = super::GraphicsState::default();
        original.names.push(name);
        let mut input = windows::Win32::Graphics::Direct3D12::D3D12_INPUT_ELEMENT_DESC::default();
        input.SemanticName = PCSTR(original.names[0].as_ptr().cast());
        original.inputs.push(input);
        let copy = original.clone();
        assert_eq!(copy.inputs[0].SemanticName.0, copy.names[0].as_ptr().cast());
        assert_ne!(copy.inputs[0].SemanticName.0, original.inputs[0].SemanticName.0);
    }
}
