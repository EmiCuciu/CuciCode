use cucicode_native::appearance::{choice_from, rust_palettes, ThemeChoice};
use serde_json::{json, Map, Value};

fn document(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

#[test]
fn the_stored_theme_word_is_the_choice() {
    assert_eq!(choice_from(&document(json!({ "native": { "theme": "light" } }))), ThemeChoice::Light);
    assert_eq!(choice_from(&document(json!({ "native": { "theme": "dark" } }))), ThemeChoice::Dark);
    assert_eq!(choice_from(&document(json!({ "native": { "theme": "system" } }))), ThemeChoice::System);
}

#[test]
fn without_a_usable_setting_the_system_decides() {
    assert_eq!(choice_from(&document(json!({}))), ThemeChoice::System);
    assert_eq!(choice_from(&document(json!({ "native": {} }))), ThemeChoice::System);
    assert_eq!(choice_from(&document(json!({ "native": { "theme": 3 } }))), ThemeChoice::System);
    assert_eq!(choice_from(&document(json!({ "native": { "theme": "purple" } }))), ThemeChoice::System);
    assert_eq!(choice_from(&document(json!({ "chat": { "theme": "dark" } }))), ThemeChoice::System);
}

#[test]
fn the_bundled_rust_theme_has_a_light_and_a_dark_palette() {
    let Some((light, dark)) = rust_palettes() else { panic!("the bundled theme should hold a light and a dark palette") };
    assert!(!light.mode.is_dark());
    assert!(dark.mode.is_dark());
    assert!(light.colors.primary.is_some());
    assert!(dark.colors.background.is_some());
}

#[test]
fn both_code_block_palettes_parse() {
    assert!(cucicode_native::code_palette::palettes_parse());
}

#[test]
fn the_stored_fonts_are_read_trimmed_and_blank_means_the_theme_default() {
    use cucicode_native::appearance::{fonts_from, Fonts};
    assert_eq!(fonts_from(&document(json!({ "native": { "font": " Inter ", "codeFont": "Cascadia Code" } }))), Fonts { ui: Some("Inter".into()), code: Some("Cascadia Code".into()) });
    assert_eq!(fonts_from(&document(json!({ "native": { "font": "", "codeFont": 3 } }))), Fonts::default());
}
