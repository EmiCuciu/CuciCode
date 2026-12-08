//! Where CuciCode Native looks for updates and which key it trusts. Every update setting lives here.

use cucicode_core::error::{AppError, AppResult};
use serde_json::Value;

/// The GitHub API listing of the repository's releases, newest first; the Tauri app's releases are in it too, which is
/// why [`TAG_PREFIX`] filters them out.
pub const RELEASES_URL: &str = "https://api.github.com/repos/EmiCuciu/CuciCode/releases?per_page=30";

/// The tag prefix of CuciCode Native releases; the Tauri app's tags start with a plain `v`.
pub const TAG_PREFIX: &str = "native-v";

/// The release asset that describes the newest installer.
pub const MANIFEST_ASSET: &str = "latest-native.json";

/// The manifest format the installer is published in.
pub const INSTALLER_FORMAT: &str = "nsis";

/// The `User-Agent` the GitHub API requires.
pub const USER_AGENT: &str = "CuciCode-Native-Updater";

/// The `Accept` header of the GitHub API.
pub const ACCEPT_JSON: &str = "application/vnd.github+json";

/// How long a request may take before the check or the download fails, in seconds.
pub const REQUEST_TIMEOUT_SECONDS: u64 = 600;

/// The largest release listing or manifest that is read, in bytes.
pub const TEXT_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// The largest installer that is downloaded, in bytes.
pub const INSTALLER_MAX_BYTES: u64 = 512 * 1024 * 1024;

/// The size of one read while an installer downloads, in bytes.
pub const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;

/// The environment variable that turns the check at startup off.
pub const SKIP_STARTUP_CHECK_VARIABLE: &str = "CUCICODE_NATIVE_NO_UPDATE_CHECK";

/// The folder under the system's temporary folder that holds a verified installer until it runs.
pub const STAGING_FOLDER: &str = "cucicode-native-update";

/// The arguments the installer runs with: a passive progress window, then the app starts again.
pub const INSTALLER_ARGUMENTS: [&str; 2] = ["/P", "/R"];

/// The installer argument that sets the install folder; NSIS reads it only as the last argument, without quotes.
pub const INSTALL_FOLDER_ARGUMENT: &str = "/D=";

/// The folder under the user's local application data that CuciCode Native installs into.
pub const INSTALL_FOLDER_NAME: &str = "CuciCode Native";

/// The environment variable that names the user's local application data folder.
pub const LOCAL_APP_DATA_VARIABLE: &str = "LOCALAPPDATA";

/// The page with every release, offered when an update cannot install, so it can be downloaded by hand.
pub const RELEASES_PAGE: &str = "https://github.com/EmiCuciu/CuciCode/releases";

/// The Tauri app's configuration. Native trusts the key that file names for updates, so the key lives in one place and a
/// release signed for one app verifies in the other.
pub const TAURI_CONFIG: &str = include_str!("../../../desktop/src-tauri/tauri.conf.json");

const PUBKEY_PATH: [&str; 3] = ["plugins", "updater", "pubkey"];

/// The updater public key (the base64 text minisign tooling prints) found in the Tauri configuration text `config`.
pub fn public_key_from(config: &str) -> AppResult<String> {
    let document: Value = serde_json::from_str(config).map_err(|error| AppError::Invalid(format!("the updater configuration is not JSON: {error}")))?;
    PUBKEY_PATH
        .iter()
        .try_fold(&document, |node, key| node.get(key))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| AppError::Invalid("the updater configuration has no public key".to_owned()))
}

/// The public key every update is verified against.
pub fn public_key() -> AppResult<String> {
    public_key_from(TAURI_CONFIG)
}

/// The key of this machine's entry in a manifest's `platforms`: operating system and architecture, like `windows-x86_64`.
pub fn platform_key() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}
