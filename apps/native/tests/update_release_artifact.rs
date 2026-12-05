use std::fs;
use std::path::PathBuf;

use cucicode_native::update::config::public_key;
use cucicode_native::update::signature::verify;

const ARTIFACT_VARIABLE: &str = "NATIVE_UPDATE_ARTIFACT";

#[test]
#[ignore = "the release workflow runs it on the signed installer"]
fn the_release_installer_verifies_against_the_key_the_app_trusts() {
    let installer = PathBuf::from(std::env::var(ARTIFACT_VARIABLE).unwrap());
    let signature_path = PathBuf::from(format!("{}.sig", installer.display()));
    let signature = fs::read_to_string(signature_path).unwrap();
    verify(&public_key().unwrap(), signature.trim(), &fs::read(&installer).unwrap()).unwrap();
}
