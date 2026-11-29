//! F1's KEY BINDINGS: the mouse and keyboard bindings (`bindings.ini`, F1's MOUSE AND KEYBOARD)
//! as a list of their own that edits them: a line's keys replaced by the key or mouse button
//! pressed, written at once and read again by the input module (`crate::MNK_BINDINGS_CHANGED`).
//!
//! Reimplemented from reading trustno1-coder/VIctory-NVIDIA's menu (GPL-3.0).

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_DOWN, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP};

const TITLE: &str = "KEY BINDINGS                      ESC GOES BACK";
const HELP: &str = "UP/DOWN PICK  ENTER, THEN A KEY OR MOUSE BUTTON";
const HELP_PAD: &str = "D-PAD PICK   A/CROSS, THEN A KEY OR MOUSE BUTTON";
const BACK: &str = "BACK TO THE SETTINGS";
/// What is said when the row cannot open the list.
pub(super) const OFF: &str = "TURN ON MOUSE AND KEYBOARD AND RESTART FIRST";
/// The three lines under the list.
pub(super) const ABOUT: [&str; 3] = [
    "THE KEY OR MOUSE BUTTON PRESSED REPLACES THE LINE KEYS.",
    "ESC CANCELS. LEFT/RIGHT CHANGES THE SENSITIVITY.",
    "SAVED TO BINDINGS.INI AND USED AT ONCE.",
];
const COULD_NOT_SAVE: &str = "COULD NOT SAVE BINDINGS.INI";

pub(super) const SENSITIVITY: &str = "Sensitivity";
/// The name in the file, and on the line.
pub(super) const ROWS: [(&str, &str); 21] = [
    ("MoveUp", "MOVE FORWARD"),
    ("MoveDown", "MOVE BACK"),
    ("MoveLeft", "MOVE LEFT"),
    ("MoveRight", "MOVE RIGHT"),
    ("RT", "RT (SHOOT, ACCELERATE)"),
    ("LT", "LT (AIM, BRAKE)"),
    ("A", "A (CONFIRM)"),
    ("B", "B (BACK)"),
    ("X", "X"),
    ("Y", "Y (CAR IN OR OUT)"),
    ("LB", "LB"),
    ("RB", "RB"),
    ("LS", "LEFT STICK CLICK"),
    ("RS", "RIGHT STICK CLICK"),
    ("Menu", "MENU"),
    ("View", "VIEW"),
    ("DpadUp", "D-PAD UP"),
    ("DpadDown", "D-PAD DOWN"),
    ("DpadLeft", "D-PAD LEFT"),
    ("DpadRight", "D-PAD RIGHT"),
    (SENSITIVITY, "MOUSE SENSITIVITY"),
];

pub(super) struct Binds {
    file: PathBuf,
    text: String,
    pub(super) at: usize,
    /// Waiting for a key: what was held when the wait began (it must be let go first).
    pub(super) waiting: Option<[bool; 256]>,
}

impl Binds {
    /// The bindings file (`crate::mnk_bindings`, written from the shipped layout first when
    /// there is none), if MOUSE AND KEYBOARD is on in this run.
    pub(super) fn open() -> Option<Binds> {
        if std::env::var_os("VICTORY_MNK").is_some_and(|v| v == "0") {
            return None;
        }
        let file: PathBuf = crate::mnk_bindings::ensure()?;
        let text = std::fs::read_to_string(&file).ok()?;
        Some(Binds { file, text, at: 0, waiting: None })
    }

    #[cfg(test)]
    pub(super) fn of(text: &str) -> Binds {
        Binds { file: PathBuf::new(), text: text.to_owned(), at: 0, waiting: None }
    }

    /// What the file sets `name` to, upper case ("" if nothing).
    pub(super) fn value(&self, name: &str) -> String {
        self.text.lines().find_map(|l| setting(l, name)).map(|v| v.trim().to_ascii_uppercase()).unwrap_or_default()
    }

    /// `name` set to `value` (its first line replaced, others of it dropped), written.
    pub(super) fn set(&mut self, name: &str, value: &str) -> bool {
        self.text = with(&self.text, name, value);
        let written = std::fs::write(&self.file, &self.text).is_ok();
        if written {
            crate::MNK_BINDINGS_CHANGED.fetch_add(1, Relaxed);
        }
        written
    }

    /// The sensitivity a step up or down (0.015 each), written; the new value.
    pub(super) fn sensitivity(&mut self, step: isize) -> Option<String> {
        let now = self.value(SENSITIVITY).parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.135);
        let next = format!("{:.3}", (now + 0.015 * step as f32).clamp(0.015, 1.5));
        self.set(SENSITIVITY, &next).then_some(next)
    }

    pub(super) fn listen(&mut self) {
        self.waiting = Some(held());
    }

    /// While waiting: a key or mouse button pressed since (not Esc, which cancels, nor F1).
    pub(super) fn heard(&mut self) -> Option<u8> {
        let was = self.waiting.as_mut()?;
        let now = held();
        let key = (1..255).find(|&vk| now[vk] && !was[vk] && !matches!(vk, 0x1B | 0x70)).map(|vk| vk as u8);
        *was = now;
        if key.is_some() {
            self.waiting = None;
        }
        key
    }
}

fn held() -> [bool; 256] {
    let mut down = [false; 256];
    for (vk, d) in down.iter_mut().enumerate().skip(1).take(254) {
        // SAFETY: a plain query.
        *d = unsafe { GetAsyncKeyState(vk as i32) } < 0;
    }
    down
}

/// The value of a `name = value` line (case aside), comments cut.
fn setting<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (k, v) = line.split('#').next()?.split_once('=')?;
    k.trim().eq_ignore_ascii_case(name).then_some(v)
}

fn with(text: &str, name: &str, value: &str) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let mut done = false;
    for line in text.lines() {
        if setting(line, name).is_some() {
            if !done {
                out.push(format!("{name} = {value}"));
                done = true;
            }
            continue;
        }
        out.push(line.to_owned());
    }
    if !done {
        out.push(format!("{name} = {value}"));
    }
    out.join(end) + end
}

/// A key as the bindings file names it (what the input module reads).
pub(super) fn name_of(vk: u8) -> String {
    match vk {
        b'A'..=b'Z' | b'0'..=b'9' => (vk as char).to_string(),
        1 => "Mouse1".into(),
        2 => "Mouse2".into(),
        4 => "Mouse3".into(),
        5 => "Mouse4".into(),
        6 => "Mouse5".into(),
        8 => "Backspace".into(),
        9 => "Tab".into(),
        13 => "Enter".into(),
        16 => "Shift".into(),
        17 => "Ctrl".into(),
        18 => "Alt".into(),
        32 => "Space".into(),
        37 => "Left".into(),
        38 => "Up".into(),
        39 => "Right".into(),
        40 => "Down".into(),
        _ => format!("0x{vk:02X}"),
    }
}

#[cfg(test)]
pub(super) fn edited(text: &str, name: &str, value: &str) -> String {
    with(text, name, value)
}

/// The list in the box's lines: a title, a help line, a blank, then `rows` lines of the rows.
pub(super) fn list(b: &Binds, rows: usize, columns: usize, pad: bool) -> Vec<String> {
    let mut out = vec![TITLE.to_owned(), (if pad { HELP_PAD } else { HELP }).to_owned(), String::new()];
    let total = ROWS.len() + 1;
    let first = b.at.saturating_sub(rows / 2).min(total.saturating_sub(rows));
    for row in first..(first + rows).min(total) {
        let cursor = if row == b.at { '>' } else { ' ' };
        let line = match ROWS.get(row) {
            Some((name, label)) => {
                let value = b.value(name);
                format!("{cursor} {label:<27} {}", if value.is_empty() { "NONE" } else { &value })
            }
            None => format!("{cursor} {BACK}"),
        };
        out.push(line.chars().take(columns).collect());
    }
    while out.len() < 3 + rows {
        out.push(String::new());
    }
    out
}

/// A key of the menu while the list is open. `true`: back to the settings.
pub(super) fn key(b: &mut Binds, vk: u16, note: &mut String, columns: usize) -> bool {
    if b.waiting.is_some() {
        return false;
    }
    let n = ROWS.len() + 1;
    let sensitivity = ROWS.get(b.at).is_some_and(|(name, _)| *name == SENSITIVITY);
    match vk {
        VK_UP => b.at = (b.at + n - 1) % n,
        VK_DOWN => b.at = (b.at + 1) % n,
        VK_RETURN if b.at == ROWS.len() => return true,
        VK_LEFT | VK_RIGHT if sensitivity => {
            *note = match b.sensitivity(if vk == VK_LEFT { -1 } else { 1 }) {
                Some(v) => format!("MOUSE SENSITIVITY: {v}"),
                None => COULD_NOT_SAVE.to_owned(),
            };
        }
        VK_RETURN if !sensitivity => {
            let label = ROWS[b.at].1;
            b.listen();
            *note = format!("PRESS A KEY OR MOUSE BUTTON: {label}").chars().take(columns).collect();
        }
        _ => {}
    }
    false
}

/// While a binding waits for its key: the key or button pressed is written. The note to show, if
/// one was pressed.
pub(super) fn hear(b: &mut Binds, columns: usize) -> Option<String> {
    let vk = b.heard()?;
    let (name, label) = ROWS[b.at];
    let key = name_of(vk);
    let note = if b.set(name, &key) { format!("{label}: {}", key.to_ascii_uppercase()) } else { COULD_NOT_SAVE.to_owned() };
    Some(note.chars().take(columns).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_replaced_and_the_rest_kept() {
        let text = "# keys\r\nRT = Mouse1\r\nLT = Mouse2\r\nRT = Space\r\n";
        let out = edited(text, "RT", "Mouse3");
        assert_eq!(out, "# keys\r\nRT = Mouse3\r\nLT = Mouse2\r\n");
        assert!(edited("A = Enter\n", "B", "R").ends_with("B = R\n"));
    }

    #[test]
    fn the_list_fits_the_box_and_every_character_has_a_picture() {
        use super::super::font::glyph;
        let b = Binds::of(crate::mnk_bindings::DEFAULT);
        for at in 0..=ROWS.len() {
            let mut b = Binds::of(crate::mnk_bindings::DEFAULT);
            b.at = at;
            for line in list(&b, 20, 60, at % 2 == 0) {
                assert!(line.len() <= 60, "{line}");
                assert!(line.bytes().all(|c| glyph(c.to_ascii_uppercase()) != glyph(b'#')), "{line}");
            }
        }
        assert_eq!(b.value("RT"), "MOUSE1");
        for line in ABOUT.iter().chain(&[OFF, COULD_NOT_SAVE]) {
            assert!(line.len() <= 60 && line.bytes().all(|c| glyph(c) != glyph(b'#')), "{line}");
        }
    }
}
