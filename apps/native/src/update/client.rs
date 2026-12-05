//! The blocking network side of an update: reading the release listing and the manifest, and downloading the installer.
//! Call it off the UI thread.

use std::io::Read;
use std::time::Duration;

use cucicode_core::error::{AppError, AppResult};
use semver::Version;
use ureq::Agent;

use super::config::{platform_key, ACCEPT_JSON, DOWNLOAD_CHUNK_BYTES, INSTALLER_MAX_BYTES, MANIFEST_ASSET, RELEASES_URL, REQUEST_TIMEOUT_SECONDS, TEXT_MAX_BYTES, USER_AGENT};
use super::manifest::parse_manifest;
use super::plan::{plan_update, AvailableUpdate};
use super::releases::{newest, parse_releases};

fn agent() -> Agent {
    Agent::config_builder().timeout_global(Some(Duration::from_secs(REQUEST_TIMEOUT_SECONDS))).build().into()
}

fn network_error(doing: &str, error: impl std::fmt::Display) -> AppError {
    AppError::Invalid(format!("{doing}: {error}"))
}

fn fetch_text(agent: &Agent, url: &str, doing: &str) -> AppResult<String> {
    let mut response = agent.get(url).header("User-Agent", USER_AGENT).header("Accept", ACCEPT_JSON).call().map_err(|error| network_error(doing, error))?;
    response.body_mut().with_config().limit(TEXT_MAX_BYTES).read_to_string().map_err(|error| network_error(doing, error))
}

/// Looks for an update newer than `current`: the newest `native-v*` release's manifest is read and compared.
pub fn check(current: &Version) -> AppResult<Option<AvailableUpdate>> {
    let agent = agent();
    let listing = fetch_text(&agent, RELEASES_URL, "listing the releases")?;
    let Some(release) = newest(parse_releases(&listing)?) else {
        return Ok(None);
    };
    let manifest_url = release.manifest_url().ok_or_else(|| AppError::Invalid(format!("release {} has no {MANIFEST_ASSET}", release.tag)))?;
    let manifest = parse_manifest(&fetch_text(&agent, manifest_url, "reading the update manifest")?)?;
    plan_update(current, &manifest, &platform_key())
}

/// Downloads the installer of `update` into memory, calling `on_progress` with the bytes received and the total when known.
pub fn download(update: &AvailableUpdate, on_progress: &dyn Fn(u64, Option<u64>)) -> AppResult<Vec<u8>> {
    let mut response = agent().get(&update.url).header("User-Agent", USER_AGENT).call().map_err(|error| network_error("downloading the installer", error))?;
    let total = response.body().content_length();
    let mut reader = response.body_mut().with_config().limit(INSTALLER_MAX_BYTES).reader();
    let mut bytes = Vec::with_capacity(usize::try_from(total.unwrap_or(0)).unwrap_or(0));
    let mut chunk = vec![0u8; DOWNLOAD_CHUNK_BYTES];
    loop {
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
        on_progress(bytes.len() as u64, total);
    }
    Ok(bytes)
}
