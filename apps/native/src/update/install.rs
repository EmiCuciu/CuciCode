//! Staging a verified installer and running it. Nothing is written to disk and nothing runs before the signature
//! has been checked.

use std::fs;
use std::path::{Path, PathBuf};

use cucicode_core::error::AppResult;

use super::config::{INSTALL_FOLDER_NAME, LOCAL_APP_DATA_VARIABLE, STAGING_FOLDER};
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

/// The folder staged installers go to: under the user's local application data, beside the install, because
/// antivirus tools treat a program started from the temporary folder as suspect. The temporary folder is the fallback
/// when the variable is not set.
pub fn staging_folder() -> PathBuf {
    std::env::var_os(LOCAL_APP_DATA_VARIABLE).map_or_else(std::env::temp_dir, PathBuf::from).join(STAGING_FOLDER)
}

/// The install folder an update is told to use: a folder of its own under the user's local application data, so an
/// install that a previous version placed elsewhere moves there. `None` when the variable is not set.
pub fn install_folder() -> Option<PathBuf> {
    std::env::var_os(LOCAL_APP_DATA_VARIABLE).map(|root| PathBuf::from(root).join(INSTALL_FOLDER_NAME))
}

/// Starts a staged installer in its passive mode with a relaunch of the app, into [`install_folder`]; the caller quits
/// right after. When Windows or an antivirus refuses to start it, the error is returned and nothing else is tried.
#[cfg(windows)]
pub fn run_installer(path: &Path) -> AppResult<()> {
    use std::os::windows::process::CommandExt;

    use super::config::{INSTALLER_ARGUMENTS, INSTALL_FOLDER_ARGUMENT};

    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let mut command = std::process::Command::new(path);
    command.args(INSTALLER_ARGUMENTS).creation_flags(DETACHED_PROCESS);
    if let Some(folder) = install_folder() {
        command.raw_arg(format!("{INSTALL_FOLDER_ARGUMENT}{}", folder.display()));
    }
    command.spawn()?;
    Ok(())
}

/// Starts a staged installer; only Windows has one.
#[cfg(not(windows))]
pub fn run_installer(_: &Path) -> AppResult<()> {
    Err(cucicode_core::error::AppError::Invalid("installing an update is only supported on Windows".to_owned()))
}
