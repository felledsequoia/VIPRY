//! Stand-in format for the console's R9G9B9E5 render targets.
//!
//! `VICTORY_E5_TARGETS=r11g11b10` (off by default) uses R11G11B10_FLOAT
//! instead of R16G16B16A16_FLOAT. Both have no alpha and clamp negatives to
//! zero; reimplemented from the idea in another fork, not copied.

/// The host format used in place of the console's 67.
pub(crate) fn stand_in() -> u32 {
    static FORMAT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FORMAT.get_or_init(|| {
        let asked = std::env::var("VICTORY_E5_TARGETS").unwrap_or_default();
        from_value(Some(asked.trim()))
    })
}

fn from_value(asked: Option<&str>) -> u32 {
    if matches!(asked, Some("r11g11b10" | "1" | "26")) {
        26
    } else {
        10
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_named_values_change_the_stand_in() {
        assert_eq!(from_value(None), 10);
        assert_eq!(from_value(Some("")), 10);
        assert_eq!(from_value(Some("r16g16b16a16")), 10);
        assert_eq!(from_value(Some("r11g11b10")), 26);
        assert_eq!(from_value(Some("1")), 26);
        assert_eq!(from_value(Some("26")), 26);
    }
}
