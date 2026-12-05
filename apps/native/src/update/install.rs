//! Staging a verified installer and running it. Nothing is written to disk and nothing runs before the signature
//! has been checked.

use std::fs;
use std::path::{Path, PathBuf};

use cucicode_core::error::AppResult;

use super::config::STAGING_FOLDER;
use super::plan::AvailableUpdate;
use super::signature;

/// The name an installer of `update` is staged under.
pub fn installer_file_name(update: &AvailableUpdate) -> String {
    format!("CuciCode-Native-{}-setup.exe", update.version)
}

/// Verifies `bytes` against `signature` and `public_key`, then writes them to `folder` and returns the file's path.
/// A download that does not verify is dropped and nothing is written.
pub fn stage_verified(update: &AvailableUpdate, bytes: &[u8], public_key: &str, folder: &Path) -> AppResult<PathBuf> {
    signature::verify(public_key, &update.signature, bytes)?;
    fs::create_dir_all(folder)?;
    let path = folder.join(installer_file_name(update));
    fs::write(&path, bytes)?;
    Ok(path)
}

/// The folder staged installers go to.
pub fn staging_folder() -> PathBuf {
    std::env::temp_dir().join(STAGING_FOLDER)
}

/// Starts a staged installer in its passive mode with a relaunch of the app; the caller quits right after.
#[cfg(windows)]
pub fn run_installer(path: &Path) -> AppResult<()> {
    use std::os::windows::process::CommandExt;

    use super::config::INSTALLER_ARGUMENTS;

    const DETACHED_PROCESS: u32 = 0x0000_0008;
    std::process::Command::new(path).args(INSTALLER_ARGUMENTS).creation_flags(DETACHED_PROCESS).spawn()?;
    Ok(())
}

/// Starts a staged installer; only Windows has one.
#[cfg(not(windows))]
pub fn run_installer(_: &Path) -> AppResult<()> {
    Err(cucicode_core::error::AppError::Invalid("installing an update is only supported on Windows".to_owned()))
}
