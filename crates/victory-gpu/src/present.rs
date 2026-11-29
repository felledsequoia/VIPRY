//! Present-path switches. Each switch lives in its own module; `host.rs`
//! keeps only the call lines around the swap chain's Present.

#[cfg(windows)]
pub(crate) mod smooth;
#[cfg(windows)]
pub(crate) mod tearing;
