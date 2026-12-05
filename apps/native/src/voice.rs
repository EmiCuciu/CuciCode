//! Push-to-talk voice input for the composer: the model of one shared recorder and the control that shows it. The speech
//! model lives where the Tauri app keeps it, so a model downloaded by either app works in the other.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use cucicode_voice::{DownloadProgress, Voice};
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, ActiveTheme, Icon, Sizable};
use gpui_kit::{div, prelude::*, px, App, Context, Entity, Global, IntoElement, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, MouseButton, Render, Window};
use tokio::sync::mpsc::unbounded_channel;

pub const APP_IDENTIFIER: &str = "ro.cucicode.desktop";
pub const MODELS_FOLDER: &str = "models";
pub const MODEL_SIZE_LABEL: &str = "148 MB";
pub const PUSH_TO_TALK_KEY: &str = "space";
const FULL_PERCENT: f32 = 100.0;
const PROGRESS_WIDTH: f32 = 90.0;
const PROGRESS_HEIGHT: f32 = 4.0;
const ERROR_MAX_WIDTH: f32 = 260.0;
const RELEASE_KEY: &str = "control";
const DOWNLOAD_HINT: &str = "Downloads the Whisper base model once. Speech is transcribed on this machine; no audio leaves it.";
const HOLD_HINT: &str = "Hold to talk (or hold Ctrl+Space). The transcript lands in the box for editing.";

/// Where the speech model is kept: the `models` folder of the Tauri app's data folder, so both apps share one download.
pub fn model_folder() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join(APP_IDENTIFIER).join(MODELS_FOLDER)
}

/// The share of the model downloaded, in whole percent, when the server told the size.
pub fn download_percent(progress: &DownloadProgress) -> Option<u8> {
    let total = progress.total.filter(|total| *total > 0)?;
    Some((progress.received.min(total) * 100 / total) as u8)
}

/// `current` followed by `transcript`, one space apart; just the transcript when the box is empty.
pub fn append_transcript(current: &str, transcript: &str) -> String {
    if current.trim().is_empty() {
        transcript.to_owned()
    } else {
        format!("{} {transcript}", current.trim_end())
    }
}

/// Whether a key press with `control` held is the push-to-talk shortcut.
pub fn is_push_to_talk(key: &str, control: bool) -> bool {
    control && key == PUSH_TO_TALK_KEY
}

/// Installs the recorder that keeps its model in [`model_folder`].
pub fn init(cx: &mut App) {
    VoiceModel::install(model_folder(), cx);
}

/// What the recorder is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoicePhase {
    NeedsModel,
    Downloading(Option<u8>),
    Ready,
    Recording,
    Transcribing,
}

/// Receives the text of a finished transcription.
pub type TranscriptSink = Rc<dyn Fn(String, &mut Window, &mut App)>;

enum DownloadMessage {
    Progress(DownloadProgress),
    Done(Result<(), String>),
}

struct SharedVoice(Entity<VoiceModel>);

impl Global for SharedVoice {}

/// The recorder shared by every chat: model download, recording and transcription.
pub struct VoiceModel {
    voice: Arc<Voice>,
    phase: VoicePhase,
    error: Option<String>,
}

impl VoiceModel {
    /// A recorder that keeps its speech model in `model_folder`.
    pub fn new(model_folder: PathBuf) -> Self {
        let voice = Arc::new(Voice::new(model_folder));
        let phase = if voice.status().model_ready { VoicePhase::Ready } else { VoicePhase::NeedsModel };
        Self { voice, phase, error: None }
    }

    /// Makes a recorder over `model_folder` the one every chat uses.
    pub fn install(model_folder: PathBuf, cx: &mut App) -> Entity<Self> {
        let model = cx.new(|_| Self::new(model_folder));
        cx.set_global(SharedVoice(model.clone()));
        model
    }

    /// The recorder every chat uses; it is made over [`model_folder`] when none was installed.
    pub fn shared(cx: &mut App) -> Entity<Self> {
        match cx.try_global::<SharedVoice>() {
            Some(shared) => shared.0.clone(),
            None => Self::install(model_folder(), cx),
        }
    }

    /// What the recorder is doing.
    pub fn phase(&self) -> VoicePhase {
        self.phase
    }

    /// The last failure, until the next try.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Where the speech model is stored.
    pub fn model_path(&self) -> PathBuf {
        self.voice.model_path()
    }

    /// Downloads the speech model in the background, showing its progress.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        if self.phase != VoicePhase::NeedsModel {
            return;
        }
        self.phase = VoicePhase::Downloading(None);
        self.error = None;
        cx.notify();
        let (sender, mut receiver) = unbounded_channel();
        let voice = Arc::clone(&self.voice);
        cx.background_spawn(async move {
            let progress = sender.clone();
            let result = voice.download_model(&|update| {
                progress.send(DownloadMessage::Progress(update)).ok();
            });
            sender.send(DownloadMessage::Done(result.map_err(|error| error.to_string()))).ok();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Some(message) = receiver.recv().await {
                let finished = matches!(message, DownloadMessage::Done(_));
                if this.update(cx, |model, cx| model.apply_download(message, cx)).is_err() || finished {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_download(&mut self, message: DownloadMessage, cx: &mut Context<Self>) {
        match message {
            DownloadMessage::Progress(progress) => self.phase = VoicePhase::Downloading(download_percent(&progress)),
            DownloadMessage::Done(Ok(())) => self.phase = VoicePhase::Ready,
            DownloadMessage::Done(Err(error)) => {
                log::warn!("downloading the speech model failed: {error}");
                self.error = Some(error);
                self.phase = VoicePhase::NeedsModel;
            }
        }
        cx.notify();
    }

    /// Starts recording from the microphone.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.phase != VoicePhase::Ready {
            return;
        }
        match self.voice.start() {
            Ok(()) => {
                self.phase = VoicePhase::Recording;
                self.error = None;
            }
            Err(error) => {
                log::warn!("starting the recording failed: {error}");
                self.error = Some(error.to_string());
            }
        }
        cx.notify();
    }

    /// Stops recording and transcribes in the background; `deliver` gets the text unless it is empty.
    pub fn stop(&mut self, deliver: TranscriptSink, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != VoicePhase::Recording {
            return;
        }
        self.phase = VoicePhase::Transcribing;
        cx.notify();
        let voice = Arc::clone(&self.voice);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { voice.stop_and_transcribe() }).await;
            this.update_in(cx, |model, window, cx| {
                model.phase = VoicePhase::Ready;
                match result {
                    Ok(text) => {
                        model.error = None;
                        if !text.is_empty() {
                            deliver(text, window, cx);
                        }
                    }
                    Err(error) => {
                        log::warn!("transcribing failed: {error}");
                        model.error = Some(error.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// The voice button of a composer: the download offer, the hold-to-talk button and its indicator.
pub struct VoiceControl {
    model: Entity<VoiceModel>,
    deliver: TranscriptSink,
}

impl VoiceControl {
    /// A control over the shared recorder that hands each transcript to `deliver`.
    pub fn new(deliver: TranscriptSink, cx: &mut Context<Self>) -> Self {
        let model = VoiceModel::shared(cx);
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self { model, deliver }
    }

    /// The recorder behind the control.
    pub fn model(&self) -> &Entity<VoiceModel> {
        &self.model
    }

    /// Starts recording when the push-to-talk shortcut goes down.
    pub fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        if !is_push_to_talk(&keystroke.key, keystroke.modifiers.control) {
            return false;
        }
        if !event.is_held {
            self.begin(cx);
        }
        true
    }

    /// Stops recording when the space or control key of the shortcut comes up.
    pub fn key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == PUSH_TO_TALK_KEY || event.keystroke.key == RELEASE_KEY {
            self.finish(window, cx);
        }
    }

    /// Stops recording when control is released.
    pub fn modifiers_changed(&mut self, event: &ModifiersChangedEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !event.modifiers.control {
            self.finish(window, cx);
        }
    }

    /// Starts recording.
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| model.start(cx));
    }

    /// Stops recording and delivers the transcript.
    pub fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let deliver = Rc::clone(&self.deliver);
        self.model.update(cx, |model, cx| model.stop(deliver, window, cx));
    }
}

impl Render for VoiceControl {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let model = self.model.read(cx);
        let status = |label: String| h_flex().gap_2().items_center().text_sm().text_color(muted).child(Spinner::new().small()).child(label);
        let control = match model.phase() {
            VoicePhase::NeedsModel => Button::new("voice-download")
                .ghost()
                .icon(Icon::new(AssetIcon::Mic))
                .label(format!("Enable voice ({MODEL_SIZE_LABEL})"))
                .tooltip(DOWNLOAD_HINT)
                .on_click(cx.listener(|control, _, _, cx| control.model.update(cx, |model, cx| model.download(cx))))
                .into_any_element(),
            VoicePhase::Downloading(percent) => {
                let label = percent.map_or_else(|| "Downloading the speech model…".to_owned(), |percent| format!("Downloading the speech model {percent}%"));
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_sm()
                    .text_color(muted)
                    .child(div().w(px(PROGRESS_WIDTH)).h(px(PROGRESS_HEIGHT)).child(Progress::new("voice-download-progress").value(f32::from(percent.unwrap_or(0)).min(FULL_PERCENT))))
                    .child(label)
                    .into_any_element()
            }
            VoicePhase::Transcribing => status("Transcribing…".to_owned()).into_any_element(),
            VoicePhase::Ready | VoicePhase::Recording => {
                let recording = model.phase() == VoicePhase::Recording;
                let mut button = Button::new("voice-talk").icon(Icon::new(AssetIcon::Mic)).tooltip(HOLD_HINT);
                button = if recording { button.danger().label("Listening…") } else { button.ghost() };
                div()
                    .id("voice-hold")
                    .on_mouse_down(MouseButton::Left, cx.listener(|control, _, _, cx| control.begin(cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|control, _, window, cx| control.finish(window, cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|control, _, window, cx| control.finish(window, cx)))
                    .child(button)
                    .into_any_element()
            }
        };
        let error = model.error().map(|message| div().max_w(px(ERROR_MAX_WIDTH)).truncate().text_xs().text_color(danger).child(message.to_owned()));
        h_flex().gap_2().items_center().child(control).children(error)
    }
}
