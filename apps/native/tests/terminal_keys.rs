use cucicode_native::terminal::keys::{key_to_text, paste_text, KeyModes, KeyModifiers};

const NONE: KeyModifiers = KeyModifiers { control: false, alt: false, shift: false };
const CONTROL: KeyModifiers = KeyModifiers { control: true, alt: false, shift: false };
const ALT: KeyModifiers = KeyModifiers { control: false, alt: true, shift: false };
const SHIFT: KeyModifiers = KeyModifiers { control: false, alt: false, shift: true };
const MODES: KeyModes = KeyModes { application_cursor: false };
const APPLICATION: KeyModes = KeyModes { application_cursor: true };

fn text(key: &str, typed: Option<&str>, modifiers: KeyModifiers) -> Option<String> {
    key_to_text(key, typed, modifiers, MODES)
}

#[test]
fn named_keys_send_their_control_sequences() {
    assert_eq!(text("enter", None, NONE).as_deref(), Some("\r"));
    assert_eq!(text("tab", None, NONE).as_deref(), Some("\t"));
    assert_eq!(text("tab", None, SHIFT).as_deref(), Some("\x1b[Z"));
    assert_eq!(text("escape", None, NONE).as_deref(), Some("\x1b"));
    assert_eq!(text("backspace", None, NONE).as_deref(), Some("\x7f"));
    assert_eq!(text("delete", None, NONE).as_deref(), Some("\x1b[3~"));
    assert_eq!(text("pageup", None, NONE).as_deref(), Some("\x1b[5~"));
    assert_eq!(text("f5", None, NONE).as_deref(), Some("\x1b[15~"));
}

#[test]
fn arrows_follow_the_cursor_mode_and_modifiers() {
    assert_eq!(text("up", None, NONE).as_deref(), Some("\x1b[A"));
    assert_eq!(key_to_text("up", None, NONE, APPLICATION).as_deref(), Some("\x1bOA"));
    assert_eq!(text("left", None, CONTROL).as_deref(), Some("\x1b[1;5D"));
    assert_eq!(text("right", None, SHIFT).as_deref(), Some("\x1b[1;2C"));
    assert_eq!(text("home", None, NONE).as_deref(), Some("\x1b[H"));
}

#[test]
fn control_letters_become_control_characters() {
    assert_eq!(text("c", Some("c"), CONTROL).as_deref(), Some("\x03"));
    assert_eq!(text("d", None, CONTROL).as_deref(), Some("\x04"));
    assert_eq!(text("z", None, CONTROL).as_deref(), Some("\x1a"));
    assert_eq!(text("space", Some(" "), CONTROL).as_deref(), Some("\0"));
    assert_eq!(text("[", None, CONTROL).as_deref(), Some("\x1b"));
    assert_eq!(text("1", None, CONTROL), None);
}

#[test]
fn alt_prefixes_escape_and_plain_keys_send_what_they_type() {
    assert_eq!(text("f", Some("f"), ALT).as_deref(), Some("\x1bf"));
    assert_eq!(text("a", Some("a"), NONE).as_deref(), Some("a"));
    assert_eq!(text("a", Some("A"), SHIFT).as_deref(), Some("A"));
    assert_eq!(text("space", Some(" "), NONE).as_deref(), Some(" "));
    assert_eq!(text("shift", None, SHIFT), None);
}

#[test]
fn pasted_text_uses_carriage_returns_and_brackets_when_asked() {
    assert_eq!(paste_text("a\nb\r\nc", false), "a\rb\rc");
    assert_eq!(paste_text("ls", true), "\x1b[200~ls\x1b[201~");
}
