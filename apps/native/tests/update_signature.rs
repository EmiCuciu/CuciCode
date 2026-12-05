mod update_support;

use std::fs;

use cucicode_native::update::config::{platform_key, public_key, public_key_from, INSTALLER_ARGUMENTS};
use cucicode_native::update::install::{installer_file_name, stage_verified};
use cucicode_native::update::manifest::parse_version;
use cucicode_native::update::signature::verify;
use cucicode_native::update::AvailableUpdate;
use update_support::TestSigner;

const INSTALLER: &[u8] = b"pretend installer bytes";

fn offer(signature: String) -> AvailableUpdate {
    AvailableUpdate { version: parse_version("0.2.0").unwrap(), notes: None, url: "https://example.test/setup.exe".to_owned(), signature }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("cucicode-native-update-{name}-{}", std::process::id()));
    fs::remove_dir_all(&folder).ok();
    folder
}

#[test]
fn a_download_signed_by_the_trusted_key_verifies() {
    let signer = TestSigner::generate();
    verify(&signer.public_key, &signer.sign(INSTALLER), INSTALLER).unwrap();
}

#[test]
fn a_changed_download_a_foreign_key_or_a_garbled_signature_fails() {
    let signer = TestSigner::generate();
    let signature = signer.sign(INSTALLER);
    assert!(verify(&signer.public_key, &signature, b"pretend installer bytes!").is_err());
    assert!(verify(&TestSigner::generate().public_key, &signature, INSTALLER).is_err());
    assert!(verify(&signer.public_key, "not base64 at all", INSTALLER).is_err());
    assert!(verify(&signer.public_key, "bm90IGEgc2lnbmF0dXJl", INSTALLER).is_err());
    assert!(verify("bm90IGEga2V5", &signature, INSTALLER).is_err());
    assert!(verify(&signer.public_key, "", INSTALLER).is_err());
}

#[test]
fn a_verified_installer_is_written_under_its_versioned_name() {
    let signer = TestSigner::generate();
    let update = offer(signer.sign(INSTALLER));
    let folder = scratch("staged");
    let path = stage_verified(&update, INSTALLER, &signer.public_key, &folder).unwrap();
    assert_eq!(path, folder.join("CuciCode-Native-0.2.0-setup.exe"));
    assert_eq!(installer_file_name(&update), "CuciCode-Native-0.2.0-setup.exe");
    assert_eq!(fs::read(&path).unwrap(), INSTALLER);
    fs::remove_dir_all(&folder).ok();
}

#[test]
fn an_installer_that_does_not_verify_is_never_written() {
    let signer = TestSigner::generate();
    let update = offer(signer.sign(INSTALLER));
    let folder = scratch("refused");
    assert!(stage_verified(&update, b"tampered", &signer.public_key, &folder).is_err());
    assert!(stage_verified(&update, INSTALLER, &TestSigner::generate().public_key, &folder).is_err());
    assert!(!folder.exists());
}

#[test]
fn the_trusted_key_is_the_one_the_tauri_updater_uses() {
    let key = public_key().unwrap();
    let tauri_config: serde_json::Value = serde_json::from_str(include_str!("../../desktop/src-tauri/tauri.conf.json")).unwrap();
    assert_eq!(Some(key.as_str()), tauri_config["plugins"]["updater"]["pubkey"].as_str());
    let signer = TestSigner::generate();
    assert!(verify(&key, &signer.sign(INSTALLER), INSTALLER).is_err());
}

#[test]
fn the_key_is_read_from_a_configuration_text() {
    assert_eq!(public_key_from(r#"{ "plugins": { "updater": { "pubkey": "abc" } } }"#).unwrap(), "abc");
    assert!(public_key_from(r#"{ "plugins": {} }"#).is_err());
    assert!(public_key_from(r#"{ "plugins": { "updater": { "pubkey": 3 } } }"#).is_err());
    assert!(public_key_from("not json").is_err());
}

#[test]
fn the_platform_key_and_installer_arguments_are_the_ones_the_release_publishes() {
    if cfg!(all(windows, target_arch = "x86_64")) {
        assert_eq!(platform_key(), "windows-x86_64");
    }
    assert_eq!(INSTALLER_ARGUMENTS, ["/P", "/R"]);
}
