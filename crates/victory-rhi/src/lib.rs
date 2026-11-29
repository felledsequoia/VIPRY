//! `victory-rhi`: replacements for functions of the title's renderer backend (retail build, fixed addresses).
//!
//! Ported from cyberclanker/victory-rhi (GPL-3.0), reduced to what layer 1 (the descriptor layer) and layer 2 (the texture state tracker, `layer_tracker`) need: the site
//! (an address in the image and the bytes expected there), the jump, the trampolines for wrapped functions, and the
//! layer itself (`layer_descriptors`). A site names the bytes expected at its address; another build, or bytes
//! already changed, leaves the function alone and says so. The first 12 bytes of a replaced function become
//! `mov rax, imm64; jmp rax`. The installer runs before any title code does.

#![cfg(windows)]

pub mod descriptor_flush;
pub mod layer_descriptors;
pub mod layer_ring;
pub mod layer_sites;
pub mod layer_tracker;
pub mod tracker_check;
pub mod tracker_model;
pub mod tracker_plan;
pub mod tramp;
pub mod usage_maps;
pub mod wrap;

unsafe extern "system" {
    fn VirtualProtect(addr: *mut u8, size: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: isize, addr: *const u8, size: usize) -> i32;
    fn GetCurrentProcess() -> isize;
}

/// One function of the title: where it is (offset in the image) and the bytes expected there.
#[derive(Clone, Copy)]
pub struct Site {
    pub name: &'static str,
    pub rva: usize,
    pub expected: &'static [u8],
}

/// How a function is hooked. Only the full replacement exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Replace,
}

/// A hook's switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    On,
    Check,
}

impl Mode {
    /// Parses a switch that is on unless it says otherwise: nothing or `1` is on, `0` is off, `check` is check.
    pub fn parse_default_on(value: Option<&str>) -> Mode {
        match value.map(str::trim) {
            Some("0") => Mode::Off,
            Some(v) if v.eq_ignore_ascii_case("check") => Mode::Check,
            _ => Mode::On,
        }
    }
}

/// The twelve bytes `mov rax, imm64; jmp rax`.
pub fn jump_bytes(target: usize) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[0] = 0x48;
    b[1] = 0xB8;
    b[2..10].copy_from_slice(&(target as u64).to_le_bytes());
    b[10] = 0xFF;
    b[11] = 0xE0;
    b
}

/// Checks `actual` (the bytes at the site) against what the site expects.
pub fn check_bytes(actual: &[u8], site: &Site) -> Result<(), String> {
    if site.expected.len() < 12 {
        return Err(format!("{}: the site names fewer than 12 bytes", site.name));
    }
    if actual.len() < site.expected.len() {
        return Err(format!("{}: the image ends before the site", site.name));
    }
    if actual[..site.expected.len()] != *site.expected {
        return Err(format!(
            "{}: the bytes at {:#x} are {:02x?}, not the expected ones (another build, or already changed)",
            site.name,
            site.rva,
            &actual[..site.expected.len().min(16)]
        ));
    }
    Ok(())
}

/// Checks the site in `image` and writes the jump over its first bytes. Pure: no protection, no flushing.
pub fn patch_image(image: &mut [u8], site: &Site, target: usize, kind: Kind) -> Result<(), String> {
    let Kind::Replace = kind;
    let end = site.rva.checked_add(site.expected.len()).filter(|&e| e <= image.len());
    let Some(end) = end else {
        return Err(format!("{}: the site at {:#x} lies outside the image", site.name, site.rva));
    };
    check_bytes(&image[site.rva..end], site)?;
    image[site.rva..site.rva + 12].copy_from_slice(&jump_bytes(target));
    Ok(())
}

/// Installs a hook at `base + site.rva` (`size` is the image's size). Logs what it did or why not.
pub fn install(base: usize, size: usize, site: &Site, target: usize, kind: Kind) -> Result<(), String> {
    let result = (|| {
        let end = site.rva.checked_add(site.expected.len()).filter(|&e| e <= size);
        if end.is_none() {
            return Err(format!("{}: the site at {:#x} lies outside the image", site.name, site.rva));
        }
        let at = (base + site.rva) as *mut u8;
        // SAFETY: inside the mapped image (checked above); title code has not run yet, so nothing else touches it.
        let actual = unsafe { std::slice::from_raw_parts(at, site.expected.len()) };
        check_bytes(actual, site)?;
        let Kind::Replace = kind;
        let jump = jump_bytes(target);
        let mut old = 0u32;
        // SAFETY: made writable for the copy and put back; the range was checked.
        unsafe {
            if VirtualProtect(at, jump.len(), 0x40, &mut old) == 0 {
                return Err(format!("{}: the page could not be made writable", site.name));
            }
            std::ptr::copy_nonoverlapping(jump.as_ptr(), at, jump.len());
            VirtualProtect(at, jump.len(), old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), at, jump.len());
        }
        Ok(())
    })();
    match &result {
        Ok(()) => eprintln!("VIctory: hook {} installed at {:#x} (the title's function replaced)", site.name, site.rva),
        Err(why) => eprintln!("VIctory: hook not installed, the title's code is left alone: {why}"),
    }
    result
}

/// Installs the layers whose switches are on. Called once, before the title runs.
pub fn install_hooks(base: usize, size: usize) {
    layer_descriptors::install(base, size);
    layer_tracker::install(base, size);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: Site = Site { name: "T", rva: 8, expected: &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13] };

    #[test]
    fn jump_encoding() {
        let j = jump_bytes(0x1122_3344_5566_7788);
        assert_eq!(j, [0x48, 0xB8, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0xFF, 0xE0]);
    }

    #[test]
    fn patch_checks_bytes_and_writes_jump() {
        let mut img = vec![0u8; 64];
        img[8..21].copy_from_slice(SITE.expected);
        patch_image(&mut img, &SITE, 0xAABB, Kind::Replace).unwrap();
        assert_eq!(&img[8..20], &jump_bytes(0xAABB));
        assert_eq!(img[20], 13); // bytes after the jump stay
        // already patched: the bytes no longer match
        assert!(patch_image(&mut img, &SITE, 0xAABB, Kind::Replace).is_err());
    }

    #[test]
    fn wrong_bytes_and_bounds_are_refused() {
        let mut img = vec![0u8; 64];
        assert!(patch_image(&mut img, &SITE, 1, Kind::Replace).is_err());
        assert!(img.iter().all(|&b| b == 0));
        let mut short = vec![0u8; 12];
        assert!(patch_image(&mut short, &SITE, 1, Kind::Replace).is_err());
        let tiny = Site { name: "S", rva: 0, expected: &[1, 2, 3] };
        assert!(check_bytes(&[1, 2, 3], &tiny).is_err());
    }

    #[test]
    fn switch_values() {
        assert_eq!(Mode::parse_default_on(None), Mode::On);
        assert_eq!(Mode::parse_default_on(Some("0")), Mode::Off);
        assert_eq!(Mode::parse_default_on(Some("1")), Mode::On);
        assert_eq!(Mode::parse_default_on(Some("check")), Mode::Check);
        assert_eq!(Mode::parse_default_on(Some("CHECK")), Mode::Check);
        assert_eq!(Mode::parse_default_on(Some("")), Mode::On);
    }
}
