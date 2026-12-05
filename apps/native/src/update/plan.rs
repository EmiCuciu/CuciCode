//! Deciding from a manifest whether this machine has an update to install.

use cucicode_core::error::{AppError, AppResult};
use semver::Version;

use super::config::INSTALLER_FORMAT;
use super::manifest::{is_newer, UpdateManifest};

/// An update that can be downloaded and installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: Version,
    pub notes: Option<String>,
    pub url: String,
    pub signature: String,
}

/// The update `manifest` offers to a machine running `current` on `platform`; `None` when it is not newer. A newer
/// version without an installer for the platform, or in a format the installer cannot run, is an error.
pub fn plan_update(current: &Version, manifest: &UpdateManifest, platform: &str) -> AppResult<Option<AvailableUpdate>> {
    if !is_newer(current, &manifest.version) {
        return Ok(None);
    }
    let entry = manifest.entry_for(platform).ok_or_else(|| AppError::Invalid(format!("version {} has no installer for {platform}", manifest.version)))?;
    if entry.format != INSTALLER_FORMAT {
        return Err(AppError::Invalid(format!("version {} is packed as {}, not {INSTALLER_FORMAT}", manifest.version, entry.format)));
    }
    Ok(Some(AvailableUpdate { version: manifest.version.clone(), notes: manifest.notes.clone(), url: entry.url.clone(), signature: entry.signature.clone() }))
}
