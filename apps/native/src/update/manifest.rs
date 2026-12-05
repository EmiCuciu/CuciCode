//! The updater manifest a release carries (`latest-native.json`): the version, the notes and, per platform, where the
//! installer is and its signature. The shape is the one `cargo-packager-updater` reads.

use std::collections::BTreeMap;

use cucicode_core::error::{AppError, AppResult};
use semver::Version;
use serde_json::Value;

use super::config::INSTALLER_FORMAT;

const BYTE_ORDER_MARK: char = '\u{feff}';

/// One platform's installer in a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformEntry {
    pub url: String,
    pub signature: String,
    pub format: String,
}

/// A parsed manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateManifest {
    pub version: Version,
    pub notes: Option<String>,
    pub published: Option<String>,
    pub platforms: BTreeMap<String, PlatformEntry>,
}

impl UpdateManifest {
    /// The installer for `platform`, when the manifest has one.
    pub fn entry_for(&self, platform: &str) -> Option<&PlatformEntry> {
        self.platforms.get(platform)
    }
}

/// A version written as `1.2.3` or `v1.2.3`.
pub fn parse_version(text: &str) -> AppResult<Version> {
    let trimmed = text.trim();
    let digits = trimmed.strip_prefix('v').unwrap_or(trimmed);
    Version::parse(digits).map_err(|error| AppError::Invalid(format!("\"{trimmed}\" is not a version: {error}")))
}

/// Whether `offered` is newer than `current`.
pub fn is_newer(current: &Version, offered: &Version) -> bool {
    offered > current
}

fn text_field(node: &Value, key: &str) -> Option<String> {
    node.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn required_text(node: &Value, key: &str, owner: &str) -> AppResult<String> {
    text_field(node, key).filter(|text| !text.trim().is_empty()).ok_or_else(|| AppError::Invalid(format!("the manifest's {owner} has no \"{key}\"")))
}

fn parse_entry(platform: &str, node: &Value) -> AppResult<PlatformEntry> {
    let owner = format!("entry for {platform}");
    let url = required_text(node, "url", &owner)?;
    if !url.starts_with("https://") {
        return Err(AppError::Invalid(format!("the installer for {platform} is not served over https")));
    }
    let format = text_field(node, "format").unwrap_or_else(|| INSTALLER_FORMAT.to_owned());
    Ok(PlatformEntry { url, signature: required_text(node, "signature", &owner)?, format })
}

/// Reads a manifest; a missing version, an unreadable one, or an entry without a url or a signature is an error.
pub fn parse_manifest(text: &str) -> AppResult<UpdateManifest> {
    let document: Value = serde_json::from_str(text.trim_start_matches(BYTE_ORDER_MARK)).map_err(|error| AppError::Invalid(format!("the update manifest is not JSON: {error}")))?;
    let version = parse_version(&required_text(&document, "version", "document")?)?;
    let platforms = document
        .get("platforms")
        .and_then(Value::as_object)
        .ok_or_else(|| AppError::Invalid("the update manifest has no platforms".to_owned()))?
        .iter()
        .map(|(platform, node)| parse_entry(platform, node).map(|entry| (platform.clone(), entry)))
        .collect::<AppResult<BTreeMap<_, _>>>()?;
    Ok(UpdateManifest { version, notes: text_field(&document, "notes"), published: text_field(&document, "pub_date"), platforms })
}
