use std::cell::RefCell;
use std::error::Error;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread::JoinHandle;

use cucicode_voice::{DownloadProgress, Voice, MODEL_FILE, MODEL_URL};

type TestResult = Result<(), Box<dyn Error>>;

fn model_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cucicode-voice-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn serve(body: Vec<u8>, advertised_length: usize) -> Result<(String, JoinHandle<()>), Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/model.bin", listener.local_addr()?);
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {advertised_length}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    Ok((url, handle))
}

#[test]
fn stores_the_model_under_the_configured_folder() {
    let dir = model_dir("path");
    let voice = Voice::new(dir.clone());
    assert_eq!(voice.model_path(), dir.join(MODEL_FILE));
    let status = voice.status();
    assert!(!status.model_ready);
    assert!(!status.recording);
    assert_eq!(status.model_path, dir.join(MODEL_FILE).display().to_string());
}

#[test]
fn downloads_the_model_from_the_huggingface_whisper_repository() {
    assert!(MODEL_URL.starts_with("https://huggingface.co/ggerganov/whisper.cpp/"));
    assert!(MODEL_URL.ends_with(MODEL_FILE));
}

#[test]
fn downloads_a_model_and_reports_the_final_progress() -> TestResult {
    let dir = model_dir("download");
    let voice = Voice::new(dir.clone());
    let body = vec![7u8; 4096];
    let (url, server) = serve(body.clone(), body.len())?;
    let progress = RefCell::new(Vec::new());
    voice.download_model_from(&url, &|update| progress.borrow_mut().push(update))?;
    let _ = server.join();
    assert_eq!(std::fs::read(dir.join(MODEL_FILE))?, body);
    assert!(!dir.join("ggml-base.bin.part").exists());
    assert_eq!(progress.borrow().last(), Some(&DownloadProgress { received: 4096, total: Some(4096) }));
    assert!(voice.status().model_ready);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn keeps_an_existing_model_without_downloading() -> TestResult {
    let dir = model_dir("existing");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(MODEL_FILE), b"model")?;
    let voice = Voice::new(dir.clone());
    voice.download_model_from("http://127.0.0.1:1/unreachable", &|_| {})?;
    assert_eq!(std::fs::read(dir.join(MODEL_FILE))?, b"model");
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn rejects_a_download_that_ends_early_and_leaves_no_model() -> TestResult {
    let dir = model_dir("short");
    let voice = Voice::new(dir.clone());
    let (url, server) = serve(vec![1u8; 100], 4096)?;
    assert!(voice.download_model_from(&url, &|_| {}).is_err());
    let _ = server.join();
    assert!(!voice.status().model_ready);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn refuses_to_record_before_the_model_is_downloaded() -> TestResult {
    let voice = Voice::new(model_dir("record"));
    assert!(voice.start().is_err());
    assert_eq!(voice.stop_and_transcribe()?, "");
    Ok(())
}
