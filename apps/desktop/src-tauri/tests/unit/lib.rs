use super::*;

#[test]
fn a_directory_joins_the_settings_a_chat_already_has() {
    let mut params = serde_json::json!({ "cwd": "/work/app", "settings": { "outputStyle": "plain", "permissions": { "additionalDirectories": ["/other"] } } });
    add_directory(&mut params, std::path::Path::new("/mockups"));
    assert_eq!(params["settings"]["outputStyle"], "plain");
    assert_eq!(params["settings"]["permissions"]["additionalDirectories"], serde_json::json!(["/other", "/mockups"]));
}

#[test]
fn a_chat_without_settings_gets_the_directory() {
    let mut params = serde_json::json!({ "cwd": "/work/app" });
    add_directory(&mut params, std::path::Path::new("/mockups"));
    assert_eq!(params["settings"]["permissions"]["additionalDirectories"], serde_json::json!(["/mockups"]));
}
