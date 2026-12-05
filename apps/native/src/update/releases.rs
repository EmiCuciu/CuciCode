//! The repository's release listing, narrowed to CuciCode Native: only `native-v*` tags count, so the Tauri app's
//! releases are never offered, and drafts are skipped.

use cucicode_core::error::{AppError, AppResult};
use semver::Version;
use serde_json::Value;

use super::config::{MANIFEST_ASSET, TAG_PREFIX};
use super::manifest::parse_version;

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
}

/// A published CuciCode Native release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRelease {
    pub tag: String,
    pub version: Version,
    pub assets: Vec<ReleaseAsset>,
}

impl NativeRelease {
    /// Where the release's updater manifest can be downloaded, when it carries one.
    pub fn manifest_url(&self) -> Option<&str> {
        self.assets.iter().find(|asset| asset.name == MANIFEST_ASSET).map(|asset| asset.url.as_str())
    }
}

/// The version a tag names when it belongs to CuciCode Native; any other tag is `None`.
pub fn native_version(tag: &str) -> Option<Version> {
    tag.strip_prefix(TAG_PREFIX).and_then(|digits| parse_version(digits).ok())
}

fn parse_assets(release: &Value) -> Vec<ReleaseAsset> {
    release
        .get("assets")
        .and_then(Value::as_array)
        .map(|assets| {
            assets
                .iter()
                .filter_map(|asset| {
                    let name = asset.get("name").and_then(Value::as_str)?;
                    let url = asset.get("browser_download_url").and_then(Value::as_str)?;
                    Some(ReleaseAsset { name: name.to_owned(), url: url.to_owned() })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The CuciCode Native releases in a GitHub release listing, drafts and every other app's tags left out.
pub fn parse_releases(text: &str) -> AppResult<Vec<NativeRelease>> {
    let document: Value = serde_json::from_str(text).map_err(|error| AppError::Invalid(format!("the release listing is not JSON: {error}")))?;
    let listed = document.as_array().ok_or_else(|| AppError::Invalid("the release listing is not a list".to_owned()))?;
    Ok(listed
        .iter()
        .filter(|release| !release.get("draft").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|release| {
            let tag = release.get("tag_name").and_then(Value::as_str)?;
            let version = native_version(tag)?;
            Some(NativeRelease { tag: tag.to_owned(), version, assets: parse_assets(release) })
        })
        .collect())
}

/// The release with the highest version.
pub fn newest(releases: Vec<NativeRelease>) -> Option<NativeRelease> {
    releases.into_iter().max_by(|left, right| left.version.cmp(&right.version))
}
