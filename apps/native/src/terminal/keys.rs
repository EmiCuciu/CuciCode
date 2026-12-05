//! Pure translation of key presses and pasted text into the bytes a shell expects.

const ESCAPE: &str = "\x1b";
const CONTROL_LETTER_BASE: u8 = b'a' - 1;
const MODIFIER_SHIFT: u8 = 1;
const MODIFIER_ALT: u8 = 2;
const MODIFIER_CONTROL: u8 = 4;
const BRACKETED_PASTE_START: &str = "\x1b[200~";
const BRACKETED_PASTE_END: &str = "\x1b[201~";
const FUNCTION_KEYS: [(&str, &str); 12] = [
    ("f1", "\x1bOP"),
    ("f2", "\x1bOQ"),
    ("f3", "\x1bOR"),
    ("f4", "\x1bOS"),
    ("f5", "\x1b[15~"),
    ("f6", "\x1b[17~"),
    ("f7", "\x1b[18~"),
    ("f8", "\x1b[19~"),
    ("f9", "\x1b[20~"),
    ("f10", "\x1b[21~"),
    ("f11", "\x1b[23~"),
    ("f12", "\x1b[24~"),
];
const CONTROL_PUNCTUATION: [(&str, &str); 5] = [("[", "\x1b"), ("\\", "\x1c"), ("]", "\x1d"), ("^", "\x1e"), ("_", "\x1f")];

/// The modifier keys held with a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyModifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyModifiers {
    fn xterm_parameter(self) -> Option<u8> {
        let value = u8::from(self.shift) * MODIFIER_SHIFT + u8::from(self.alt) * MODIFIER_ALT + u8::from(self.control) * MODIFIER_CONTROL;
        (value > 0).then_some(value + 1)
    }
}

/// How the terminal's modes change what keys send.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyModes {
    pub application_cursor: bool,
}

fn cursor_key(letter: char, modifiers: KeyModifiers, modes: KeyModes) -> String {
    match modifiers.xterm_parameter() {
        Some(parameter) => format!("{ESCAPE}[1;{parameter}{letter}"),
        None if modes.application_cursor => format!("{ESCAPE}O{letter}"),
        None => format!("{ESCAPE}[{letter}"),
    }
}

fn tilde_key(number: u8, modifiers: KeyModifiers) -> String {
    match modifiers.xterm_parameter() {
        Some(parameter) => format!("{ESCAPE}[{number};{parameter}~"),
        None => format!("{ESCAPE}[{number}~"),
    }
}

fn named_key(key: &str, modifiers: KeyModifiers, modes: KeyModes) -> Option<String> {
    let text = match key {
        "enter" => "\r".to_owned(),
        "tab" if modifiers.shift => format!("{ESCAPE}[Z"),
        "tab" => "\t".to_owned(),
        "escape" => ESCAPE.to_owned(),
        "backspace" if modifiers.alt => format!("{ESCAPE}\x7f"),
        "backspace" if modifiers.control => "\x08".to_owned(),
        "backspace" => "\x7f".to_owned(),
        "space" if modifiers.control => "\0".to_owned(),
        "up" => cursor_key('A', modifiers, modes),
        "down" => cursor_key('B', modifiers, modes),
        "right" => cursor_key('C', modifiers, modes),
        "left" => cursor_key('D', modifiers, modes),
        "home" => cursor_key('H', modifiers, modes),
        "end" => cursor_key('F', modifiers, modes),
        "insert" => tilde_key(2, modifiers),
        "delete" => tilde_key(3, modifiers),
        "pageup" => tilde_key(5, modifiers),
        "pagedown" => tilde_key(6, modifiers),
        other => FUNCTION_KEYS.iter().find(|(name, _)| *name == other).map(|(_, bytes)| (*bytes).to_owned())?,
    };
    Some(text)
}

fn control_character(key: &str) -> Option<String> {
    if let Some((_, bytes)) = CONTROL_PUNCTUATION.iter().find(|(name, _)| *name == key) {
        return Some((*bytes).to_owned());
    }
    let mut characters = key.chars();
    let letter = characters.next().filter(|letter| letter.is_ascii_lowercase() && characters.next().is_none())?;
    Some(char::from(letter as u8 - CONTROL_LETTER_BASE).to_string())
}

/// The text a key press sends to the shell, or `None` when it sends nothing (a lone modifier, or a shortcut of the app).
/// `key` is the key's name as GPUI gives it and `typed` the character it would type.
pub fn key_to_text(key: &str, typed: Option<&str>, modifiers: KeyModifiers, modes: KeyModes) -> Option<String> {
    if let Some(text) = named_key(key, modifiers, modes) {
        return Some(text);
    }
    if modifiers.control && !modifiers.alt {
        return control_character(key);
    }
    let typed = typed.filter(|typed| !typed.is_empty())?;
    if modifiers.alt {
        return Some(format!("{ESCAPE}{typed}"));
    }
    Some(typed.to_owned())
}

/// The text a paste sends: line breaks become carriage returns, wrapped in the bracketed paste markers when the shell asked for them.
pub fn paste_text(text: &str, bracketed: bool) -> String {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        format!("{BRACKETED_PASTE_START}{normalized}{BRACKETED_PASTE_END}")
    } else {
        normalized
    }
}
