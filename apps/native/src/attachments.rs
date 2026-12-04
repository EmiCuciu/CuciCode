//! Files attached to a message: what the composer holds before sending, and the shape `chat.send` takes.

use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};

use crate::format::format_size;

/// The largest file that can be attached.
pub const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
/// How many files one message can carry.
pub const MAX_ATTACHMENTS: usize = 10;
const TEXT_MEDIA_TYPE: &str = "text/plain";
const PDF_MEDIA_TYPE: &str = "application/pdf";
const PASTED_IMAGE_PREFIX: &str = "pasted-image";
const MEDIA_TYPES: [(&str, &str); 6] = [("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp"), ("pdf", PDF_MEDIA_TYPE)];
const IMAGE_MEDIA_PREFIX: &str = "image/";

/// A file waiting in the composer or in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingAttachment {
    pub name: String,
    pub media_type: String,
    pub data_base64: String,
    pub size: usize,
}

impl PendingAttachment {
    /// An attachment over raw bytes.
    pub fn from_bytes(name: impl Into<String>, media_type: impl Into<String>, bytes: &[u8]) -> Self {
        Self { name: name.into(), media_type: media_type.into(), data_base64: STANDARD.encode(bytes), size: bytes.len() }
    }

    /// A pasted image; `number` keeps the names of several pastes apart.
    pub fn pasted_image(number: usize, media_type: &str, bytes: &[u8]) -> Result<Self, String> {
        let extension = MEDIA_TYPES.iter().find(|(_, known)| *known == media_type && known.starts_with(IMAGE_MEDIA_PREFIX)).map(|(extension, _)| *extension);
        let Some(extension) = extension else {
            return Err(format!("{media_type} images cannot be attached"));
        };
        check_size(bytes.len() as u64, PASTED_IMAGE_PREFIX)?;
        Ok(Self::from_bytes(format!("{PASTED_IMAGE_PREFIX}-{number}.{extension}"), media_type, bytes))
    }

    /// Reads a file from disk: pictures and PDFs as they are, anything else when it is text.
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
        let metadata = std::fs::metadata(path).map_err(|error| format!("{name}: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("{name} is not a file"));
        }
        check_size(metadata.len(), &name)?;
        let bytes = std::fs::read(path).map_err(|error| format!("{name}: {error}"))?;
        let media_type = match media_type_for(path) {
            Some(media_type) => media_type,
            None if is_text(&bytes) => TEXT_MEDIA_TYPE,
            None => return Err(format!("{name} is neither text, a picture nor a PDF")),
        };
        Ok(Self::from_bytes(name, media_type, &bytes))
    }

    /// Whether the file is a picture.
    pub fn is_image(&self) -> bool {
        self.media_type.starts_with(IMAGE_MEDIA_PREFIX)
    }

    /// The attachment as the engine's `Attachment` takes it.
    pub fn to_params(&self) -> Value {
        json!({ "name": self.name, "mediaType": self.media_type, "dataBase64": self.data_base64 })
    }

    /// The name and size shown on its chip.
    pub fn label(&self) -> String {
        format!("{} · {}", self.name, format_size(self.size as u64))
    }
}

fn check_size(size: u64, name: &str) -> Result<(), String> {
    if size > MAX_ATTACHMENT_BYTES {
        Err(format!("{name} is {} and the limit is {}", format_size(size), format_size(MAX_ATTACHMENT_BYTES)))
    } else {
        Ok(())
    }
}

/// The media type of a picture or PDF by its extension; other files are checked for text instead.
pub fn media_type_for(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    MEDIA_TYPES.iter().find(|(known, _)| *known == extension).map(|(_, media_type)| *media_type)
}

/// Whether the bytes are text a model can read: valid UTF-8 without NUL bytes.
pub fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

/// The `chat.send` parameters of one message.
pub fn send_params(chat_id: &str, text: &str, attachments: &[PendingAttachment]) -> Value {
    let mut params = json!({ "chatId": chat_id, "text": text });
    if let Some(object) = params.as_object_mut() {
        if !attachments.is_empty() {
            object.insert("attachments".into(), Value::Array(attachments.iter().map(PendingAttachment::to_params).collect()));
        }
    }
    params
}
