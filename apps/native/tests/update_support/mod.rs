#![allow(dead_code)]

use std::io::Cursor;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use minisign::{KeyPair, SecretKey};

pub struct TestSigner {
    pub public_key: String,
    secret: SecretKey,
}

impl TestSigner {
    pub fn generate() -> Self {
        let KeyPair { pk, sk } = KeyPair::generate_unencrypted_keypair().unwrap();
        Self { public_key: STANDARD.encode(pk.to_box().unwrap().to_string()), secret: sk }
    }

    pub fn sign(&self, data: &[u8]) -> String {
        let signature = minisign::sign(None, &self.secret, Cursor::new(data), Some("timestamp:1\tfile:test"), Some("test signature")).unwrap();
        STANDARD.encode(signature.to_string())
    }
}

pub fn release_listing() -> String {
    r#"[
        { "tag_name": "v0.9.0", "draft": false, "prerelease": false, "assets": [
            { "name": "latest.json", "browser_download_url": "https://example.test/v0.9.0/latest.json" } ] },
        { "tag_name": "native-v0.2.0", "draft": false, "prerelease": true, "assets": [
            { "name": "CuciCode-Native-0.2.0-windows-x64-setup.exe", "browser_download_url": "https://example.test/native-v0.2.0/setup.exe" },
            { "name": "latest-native.json", "browser_download_url": "https://example.test/native-v0.2.0/latest-native.json" } ] },
        { "tag_name": "native-v0.10.0", "draft": false, "prerelease": true, "assets": [
            { "name": "latest-native.json", "browser_download_url": "https://example.test/native-v0.10.0/latest-native.json" } ] },
        { "tag_name": "native-v0.11.0", "draft": true, "prerelease": true, "assets": [
            { "name": "latest-native.json", "browser_download_url": "https://example.test/native-v0.11.0/latest-native.json" } ] },
        { "tag_name": "native-vbroken", "draft": false, "prerelease": true, "assets": [] },
        { "tag_name": "release-native-v5.0.0", "draft": false, "prerelease": false, "assets": [] },
        { "tag_name": "v1.0.0-native", "draft": false, "prerelease": false, "assets": [] }
    ]"#
    .to_owned()
}

pub fn manifest_json(version: &str, signature: &str) -> String {
    format!(
        r#"{{
            "version": "{version}",
            "notes": "Faster tabs",
            "pub_date": "2026-12-05T10:00:00Z",
            "platforms": {{
                "windows-x86_64": {{ "signature": "{signature}", "url": "https://example.test/setup.exe", "format": "nsis" }}
            }}
        }}"#
    )
}
