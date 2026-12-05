//! The chat screen: header with model, permission mode, context and cost, the virtualized transcript, and the composer.
//! One [`ChatView`] belongs to one chat id and keeps that chat's [`Transcript`]; the app routes engine events to it.
//! The composer holds attachments and a queue of messages typed while Claude works, and completes `/` and `@`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cucicode_agent::events::TimelineEvent;
use cucicode_core::project_files;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, IndentInline, InputEvent, MoveDown, MoveUp, Position, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, IndexPath, Sizable, StyledExt, WindowExt};
use gpui_kit::{
    div, prelude::*, px, AnyElement, ClipboardEntry, ClipboardItem, Context, Entity, ExternalPaths, IntoElement, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, PathPromptOptions, Render,
    SharedString, Window,
};
use serde_json::{json, Value};

use crate::attachments::{send_params, PendingAttachment, MAX_ATTACHMENTS};
use crate::autocomplete::{caret_position, command_items, file_items, insert_mention, mention_query, merge_entries, slash_query, step, CommandEntry, MentionQuery, MenuItem};
use crate::bridge::Bridge;
use crate::format::{format_cost, format_share, shorten};
use crate::info::{parse_commands, parse_context, parse_history, parse_models, pick_model, ModelChoice};
use crate::pipelines::dock::RunDock;
use crate::question::{self, Question};
use crate::queue::{MessageQueue, QueuedMessage};
use crate::rows::render_row;
use crate::timeline::{Row, RunState, Transcript};
use crate::transcript::outgoing;
use crate::voice::{append_transcript, TranscriptSink, VoiceControl};

const MESSAGE_PLACEHOLDER: &str = "Message Claude";
const MODEL_PLACEHOLDER: &str = "Model";
const MIN_COMPOSER_ROWS: usize = 1;
const MAX_COMPOSER_ROWS: usize = 8;
const HEADER_SELECT_WIDTH: f32 = 150.0;
const MODE_SELECT_WIDTH: f32 = 170.0;
const MENU_WIDTH: f32 = 240.0;
const METER_WIDTH: f32 = 64.0;
const METER_HEIGHT: f32 = 4.0;
const CONTENT_WIDTH: f32 = 860.0;
const COMPLETION_MAX_HEIGHT: f32 = 288.0;
const QUEUE_MAX_HEIGHT: f32 = 140.0;
const FULL_PERCENT: f64 = 100.0;
const TAB_TITLE_CHARS: usize = 28;
const NEW_CHAT_TITLE: &str = "New chat";
const DEFAULT_PERMISSION_MODE: &str = "default";
const WORKING_LABEL: &str = "Working…";
const STARTING_LABEL: &str = "Starting Claude Code…";
const WAITING_LABEL: &str = "Waiting for you";
const LISTING_FILES_LABEL: &str = "Listing the project files…";
const NO_FILE_LABEL: &str = "No file matches.";
const QUEUE_FULL_MESSAGE: &str = "Too many messages are waiting; remove one first";
const ATTACHMENT_LIMIT_MESSAGE: &str = "A message takes at most 10 files";

/// The permission modes the picker offers, as the engine names them and as the person reads them.
pub const PERMISSION_MODES: [(&str, &str); 4] = [("default", "Ask before acting"), ("acceptEdits", "Accept edits"), ("plan", "Plan only"), ("bypassPermissions", "Bypass permissions")];

/// One entry of a picker.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub value: String,
    pub title: SharedString,
}

impl SelectItem for Choice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &String {
        &self.value
    }
}

/// Where the chat stands with the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Closed,
    Opening,
    Open,
    Failed,
}

/// What a completion menu completes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    Commands,
    Files,
}

/// The completion menu over the composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionMenu {
    pub kind: MenuKind,
    pub items: Vec<MenuItem>,
    pub active: usize,
    mention: Option<MentionQuery>,
}

/// The chat screen of one project.
pub struct ChatView {
    chat_id: String,
    cwd: String,
    name: SharedString,
    title: Option<String>,
    bridge: Rc<Bridge>,
    pub(crate) transcript: Transcript,
    scroller: Entity<MessageScrollerState>,
    input: Entity<TextareaState>,
    model_select: Entity<SelectState<Vec<Choice>>>,
    mode_select: Entity<SelectState<Vec<Choice>>>,
    models: Vec<ModelChoice>,
    requested_model: Option<String>,
    permission_mode: String,
    link: Link,
    open_generation: u64,
    queue: MessageQueue,
    in_flight: bool,
    draft_attachments: Vec<PendingAttachment>,
    pasted_images: usize,
    reported_commands: Vec<CommandEntry>,
    project_files: Option<Vec<String>>,
    files_loading: bool,
    menu: Option<CompletionMenu>,
    voice: Entity<VoiceControl>,
    had_draft: bool,
    dock: Option<Entity<RunDock>>,
    pub(crate) expanded: HashSet<usize>,
    pub(crate) chosen: HashMap<String, Vec<Vec<String>>>,
}

fn permission_choices() -> Vec<Choice> {
    PERMISSION_MODES.iter().map(|(value, title)| Choice { value: (*value).to_owned(), title: (*title).into() }).collect()
}

impl ChatView {
    /// A chat screen for `chat_id` in the folder `cwd`; nothing is started until [`ChatView::prewarm`].
    pub fn new(chat_id: String, cwd: String, name: String, bridge: Rc<Bridge>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(MIN_COMPOSER_ROWS, MAX_COMPOSER_ROWS).submit_on_enter(true).placeholder(MESSAGE_PLACEHOLDER));
        cx.subscribe_in(&input, window, |view: &mut Self, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => view.send(window, cx),
            InputEvent::Change => view.refresh_menu(window, cx),
            _ => {}
        })
        .detach();
        let model_select = cx.new(|cx| SelectState::new(Vec::<Choice>::new(), None, window, cx));
        cx.subscribe_in(&model_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.change_model(value.clone(), window, cx);
            }
        })
        .detach();
        let mode_select = cx.new(|cx| SelectState::new(permission_choices(), Some(IndexPath::new(0)), window, cx));
        cx.subscribe_in(&mode_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.change_permission_mode(value.clone(), window, cx);
            }
        })
        .detach();
        let chat = cx.entity().downgrade();
        let deliver: TranscriptSink = Rc::new(move |text, window, cx| {
            chat.update(cx, |view, cx| view.insert_transcript(&text, window, cx)).ok();
        });
        let voice = cx.new(|cx| VoiceControl::new(deliver, cx));
        Self {
            chat_id,
            cwd,
            name: name.into(),
            title: None,
            bridge,
            transcript: Transcript::default(),
            scroller,
            input,
            model_select,
            mode_select,
            models: Vec::new(),
            requested_model: None,
            permission_mode: DEFAULT_PERMISSION_MODE.to_owned(),
            link: Link::Closed,
            open_generation: 0,
            queue: MessageQueue::default(),
            in_flight: false,
            draft_attachments: Vec::new(),
            pasted_images: 0,
            reported_commands: Vec::new(),
            project_files: None,
            files_loading: false,
            menu: None,
            voice,
            had_draft: false,
            dock: None,
            expanded: HashSet::new(),
            chosen: HashMap::new(),
        }
    }

    /// The conversation shown.
    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    /// The transcript's scroll state.
    pub fn scroller(&self) -> &Entity<MessageScrollerState> {
        &self.scroller
    }

    /// The message box.
    pub fn input(&self) -> &Entity<TextareaState> {
        &self.input
    }

    /// Whether the thinking or tool row at `index` is open.
    pub fn is_expanded(&self, index: usize) -> bool {
        self.expanded.contains(&index)
    }

    /// Puts the cursor in the message box.
    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The chat id the engine knows this chat by.
    pub fn chat_id(&self) -> &str {
        &self.chat_id
    }

    /// The project folder this chat works in.
    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    /// Whether the engine has the chat open.
    pub fn link(&self) -> Link {
        self.link
    }

    /// The models the engine offered.
    pub fn models(&self) -> &[ModelChoice] {
        &self.models
    }

    /// The permission mode in force.
    pub fn permission_mode(&self) -> &str {
        &self.permission_mode
    }

    /// The messages waiting for the turn to end.
    pub fn queue(&self) -> &MessageQueue {
        &self.queue
    }

    /// The files attached to the message being written.
    pub fn draft_attachments(&self) -> &[PendingAttachment] {
        &self.draft_attachments
    }

    /// The completion menu, when one is open.
    pub fn menu(&self) -> Option<&CompletionMenu> {
        self.menu.as_ref()
    }

    /// The project's files for the `@` menu, once they are listed.
    pub fn project_files(&self) -> Option<&[String]> {
        self.project_files.as_deref()
    }

    /// Whether a message has gone out and its turn has not ended, or Claude is working or waiting.
    pub fn is_busy(&self) -> bool {
        self.transcript.run_state != RunState::Idle || self.in_flight
    }

    /// What the chat's tab says: the stored session's title, else the first message, else "New chat".
    pub fn tab_title(&self) -> String {
        if let Some(title) = &self.title {
            return title.clone();
        }
        let first = self.transcript.rows.iter().find_map(|row| match row {
            Row::User { text, .. } => Some(shorten(text, TAB_TITLE_CHARS)),
            _ => None,
        });
        first.filter(|title| !title.is_empty()).unwrap_or_else(|| NEW_CHAT_TITLE.to_owned())
    }

    /// Names the chat's tab, for example after the stored session's title.
    pub fn set_title(&mut self, title: Option<String>, cx: &mut Context<Self>) {
        self.title = title;
        cx.notify();
    }

    fn visible_rows(&self) -> usize {
        self.transcript.rows.len() + usize::from(!self.transcript.draft.is_empty())
    }

    fn sync_scroller(&mut self, cx: &mut Context<Self>) {
        let wanted = self.visible_rows();
        let draft_now = !self.transcript.draft.is_empty();
        let touched = self.transcript.take_touched();
        let draft_changed = draft_now || self.had_draft;
        self.had_draft = draft_now;
        self.scroller.update(cx, |scroller, cx| {
            let have = scroller.item_count();
            if wanted > have {
                scroller.append(wanted - have, cx);
            } else if wanted < have {
                scroller.splice(wanted..have, 0, cx);
            }
            if draft_changed && wanted > 0 {
                scroller.remeasure_items(wanted - 1..wanted, cx);
            }
            if let Some(index) = touched.filter(|index| *index < wanted) {
                scroller.remeasure_items(index..index + 1, cx);
            }
        });
    }

    /// Replaces the conversation shown, for example with a stored one.
    pub fn show(&mut self, transcript: Transcript, cx: &mut Context<Self>) {
        self.reset_transcript(transcript, cx);
    }

    fn reset_transcript(&mut self, transcript: Transcript, cx: &mut Context<Self>) {
        self.transcript = transcript;
        self.had_draft = false;
        self.expanded.clear();
        self.chosen.clear();
        let count = self.visible_rows();
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
        cx.notify();
    }

    fn fail(&mut self, doing: &str, error: String, window: &mut Window, cx: &mut Context<Self>) {
        log::warn!("{doing} failed for chat {}: {error}", self.chat_id);
        window.push_notification(Notification::error(format!("{doing}: {error}")), cx);
    }

    fn call(&self, method: &str, params: Value, window: &Window, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, Result<Value, String>, &mut Window, &mut Context<Self>) + 'static) {
        let request = self.bridge.request(method, params);
        cx.spawn_in(window, async move |this, cx| {
            let answer = request.await;
            this.update_in(cx, |view, window, cx| then(view, answer, window, cx)).ok();
        })
        .detach();
    }

    fn call_reporting(&self, method: &'static str, params: Value, window: &Window, cx: &mut Context<Self>) {
        self.call(method, params, window, cx, move |view, answer, window, cx| {
            if let Err(error) = answer {
                view.fail(method, error, window, cx);
            }
        });
    }

    /// Starts the project's Claude Code session unless it is already starting or running, so the first message does not wait for it.
    pub fn prewarm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.link, Link::Closed | Link::Failed) {
            self.open(None, window, cx);
        }
    }

    /// Drops the conversation and starts a fresh session.
    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_unsent();
        self.title = None;
        self.reset_transcript(Transcript::default(), cx);
        self.open(None, window, cx);
    }

    /// Closes the chat in the engine; the screen is not used afterwards.
    pub fn close(&self, cx: &mut Context<Self>) {
        let request = self.bridge.request("chat.close", json!({ "chatId": self.chat_id }));
        let chat_id = self.chat_id.clone();
        cx.background_spawn(async move {
            if let Err(error) = request.await {
                log::warn!("chat.close failed for chat {chat_id}: {error}");
            }
        })
        .detach();
    }

    fn forget_unsent(&mut self) {
        self.queue.clear();
        self.in_flight = false;
        self.open_generation += 1;
    }

    /// Shows a stored session and continues it.
    pub fn resume(&mut self, session_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_unsent();
        let generation = self.open_generation;
        self.link = Link::Opening;
        cx.notify();
        let history = self.bridge.request("sessions.messages", json!({ "cwd": self.cwd, "sessionId": session_id }));
        cx.spawn_in(window, async move |this, cx| {
            let answer = history.await;
            this.update_in(cx, |view, window, cx| {
                if view.open_generation != generation {
                    return;
                }
                match answer {
                    Ok(answer) => {
                        let mut transcript = Transcript::from_history(parse_history(&answer));
                        transcript.session_id = Some(session_id.clone());
                        view.reset_transcript(transcript, cx);
                    }
                    Err(error) => view.fail("sessions.messages", error, window, cx),
                }
                view.open(Some(session_id), window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn open(&mut self, resume: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_generation += 1;
        let generation = self.open_generation;
        self.link = Link::Opening;
        let mut params = json!({ "chatId": self.chat_id, "cwd": self.cwd, "permissionMode": self.permission_mode });
        if let Some(object) = params.as_object_mut() {
            if let Some(session_id) = resume {
                object.insert("resume".into(), json!(session_id));
            }
            if let Some(model) = &self.requested_model {
                object.insert("model".into(), json!(model));
            }
        }
        cx.notify();
        self.call("chat.open", params, window, cx, move |view, answer, window, cx| {
            if view.open_generation != generation {
                return;
            }
            match answer {
                Ok(_) => {
                    log::debug!("chat {} is open", view.chat_id);
                    view.link = Link::Open;
                    view.pump(window, cx);
                    view.refresh_info(window, cx);
                }
                Err(error) => {
                    view.link = Link::Failed;
                    view.fail("chat.open", error, window, cx);
                }
            }
            cx.notify();
        });
    }

    fn transmit(&mut self, message: QueuedMessage, window: &mut Window, cx: &mut Context<Self>) {
        self.in_flight = true;
        let params = send_params(&self.chat_id, &message.text, &message.attachments);
        self.call("chat.send", params, window, cx, |view, answer, window, cx| {
            if let Err(error) = answer {
                view.in_flight = false;
                view.fail("chat.send", error, window, cx);
                view.pump(window, cx);
            }
        });
    }

    fn pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.queue.is_empty() || self.is_busy() {
            return;
        }
        match self.link {
            Link::Open => {
                if let Some(message) = self.queue.pop_front() {
                    self.transmit(message, window, cx);
                }
            }
            Link::Opening => {}
            Link::Closed | Link::Failed => self.open(None, window, cx),
        }
        cx.notify();
    }

    /// Sends what is written: at once when Claude is idle, otherwise into the queue that goes out as turns end.
    /// Whitespace alone is not sent; attachments alone are.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value();
        let text = outgoing(&typed).unwrap_or_default();
        if text.is_empty() && self.draft_attachments.is_empty() {
            return;
        }
        let message = QueuedMessage { text, attachments: std::mem::take(&mut self.draft_attachments) };
        if !self.queue.push(message.clone()) {
            self.draft_attachments = message.attachments;
            window.push_notification(Notification::error(QUEUE_FULL_MESSAGE), cx);
            return;
        }
        self.menu = None;
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        self.pump(window, cx);
        cx.notify();
    }

    /// Shows the pipeline runs, proposals and questions of this chat above the transcript.
    pub fn set_dock(&mut self, dock: Entity<RunDock>, cx: &mut Context<Self>) {
        self.dock = Some(dock);
        cx.notify();
    }

    /// Sends a message the app wrote, such as a plugin command: at once when Claude is idle, otherwise into the queue.
    pub fn submit_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.queue.push(QueuedMessage { text, attachments: Vec::new() }) {
            window.push_notification(Notification::error(QUEUE_FULL_MESSAGE), cx);
            return;
        }
        self.pump(window, cx);
        cx.notify();
    }

    /// Takes a waiting message out of the queue.
    pub fn unqueue(&mut self, index: usize, cx: &mut Context<Self>) {
        self.queue.remove(index);
        cx.notify();
    }

    /// Interrupts the turn that is running.
    pub fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.call_reporting("chat.interrupt", json!({ "chatId": self.chat_id }), window, cx);
    }

    /// Switches the model of this chat; the next open starts with it too.
    pub fn change_model(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.requested_model.as_deref() == Some(value.as_str()) {
            return;
        }
        self.requested_model = Some(value.clone());
        if self.link == Link::Open {
            self.call_reporting("chat.setModel", json!({ "chatId": self.chat_id, "model": value }), window, cx);
        }
    }

    fn change_permission_mode(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.permission_mode == value {
            return;
        }
        self.permission_mode = value.clone();
        if self.link == Link::Open {
            self.call_reporting("chat.setPermissionMode", json!({ "chatId": self.chat_id, "mode": value }), window, cx);
        }
    }

    /// Asks the engine for the models and the context use, which change after every turn.
    pub fn refresh_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.call("chat.info", json!({ "chatId": self.chat_id }), window, cx, |view, answer, window, cx| match answer {
            Ok(info) => view.apply_info(&info, window, cx),
            Err(error) => log::warn!("chat.info failed for chat {}: {error}", view.chat_id),
        });
    }

    fn apply_info(&mut self, info: &Value, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((used, max)) = parse_context(info) {
            self.transcript.set_context(used, max);
        }
        self.reported_commands = parse_commands(info);
        let models = parse_models(info);
        if !models.is_empty() && models != self.models {
            let choices: Vec<Choice> = models.iter().map(|model| Choice { value: model.value.clone(), title: model.name.clone().into() }).collect();
            let picked = pick_model(&models, self.requested_model.as_deref(), self.transcript.model.as_deref()).map(|model| model.value.clone());
            self.model_select.update(cx, |select, cx| {
                select.set_items(choices, window, cx);
                if let Some(value) = &picked {
                    select.set_selected_value(value, window, cx);
                }
            });
            self.models = models;
        }
        cx.notify();
    }

    /// Folds an engine event into the transcript and keeps the scroller in step; when a turn ends, the next queued message goes out.
    pub fn apply_event(&mut self, event: TimelineEvent, window: &mut Window, cx: &mut Context<Self>) {
        let turn_ended = matches!(event, TimelineEvent::Result { .. });
        self.transcript.apply(event);
        if turn_ended {
            self.in_flight = false;
        }
        self.sync_scroller(cx);
        if turn_ended {
            self.refresh_info(window, cx);
            self.pump(window, cx);
        }
        cx.notify();
    }

    /// Opens or closes the details of a thinking or tool row.
    pub fn toggle_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.expanded.remove(&index) {
            self.expanded.insert(index);
        }
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
        });
        cx.notify();
    }

    /// Answers a permission prompt.
    pub fn respond(&mut self, request_id: &str, allow: bool, remember: bool, answers: Option<Value>, window: &mut Window, cx: &mut Context<Self>) {
        let mut params = json!({ "requestId": request_id, "behavior": if allow { "allow" } else { "deny" } });
        if let Some(object) = params.as_object_mut() {
            if remember {
                object.insert("remember".into(), json!(true));
            }
            if let Some(answers) = answers {
                object.insert("answers".into(), answers);
            }
        }
        self.call_reporting("permission.respond", params, window, cx);
    }

    /// Records a pick in an `AskUserQuestion` prompt.
    pub fn pick_answer(&mut self, request_id: &str, question_count: usize, question_index: usize, label: &str, multi_select: bool, cx: &mut Context<Self>) {
        let picks = self.chosen.entry(request_id.to_owned()).or_insert_with(|| vec![Vec::new(); question_count]);
        if let Some(chosen) = picks.get_mut(question_index) {
            question::toggle(chosen, label, multi_select);
        }
        cx.notify();
    }

    /// Sends the picks of an `AskUserQuestion` prompt back as its answers.
    pub fn submit_answers(&mut self, request_id: &str, questions: &[Question], window: &mut Window, cx: &mut Context<Self>) {
        let picks = self.chosen.get(request_id).cloned().unwrap_or_default();
        if !question::is_complete(questions, &picks) {
            return;
        }
        let answers = question::build_answers(questions, &picks);
        self.respond(request_id, true, false, Some(answers), window, cx);
    }

    /// Adds a file to the message being written; `false` when the message already carries the most it can.
    pub fn attach(&mut self, attachment: PendingAttachment, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.draft_attachments.len() >= MAX_ATTACHMENTS {
            window.push_notification(Notification::error(ATTACHMENT_LIMIT_MESSAGE), cx);
            return false;
        }
        self.draft_attachments.push(attachment);
        cx.notify();
        true
    }

    /// Takes a file off the message being written.
    pub fn detach(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.draft_attachments.len() {
            self.draft_attachments.remove(index);
            cx.notify();
        }
    }

    /// Reads files off the UI thread and attaches them; files that cannot be attached are reported one by one.
    pub fn attach_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx.background_spawn(async move { paths.iter().map(|path| PendingAttachment::from_path(path)).collect::<Vec<_>>() }).await;
            this.update_in(cx, |view, window, cx| {
                for outcome in loaded {
                    match outcome {
                        Ok(attachment) => {
                            view.attach(attachment, window, cx);
                        }
                        Err(error) => view.fail("Attaching a file", error, window, cx),
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks for files with the system dialog and attaches them.
    pub fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            this.update_in(cx, |view, window, cx| view.attach_paths(paths, window, cx)).ok();
        })
        .detach();
    }

    /// Handles a paste: pictures and copied files become attachments; returns whether the paste was taken, so text pastes as usual.
    pub fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let has_text = item.entries().iter().any(|entry| matches!(entry, ClipboardEntry::String(text) if !text.text().is_empty()));
        if has_text {
            return false;
        }
        let mut taken = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    taken = true;
                    self.pasted_images += 1;
                    match PendingAttachment::pasted_image(self.pasted_images, image.format().mime_type(), image.bytes()) {
                        Ok(attachment) => {
                            self.attach(attachment, window, cx);
                        }
                        Err(error) => self.fail("Pasting an image", error, window, cx),
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    taken = true;
                    self.attach_paths(paths.paths().to_vec(), window, cx);
                }
                ClipboardEntry::String(_) => {}
            }
        }
        taken
    }

    fn ensure_project_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_files.is_some() || self.files_loading {
            return;
        }
        self.files_loading = true;
        let root = Path::new(&self.cwd).to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let files = cx.background_spawn(async move { project_files::list(&root, project_files::MAX_PROJECT_FILES) }).await;
            this.update_in(cx, |view, window, cx| {
                view.files_loading = false;
                view.project_files = Some(files);
                view.refresh_menu(window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn caret(&self, cx: &gpui_kit::App, text: &str) -> usize {
        self.input.read(cx).cursor().min(text.len())
    }

    /// Opens, updates or closes the completion menu for what is typed before the caret.
    pub fn refresh_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        let caret = self.caret(cx, &text);
        let previous = self.menu.as_ref().map(|menu| menu.active);
        let menu = if let Some(query) = slash_query(&text) {
            let entries = merge_entries(&self.reported_commands, &self.transcript.slash_commands, &self.transcript.skills, &self.transcript.agents);
            let items = command_items(&entries, query);
            (!items.is_empty()).then_some(CompletionMenu { kind: MenuKind::Commands, items, active: 0, mention: None })
        } else if let Some(mention) = mention_query(&text, caret) {
            self.ensure_project_files(window, cx);
            let items = self.project_files.as_deref().map(|files| file_items(files, &mention.query)).unwrap_or_default();
            Some(CompletionMenu { kind: MenuKind::Files, items, active: 0, mention: Some(mention) })
        } else {
            None
        };
        self.menu = menu.map(|mut menu| {
            menu.active = previous.unwrap_or(0).min(menu.items.len().saturating_sub(1));
            menu
        });
        cx.notify();
    }

    /// Moves the highlight of the completion menu by `delta` rows.
    pub fn move_menu(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.menu {
            menu.active = step(menu.active, menu.items.len(), delta);
            cx.notify();
        }
    }

    /// Closes the completion menu.
    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Completes the row `index` of the menu into the message box.
    pub fn choose_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        let Some(item) = menu.items.get(index) else {
            return;
        };
        let text = self.input.read(cx).value().to_string();
        let caret = self.caret(cx, &text);
        let (completed, caret) = match (&menu.kind, &menu.mention) {
            (MenuKind::Files, Some(mention)) => insert_mention(&text, mention, caret, &item.value),
            _ => (item.value.clone(), item.value.len()),
        };
        let (line, column) = caret_position(&completed, caret);
        self.input.update(cx, |input, cx| {
            input.set_value(completed, window, cx);
            input.set_cursor_position(Position::new(line, column), window, cx);
        });
        cx.notify();
    }

    /// Adds a transcript from the microphone to the end of the message being typed.
    pub fn insert_transcript(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.input.read(cx).value().to_string();
        let combined = append_transcript(&current, text);
        let (line, column) = caret_position(&combined, combined.len());
        self.input.update(cx, |input, cx| {
            input.set_value(combined, window, cx);
            input.set_cursor_position(Position::new(line, column), window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Completes the highlighted row.
    pub fn choose_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(active) = self.menu.as_ref().filter(|menu| !menu.items.is_empty()).map(|menu| menu.active) {
            self.choose_item(active, window, cx);
        } else {
            self.close_menu(cx);
        }
    }

    fn run_indicator(&self, cx: &gpui_kit::App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let working = |label: SharedString| h_flex().gap_2().items_center().text_sm().text_color(muted).child(Spinner::new().small()).child(label).into_any_element();
        match (self.link, self.transcript.run_state) {
            (_, RunState::WaitingForYou) => Tag::warning().small().child(WAITING_LABEL).into_any_element(),
            (_, RunState::Running) => working(self.transcript.status.clone().unwrap_or_else(|| WORKING_LABEL.to_owned()).into()),
            (Link::Opening, RunState::Idle) => working(STARTING_LABEL.into()),
            _ => div().into_any_element(),
        }
    }

    fn meter(&self, cx: &gpui_kit::App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut meter = h_flex().gap_2().items_center().text_xs().text_color(muted);
        if let Some(share) = self.transcript.context_share() {
            meter = meter
                .child(div().w(px(METER_WIDTH)).h(px(METER_HEIGHT)).child(Progress::new("context-meter").value((share * FULL_PERCENT) as f32)))
                .child(div().id("context-share").child(format_share(share)));
        }
        if self.transcript.total_cost_usd > 0.0 {
            meter = meter.child(div().id("session-cost").child(format_cost(self.transcript.total_cost_usd)));
        }
        meter.into_any_element()
    }

    fn header(&self, cx: &gpui_kit::App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_3()
            .px_4()
            .py_2()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .child(div().font_semibold().child(self.name.clone()))
            .child(div().flex_1().child(self.run_indicator(cx)))
            .child(self.meter(cx))
            .child(Select::new(&self.model_select).id("model").small().placeholder(MODEL_PLACEHOLDER).w(px(HEADER_SELECT_WIDTH)).menu_width(px(MENU_WIDTH)))
            .child(Select::new(&self.mode_select).id("permission-mode").small().w(px(MODE_SELECT_WIDTH)).menu_width(px(MENU_WIDTH)))
    }

    fn completion_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let theme = cx.theme();
        let (border, background, active_background, muted, accent) = (theme.border, theme.popover, theme.list_active, theme.muted_foreground, theme.primary);
        let rows = menu.items.iter().enumerate().map(|(index, item)| {
            h_flex()
                .id(("completion", index))
                .test_support()
                .gap_2()
                .items_baseline()
                .px_2()
                .py_1()
                .cursor_pointer()
                .when(index == menu.active, move |row| row.bg(active_background))
                .on_click(cx.listener(move |view, _, window, cx| view.choose_item(index, window, cx)))
                .child(div().font_family(cx.theme().mono_font_family.clone()).text_sm().text_color(accent).child(item.label.clone()))
                .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(item.detail.clone()))
                .when(!item.tag.is_empty(), |row| row.child(div().text_xs().text_color(muted).child(item.tag.clone())))
        });
        let empty = menu.items.is_empty().then(|| div().px_2().py_1().text_sm().text_color(muted).child(if self.files_loading { LISTING_FILES_LABEL } else { NO_FILE_LABEL }));
        Some(
            v_flex()
                .id("completions")
                .max_h(px(COMPLETION_MAX_HEIGHT))
                .overflow_y_scroll()
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(background)
                .children(empty)
                .children(rows)
                .into_any_element(),
        )
    }

    fn queue_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.queue.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (border, muted, secondary) = (theme.border, theme.muted_foreground, theme.secondary);
        let rows = self.queue.iter().enumerate().map(|(index, message)| {
            h_flex()
                .id(("queued", index))
                .test_support()
                .gap_2()
                .items_center()
                .px_2()
                .py_1()
                .text_sm()
                .child(div().text_xs().text_color(muted).child(format!("{}.", index + 1)))
                .child(div().flex_1().min_w_0().truncate().child(message.preview()))
                .when(!message.attachments.is_empty(), |row| row.child(div().text_xs().text_color(muted).child(crate::format::pluralize(message.attachments.len(), "file"))))
                .child(Button::new(("unqueue", index)).ghost().xsmall().icon(Icon::new(IconName::Close)).on_click(cx.listener(move |view, _, _, cx| view.unqueue(index, cx))))
        });
        let header = div().px_2().pt_1().text_xs().font_semibold().text_color(muted).child(format!("Queued · sent in order when the turn ends ({})", self.queue.len()));
        Some(v_flex().id("queue").max_h(px(QUEUE_MAX_HEIGHT)).overflow_y_scroll().rounded_md().border_1().border_color(border).bg(secondary).child(header).children(rows).into_any_element())
    }

    fn attachment_chips(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.draft_attachments.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let chips = self.draft_attachments.iter().enumerate().map(|(index, attachment)| {
            let icon = if attachment.is_image() { AssetIcon::Image } else { AssetIcon::File };
            h_flex()
                .id(("attachment", index))
                .test_support()
                .gap_1()
                .items_center()
                .pl_2()
                .rounded_md()
                .border_1()
                .border_color(border)
                .text_xs()
                .child(Icon::new(icon).xsmall().text_color(muted))
                .child(attachment.label())
                .child(Button::new(("detach", index)).ghost().xsmall().icon(Icon::new(IconName::Close)).on_click(cx.listener(move |view, _, _, cx| view.detach(index, cx))))
        });
        Some(h_flex().id("attachments").flex_wrap().gap_2().children(chips).into_any_element())
    }

    fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.is_busy();
        let running = self.transcript.run_state != RunState::Idle;
        let send_label = if busy { "Queue" } else { "Send" };
        let chat = cx.entity();
        let menu_open = self.menu.is_some();
        let message = div()
            .id("message")
            .test_support()
            .flex_1()
            .on_click(cx.listener(|view, _, window, cx| view.input.update(cx, |input, cx| input.focus(window, cx))))
            .when(menu_open, |field| {
                field
                    .capture_action(cx.listener(|view, _: &MoveUp, _, cx| {
                        view.move_menu(-1, cx);
                        cx.stop_propagation();
                    }))
                    .capture_action(cx.listener(|view, _: &MoveDown, _, cx| {
                        view.move_menu(1, cx);
                        cx.stop_propagation();
                    }))
                    .capture_action(cx.listener(|view, _: &Enter, window, cx| {
                        view.choose_active(window, cx);
                        cx.stop_propagation();
                    }))
                    .capture_action(cx.listener(|view, _: &IndentInline, window, cx| {
                        view.choose_active(window, cx);
                        cx.stop_propagation();
                    }))
                    .capture_action(cx.listener(|view, _: &Escape, _, cx| {
                        view.close_menu(cx);
                        cx.stop_propagation();
                    }))
            })
            .child(Textarea::new(&self.input).aria_label(MESSAGE_PLACEHOLDER).on_paste(move |item, window, cx| chat.update(cx, |view, cx| view.paste(item, window, cx))));
        let buttons = h_flex()
            .gap_2()
            .items_end()
            .child(self.voice.clone())
            .child(Button::new("attach").ghost().icon(Icon::new(AssetIcon::Paperclip)).on_click(cx.listener(|view, _, window, cx| view.pick_files(window, cx))))
            .when(running, |row| row.child(Button::new("stop").danger().icon(Icon::new(IconName::Square)).label("Stop").on_click(cx.listener(|view, _, window, cx| view.stop(window, cx)))))
            .child(Button::new("send").primary().icon(Icon::new(IconName::ArrowUp)).label(send_label).on_click(cx.listener(|view, _, window, cx| view.send(window, cx))));
        h_flex().p_3().justify_center().child(
            v_flex()
                .w_full()
                .max_w(px(CONTENT_WIDTH))
                .gap_2()
                .children(self.queue_list(cx))
                .children(self.completion_menu(cx))
                .children(self.attachment_chips(cx))
                .child(h_flex().gap_2().items_end().child(message).child(buttons)),
        )
    }

    fn transcript_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if self.visible_rows() == 0 {
            return div().flex_1().flex().items_center().justify_center().text_color(theme.muted_foreground).child(format!("Ask Claude about {}", self.name)).into_any_element();
        }
        let chat = cx.entity();
        MessageScroller::new("transcript", self.scroller.clone(), move |index, _, cx| render_row(&chat, index, cx)).flex_1().into_any_element()
    }
}

impl Render for ChatView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, drop_background) = (theme.background, theme.foreground, theme.drop_target);
        let transcript = self.transcript_view(cx);
        v_flex()
            .id("chat")
            .size_full()
            .bg(background)
            .text_color(foreground)
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_background))
            .on_drop(cx.listener(|view, paths: &ExternalPaths, window, cx| view.attach_paths(paths.paths().to_vec(), window, cx)))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if view.voice.update(cx, |voice, cx| voice.key_down(event, cx)) {
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|view, event: &KeyUpEvent, window, cx| view.voice.update(cx, |voice, cx| voice.key_up(event, window, cx))))
            .on_modifiers_changed(cx.listener(|view, event: &ModifiersChangedEvent, window, cx| view.voice.update(cx, |voice, cx| voice.modifiers_changed(event, window, cx))))
            .child(self.header(cx))
            .children(self.dock.clone())
            .child(transcript)
            .child(self.composer(cx))
    }
}
