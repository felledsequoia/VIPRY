//! `VICTORY_STATIC_SAMPLERS_LINEAR` (on for `PS_Composite`; `=0` off): the immediate samplers
//! of some of the title's shaders filter linearly in minification,
//! magnification and mips (anisotropic ones keep their filter; the reduction
//! and comparison bits stay, so a point comparison becomes a linear one).
//!
//! - unset: `PS_Composite`, the tonemap alone (on by default).
//! - empty or `0`: none (off); every sampler filters as the title's code says.
//! - `1`: those of every program. The title point-samples on purpose (depth
//!   aware upsamples of the fog, TAA taps), so this gives light rims at
//!   silhouettes; use the list below.
//! - a list (`PS_Composite,6318f669e4f17d65`): those of the programs whose
//!   container holds one of the names, or whose hash is one of the 16 digits.
//!
//! What it is for: posterized colour grading. The tonemap (`PS_CompositeNMB`)
//! reads 33^3 identity grading tables at a log-encoded colour; read without
//! filtering they give 33 levels over 14.4 stops, about five flat bands per
//! doubling of brightness. On NVIDIA a pipeline restored from the library with
//! another run's sampler places can read them unfiltered.
//!
//! Ported from mandy 72d7e7eba and 7e45f80c7 (GPL-3.0).

use crate::pipeline::Shader;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum LinearScope {
    None,
    All,
    /// Program names (anywhere in the container) and 16-digit shader hashes.
    Named(Vec<String>),
}

impl LinearScope {
    pub(super) fn parse(set: &str) -> LinearScope {
        match set.trim() {
            "" | "0" => LinearScope::None,
            "1" => LinearScope::All,
            names => LinearScope::Named(
                names.split(',').map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect(),
            ),
        }
    }

    /// Whether the immediate samplers of the program with `hash` and
    /// `container` are made linear.
    pub(super) fn takes(&self, hash: &str, container: &[u8]) -> bool {
        match self {
            LinearScope::None => false,
            LinearScope::All => true,
            LinearScope::Named(names) => names.iter().any(|name| {
                name.eq_ignore_ascii_case(hash) || container.windows(name.len()).any(|w| w == name.as_bytes())
            }),
        }
    }
}

/// `filter` (a `D3D12_FILTER`) with linear minification, magnification and
/// mips, unless it is anisotropic.
pub(super) fn linear_filter(filter: u32) -> u32 {
    if filter & 0x7f != 0x54 && filter & 0x7f != 0x55 { filter & 0x180 | 0x15 } else { filter }
}

/// The filter of an immediate sampler of `shader` ([`LinearScope`]).
pub(super) fn static_filter(shader: &Shader, filter: u32) -> u32 {
    static SCOPE: std::sync::OnceLock<LinearScope> = std::sync::OnceLock::new();
    let scope = SCOPE.get_or_init(|| {
        let scope = LinearScope::parse(&std::env::var("VICTORY_STATIC_SAMPLERS_LINEAR").unwrap_or_else(|_| "PS_Composite".to_owned()));
        if scope != LinearScope::None {
            tracing::info!(?scope, "VICTORY_STATIC_SAMPLERS_LINEAR: immediate samplers made linear");
        }
        scope
    });
    if scope.takes(&shader.hash, &shader.container) { linear_filter(filter) } else { filter }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_static_samplers_only_for_the_programs_named() {
        assert_eq!(LinearScope::parse(""), LinearScope::None);
        assert_eq!(LinearScope::parse(" 0 "), LinearScope::None);
        assert_eq!(LinearScope::parse("1"), LinearScope::All);
        let named = LinearScope::parse(" PS_Composite , ,6318F669E4F17D65");
        assert_eq!(named, LinearScope::Named(vec!["PS_Composite".to_owned(), "6318F669E4F17D65".to_owned()]));
        let (hash, container) = ("6318f669e4f17d65", b"xx PS_CompositeNMB xx".as_slice());
        assert!(!LinearScope::None.takes(hash, container));
        assert!(LinearScope::All.takes("0000000000000000", container));
        assert!(named.takes("0000000000000000", container));
        assert!(named.takes(hash, b"other"));
        assert!(!LinearScope::parse("6318f669e4f17d66").takes(hash, b"fog"));
        assert!(!LinearScope::parse("PS_Composite").takes("0", b"PS_"));
    }

    #[test]
    fn a_linear_static_sampler_keeps_comparison_reduction_and_anisotropy() {
        for filter in [0x00, 0x01, 0x04, 0x10, 0x14, 0x15] {
            assert_eq!(linear_filter(filter), 0x15);
            for reduction in [0x80, 0x100, 0x180] {
                assert_eq!(linear_filter(filter | reduction), 0x15 | reduction);
            }
        }
        for filter in [0x54, 0x55, 0xd4, 0xd5, 0x154, 0x1d5] {
            assert_eq!(linear_filter(filter), filter);
        }
    }
}
