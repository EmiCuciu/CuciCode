use cucicode_native::appearance::{choice_from, ThemeChoice};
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
