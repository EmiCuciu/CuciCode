mod update_support;

use cucicode_native::update::manifest::{is_newer, parse_manifest, parse_version};
use cucicode_native::update::plan::plan_update;
use semver::Version;
use update_support::manifest_json;

const PLATFORM: &str = "windows-x86_64";

fn version(text: &str) -> Version {
    parse_version(text).unwrap()
}

#[test]
fn a_manifest_gives_its_version_notes_and_installers() {
    let manifest = parse_manifest(&manifest_json("0.2.0", "c2ln")).unwrap();
    assert_eq!(manifest.version, version("0.2.0"));
    assert_eq!(manifest.notes.as_deref(), Some("Faster tabs"));
    assert_eq!(manifest.published.as_deref(), Some("2026-12-05T10:00:00Z"));
    let entry = manifest.entry_for(PLATFORM).unwrap();
    assert_eq!(entry.url, "https://example.test/setup.exe");
    assert_eq!(entry.signature, "c2ln");
    assert_eq!(entry.format, "nsis");
    assert!(manifest.entry_for("linux-x86_64").is_none());
}

#[test]
fn a_byte_order_mark_before_the_json_is_ignored() {
    let text = format!("\u{feff}{}", manifest_json("0.2.0", "c2ln"));
    assert_eq!(parse_manifest(&text).unwrap().version, version("0.2.0"));
}

#[test]
fn a_manifest_that_is_incomplete_or_insecure_is_refused() {
    assert!(parse_manifest("not json").is_err());
    assert!(parse_manifest(r#"{ "platforms": {} }"#).is_err());
    assert!(parse_manifest(r#"{ "version": "soon", "platforms": {} }"#).is_err());
    assert!(parse_manifest(r#"{ "version": "1.0.0" }"#).is_err());
    assert!(parse_manifest(r#"{ "version": "1.0.0", "platforms": { "windows-x86_64": { "url": "https://x.test/a.exe" } } }"#).is_err());
    assert!(parse_manifest(r#"{ "version": "1.0.0", "platforms": { "windows-x86_64": { "signature": "c2ln" } } }"#).is_err());
    assert!(parse_manifest(r#"{ "version": "1.0.0", "platforms": { "windows-x86_64": { "signature": "c2ln", "url": "http://x.test/a.exe" } } }"#).is_err());
}

#[test]
fn versions_compare_by_number_not_by_text() {
    assert!(is_newer(&version("0.9.0"), &version("0.10.0")));
    assert!(is_newer(&version("0.1.9"), &version("0.2.0")));
    assert!(is_newer(&version("1.0.0-rc.1"), &version("1.0.0")));
    assert!(!is_newer(&version("0.2.0"), &version("0.2.0")));
    assert!(!is_newer(&version("0.3.0"), &version("0.2.9")));
    assert_eq!(version("v1.2.3"), version("1.2.3"));
    assert!(parse_version("one").is_err());
}

#[test]
fn only_a_newer_manifest_with_a_matching_installer_is_offered() {
    let newer = parse_manifest(&manifest_json("0.2.0", "c2ln")).unwrap();
    let offered = plan_update(&version("0.1.0"), &newer, PLATFORM).unwrap().unwrap();
    assert_eq!(offered.version, version("0.2.0"));
    assert_eq!(offered.url, "https://example.test/setup.exe");
    assert_eq!(offered.signature, "c2ln");
    assert!(plan_update(&version("0.2.0"), &newer, PLATFORM).unwrap().is_none());
    assert!(plan_update(&version("0.3.0"), &newer, PLATFORM).unwrap().is_none());
    assert!(plan_update(&version("0.1.0"), &newer, "linux-x86_64").is_err());
    let other_format = parse_manifest(&manifest_json("0.2.0", "c2ln").replace("nsis", "wix")).unwrap();
    assert!(plan_update(&version("0.1.0"), &other_format, PLATFORM).is_err());
}
