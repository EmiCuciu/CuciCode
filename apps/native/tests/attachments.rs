use std::path::PathBuf;

use cucicode_native::attachments::{is_text, media_type_for, send_params, PendingAttachment, MAX_ATTACHMENT_BYTES};
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("cucicode-native-attachments-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder.join(name)
}

#[test]
fn a_text_file_becomes_a_plain_text_attachment() {
    let path = scratch("notes.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();
    let attachment = PendingAttachment::from_path(&path).unwrap();
    assert_eq!(attachment.name, "notes.rs");
    assert_eq!(attachment.media_type, "text/plain");
    assert_eq!(attachment.size, 13);
    assert!(!attachment.is_image());
    assert_eq!(attachment.to_params(), json!({ "name": "notes.rs", "mediaType": "text/plain", "dataBase64": "Zm4gbWFpbigpIHt9Cg==" }));
}

#[test]
fn pictures_and_pdfs_are_known_by_extension_and_binary_files_are_refused() {
    assert_eq!(media_type_for(&PathBuf::from("shot.PNG")), Some("image/png"));
    assert_eq!(media_type_for(&PathBuf::from("photo.jpeg")), Some("image/jpeg"));
    assert_eq!(media_type_for(&PathBuf::from("paper.pdf")), Some("application/pdf"));
    assert_eq!(media_type_for(&PathBuf::from("main.rs")), None);
    let picture = scratch("shot.png");
    std::fs::write(&picture, [0x89, b'P', b'N', b'G']).unwrap();
    assert!(PendingAttachment::from_path(&picture).unwrap().is_image());
    let binary = scratch("blob.bin");
    std::fs::write(&binary, [0, 159, 146, 150]).unwrap();
    assert!(PendingAttachment::from_path(&binary).unwrap_err().contains("neither text"));
    assert!(!is_text(&[0xff, 0xfe]));
    assert!(is_text("Bună ziua".as_bytes()));
}

#[test]
fn a_file_over_the_limit_or_a_folder_is_refused() {
    let big = scratch("big.txt");
    std::fs::write(&big, vec![b'a'; MAX_ATTACHMENT_BYTES as usize + 1]).unwrap();
    assert!(PendingAttachment::from_path(&big).unwrap_err().contains("limit"));
    assert!(PendingAttachment::from_path(&std::env::temp_dir()).unwrap_err().contains("not a file"));
    assert!(PendingAttachment::from_path(&scratch("missing.txt")).is_err());
}

#[test]
fn a_pasted_picture_is_named_by_its_number_and_other_formats_are_refused() {
    let pasted = PendingAttachment::pasted_image(2, "image/png", b"png").unwrap();
    assert_eq!(pasted.name, "pasted-image-2.png");
    assert!(pasted.is_image());
    assert!(PendingAttachment::pasted_image(1, "image/bmp", b"bmp").is_err());
}

#[test]
fn the_send_parameters_carry_attachments_in_the_engine_format() {
    let attachment = PendingAttachment::from_bytes("a.txt", "text/plain", b"hi");
    assert_eq!(send_params("chat-1", "look", &[]), json!({ "chatId": "chat-1", "text": "look" }));
    assert_eq!(send_params("chat-1", "look", &[attachment]), json!({ "chatId": "chat-1", "text": "look", "attachments": [{ "name": "a.txt", "mediaType": "text/plain", "dataBase64": "aGk=" }] }));
}
