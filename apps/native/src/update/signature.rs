//! Minisign verification of a downloaded installer against the trusted public key. Key and signature are in the base64
//! form the Tauri tooling stores, so the same signer serves both apps.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use cucicode_core::error::{AppError, AppResult};
use minisign_verify::{PublicKey, Signature};

fn decode_text(label: &str, encoded: &str) -> AppResult<String> {
    let bytes = STANDARD.decode(encoded.trim()).map_err(|error| AppError::Invalid(format!("the {label} is not base64: {error}")))?;
    String::from_utf8(bytes).map_err(|_| AppError::Invalid(format!("the {label} is not text")))
}

/// Checks that `signature` (base64 of a minisign signature file) is a valid signature of `data` by `public_key` (base64 of
/// a minisign public key file). Anything but a valid signature is an error.
pub fn verify(public_key: &str, signature: &str, data: &[u8]) -> AppResult<()> {
    let key = PublicKey::decode(&decode_text("public key", public_key)?).map_err(|error| AppError::Invalid(format!("the public key is not valid: {error}")))?;
    let signature = Signature::decode(&decode_text("signature", signature)?).map_err(|error| AppError::Invalid(format!("the signature is not valid: {error}")))?;
    key.verify(data, &signature, true).map_err(|error| AppError::Invalid(format!("the signature does not match the download: {error}")))
}
