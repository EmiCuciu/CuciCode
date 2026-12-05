use cucicode_native::voice::{append_transcript, download_percent, is_push_to_talk, model_folder, VoiceModel, VoicePhase, APP_IDENTIFIER, MODELS_FOLDER};
use cucicode_voice::DownloadProgress;
use gpui_kit::TestAppContext;

#[test]
fn the_model_folder_is_the_one_the_tauri_app_uses() {
    let folder = model_folder();
    assert!(folder.ends_with(std::path::Path::new(APP_IDENTIFIER).join(MODELS_FOLDER)));
}

#[test]
fn download_progress_becomes_whole_percent() {
    assert_eq!(download_percent(&DownloadProgress { received: 50, total: Some(200) }), Some(25));
    assert_eq!(download_percent(&DownloadProgress { received: 300, total: Some(200) }), Some(100));
    assert_eq!(download_percent(&DownloadProgress { received: 10, total: None }), None);
    assert_eq!(download_percent(&DownloadProgress { received: 10, total: Some(0) }), None);
}

#[test]
fn a_transcript_joins_the_message_with_one_space() {
    assert_eq!(append_transcript("", "hello"), "hello");
    assert_eq!(append_transcript("  \n", "hello"), "hello");
    assert_eq!(append_transcript("fix this ", "and that"), "fix this and that");
}

#[test]
fn only_control_space_is_push_to_talk() {
    assert!(is_push_to_talk("space", true));
    assert!(!is_push_to_talk("space", false));
    assert!(!is_push_to_talk("a", true));
}

#[gpui_kit::test]
fn without_a_model_the_recorder_offers_the_download_and_will_not_record(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("cucicode-native-voice-{}", std::process::id()));
    let model = cx.update(|cx| VoiceModel::install(folder.clone(), cx));
    cx.update(|cx| model.update(cx, |model, cx| model.start(cx)));
    cx.read(|cx| {
        assert_eq!(model.read(cx).phase(), VoicePhase::NeedsModel);
        assert!(model.read(cx).model_path().starts_with(&folder));
    });
}

#[gpui_kit::test]
fn a_stored_model_makes_the_recorder_ready(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("cucicode-native-voice-ready-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(cucicode_voice::MODEL_FILE), b"model").unwrap();
    let model = cx.update(|cx| VoiceModel::install(folder.clone(), cx));
    cx.read(|cx| assert_eq!(model.read(cx).phase(), VoicePhase::Ready));
    std::fs::remove_dir_all(&folder).ok();
}
