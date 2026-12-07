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
/// A download that does not verify is dropped and nothing is written. Installers staged before are removed first; when
/// one of them is still open, such as an installer that is running, the new one is written under a name of its own.
pub fn stage_verified(update: &AvailableUpdate, bytes: &[u8], public_key: &str, folder: &Path) -> AppResult<PathBuf> {
    signature::verify(public_key, &update.signature, bytes)?;
    fs::create_dir_all(folder)?;
    remove_staged(folder);
    let path = folder.join(installer_file_name(update));
    match fs::write(&path, bytes) {
        Ok(()) => Ok(path),
        Err(error) => {
            log::warn!("cannot write {}: {error}; staging the installer under a fresh name", path.display());
            let fresh = folder.join(fresh_installer_name(update));
            fs::write(&fresh, bytes)?;
            Ok(fresh)
        }
    }
}

fn fresh_installer_name(update: &AvailableUpdate) -> String {
    format!("CuciCode-Native-{}-setup-{}.exe", update.version, std::process::id())
}

fn remove_staged(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if let Err(error) = fs::remove_file(entry.path()) {
            log::debug!("keeping {}: {error}", entry.path().display());
        }
    }
}

/// The folder staged installers go to.
pub fn staging_folder() -> PathBuf {
    std::env::temp_dir().join(STAGING_FOLDER)
}

/// Starts a staged installer in its passive mode with a relaunch of the app; the caller quits right after. When Windows
/// refuses to start it directly, the shell starts it instead, which also asks for elevation when the installer needs it.
#[cfg(windows)]
pub fn run_installer(path: &Path) -> AppResult<()> {
    use std::os::windows::process::CommandExt;

    use super::config::{INSTALLER_ARGUMENTS, SHELL, SHELL_START};

    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    match std::process::Command::new(path).args(INSTALLER_ARGUMENTS).creation_flags(DETACHED_PROCESS).spawn() {
        Ok(_) => Ok(()),
        Err(error) => {
            log::warn!("starting {} failed: {error}; starting it through the shell", path.display());
            std::process::Command::new(SHELL).args(SHELL_START).arg(path).args(INSTALLER_ARGUMENTS).creation_flags(CREATE_NO_WINDOW).spawn()?;
            Ok(())
        }
    }
}

/// Starts a staged installer; only Windows has one.
#[cfg(not(windows))]
pub fn run_installer(_: &Path) -> AppResult<()> {
    Err(cucicode_core::error::AppError::Invalid("installing an update is only supported on Windows".to_owned()))
}
