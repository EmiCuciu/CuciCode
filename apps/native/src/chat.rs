//! The chat screen: header with context and cost, the virtualized transcript, and the composer with the model, effort,
//! output style, permission mode and MCP pickers under the message field.
//! One [`ChatView`] belongs to one chat id and keeps that chat's [`Transcript`]; the app routes engine events to it.
//! The composer holds attachments and a queue of messages typed while Claude works, and completes `/` and `@`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cucicode_agent::events::TimelineEvent;
use cucicode_core::project_files;
use cucicode_core::settings::cucicode::{read_chat_provider, write_chat_provider, ChatProviderChoice, ModelPick};
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, IndentInline, InputEvent, MoveDown, MoveUp, Position, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, IndexPath, Sizable, StyledExt, WindowExt};
use gpui_kit::{
    div, prelude::*, px, AnyElement, ClipboardEntry, ClipboardItem, Context, Entity, EventEmitter, ExternalPaths, IntoElement, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, PathPromptOptions,
    Render, SharedString, Window,
};
use serde_json::{json, Value};

use crate::attachments::{send_params, PendingAttachment, MAX_ATTACHMENTS};
use crate::autocomplete::{caret_position, command_items, file_items, insert_mention, mention_query, merge_entries, slash_query, step, CommandEntry, MentionQuery, MenuItem};
use crate::bridge::Bridge;
use crate::format::{format_cost, format_share, shorten};
use crate::git_badge::{read_badge, GitBadge, GIT_REFRESH_INTERVAL};
use crate::handoff::{handoff, switch_notice};
use crate::info::{parse_commands, parse_context, parse_history, parse_models, pick_model, ModelChoice};
use crate::mcp::{connected_count, parse_mcp_servers, toggle_params, McpServer};
use crate::pickers::{current_style, effort_levels, style_choices, DEFAULT_EFFORT_LABEL};
use crate::pipelines::dock::RunDock;
use crate::preferences::ChatDefaults;
use crate::provider::{agent_name, assistant_name, is_opencode, message_placeholder, provider_or_default, session_provider, CLAUDE, PROVIDERS};
use crate::question::{self, Question};
use crate::queue::{MessageQueue, QueuedMessage};
use crate::rewind::{fork_params, parse_rewind, rewind_params};
use crate::rows::render_row;
use crate::session_list::forked_session_id;
use crate::timeline::{ends_turn, Row, RunState, Transcript};
use crate::transcript::outgoing;
use crate::voice::{append_transcript, TranscriptSink, VoiceControl};

const MESSAGE_PLACEHOLDER: &str = "Message Claude";
const MODEL_PLACEHOLDER: &str = "Model";
const MODEL_SEARCH_PLACEHOLDER: &str = "Search models";
const MIN_COMPOSER_ROWS: usize = 1;
const MAX_COMPOSER_ROWS: usize = 8;
const HEADER_SELECT_WIDTH: f32 = 150.0;
const PROVIDER_SELECT_WIDTH: f32 = 150.0;
const MODE_SELECT_WIDTH: f32 = 170.0;
const EFFORT_SELECT_WIDTH: f32 = 140.0;
const STYLE_SELECT_WIDTH: f32 = 190.0;
const MCP_POPOVER_WIDTH: f32 = 320.0;
const STYLE_PLACEHOLDER: &str = "Style";
const BUSY_EFFORT_MESSAGE: &str = "Wait for the turn to end before changing the effort: it restarts the session";
const NO_SESSION_MESSAGE: &str = "Send a message first: there is no stored session to work on yet";
const OUTPUT_STYLE_SETTING: &str = "outputStyle";
const REWIND_TITLE: &str = "Rewind files";
const REWIND_CONFIRM: &str = "Restore files";
const MCP_BUTTON_LABEL: &str = "MCP";
const NO_MCP_LABEL: &str = "No MCP servers in this session.";
const MENU_WIDTH: f32 = 240.0;
const MODEL_MENU_WIDTH: f32 = 460.0;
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
const WAITING_LABEL: &str = "Waiting for you";
const LISTING_FILES_LABEL: &str = "Listing the project files…";
const NO_FILE_LABEL: &str = "No file matches.";
const QUEUE_FULL_MESSAGE: &str = "Too many messages are waiting; remove one first";
const ATTACHMENT_LIMIT_MESSAGE: &str = "A message takes at most 10 files";
const BUSY_PROVIDER_MESSAGE: &str = "Wait for the turn to end before switching between Claude and OpenCode: it starts a new chat";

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

    fn matches(&self, query: &str) -> bool {
        let title = self.title.to_lowercase();
        query.to_lowercase().split_whitespace().all(|word| title.contains(word))
    }
}

/// The entries of a model picker, filtered by the words typed in its search box.
pub type ModelList = SearchableVec<Choice>;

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

/// What a chat asks of the app around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatRequest {
    /// Open a stored session, for example a fork, in a new tab.
    OpenSession { session_id: String, title: String },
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
    model_select: Entity<SelectState<ModelList>>,
    provider_select: Entity<SelectState<Vec<Choice>>>,
    mode_select: Entity<SelectState<Vec<Choice>>>,
    effort_select: Entity<SelectState<Vec<Choice>>>,
    style_select: Entity<SelectState<Vec<Choice>>>,
    models: Vec<ModelChoice>,
    requested_model: Option<String>,
    provider: String,
    provider_loaded: bool,
    provider_pinned: bool,
    default_pick: Option<ModelPick>,
    pending_open: Option<Option<String>>,
    pending_handoff: Option<String>,
    open_extras: Option<Value>,
    claude_model: Option<String>,
    opencode_model: Option<String>,
    requested_effort: Option<String>,
    output_style: Option<String>,
    output_styles: Vec<String>,
    mcp_servers: Vec<McpServer>,
    git: Option<GitBadge>,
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

fn provider_choices() -> Vec<Choice> {
    PROVIDERS.iter().map(|(value, title)| Choice { value: (*value).to_owned(), title: (*title).into() }).collect()
}

fn permission_choices() -> Vec<Choice> {
    PERMISSION_MODES.iter().map(|(value, title)| Choice { value: (*value).to_owned(), title: (*title).into() }).collect()
}

fn effort_choices(models: &[ModelChoice], selected: Option<&str>) -> Vec<Choice> {
    let default = Choice { value: String::new(), title: DEFAULT_EFFORT_LABEL.into() };
    std::iter::once(default).chain(effort_levels(models, selected).into_iter().map(|level| Choice { title: level.clone().into(), value: level })).collect()
}

fn style_items(info: Option<&Value>, current: Option<&str>) -> Vec<Choice> {
    style_choices(info, current).into_iter().map(|style| Choice { title: style.clone().into(), value: style }).collect()
}

impl EventEmitter<ChatRequest> for ChatView {}

fn servers_empty(empty: bool, color: gpui_kit::Hsla) -> Option<AnyElement> {
    empty.then(|| div().text_sm().text_color(color).child(NO_MCP_LABEL).into_any_element())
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
        let model_select = cx.new(|cx| SelectState::new(ModelList::from(Vec::new()), None, window, cx).searchable(true));
        cx.subscribe_in(&model_select, window, |view: &mut Self, _, event: &SelectEvent<ModelList>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.change_model(value.clone(), window, cx);
            }
        })
        .detach();
        let provider_select = cx.new(|cx| SelectState::new(provider_choices(), Some(IndexPath::new(0)), window, cx));
        cx.subscribe_in(&provider_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.change_provider(value.clone(), window, cx);
            }
        })
        .detach();
        let project = PathBuf::from(&cwd);
        cx.spawn_in(window, async move |this, cx| {
            let choice = cx.background_spawn(async move { read_chat_provider(&project) }).await;
            this.update_in(cx, |view, window, cx| view.apply_provider_choice(choice, window, cx)).ok();
        })
        .detach();
        let mode_select = cx.new(|cx| SelectState::new(permission_choices(), Some(IndexPath::new(0)), window, cx));
        cx.subscribe_in(&mode_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.change_permission_mode(value.clone(), window, cx);
            }
        })
        .detach();
        let effort_select = cx.new(|cx| SelectState::new(effort_choices(&[], None), Some(IndexPath::new(0)), window, cx));
        cx.subscribe_in(&effort_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.change_effort(value.clone(), window, cx);
            }
        })
        .detach();
        let style_select = cx.new(|cx| SelectState::new(style_items(None, None), None, window, cx));
        cx.subscribe_in(&style_select, window, |view: &mut Self, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
            if let SelectEvent::Confirm(Some(value)) = event {
                view.change_output_style(value.clone(), window, cx);
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(GIT_REFRESH_INTERVAL).await;
            if this.update_in(cx, |view, window, cx| view.refresh_git(window, cx)).is_err() {
                break;
            }
        })
        .detach();
        let chat = cx.entity().downgrade();
        let deliver: TranscriptSink = Rc::new(move |text, window, cx| {
            chat.update(cx, |view, cx| view.insert_transcript(&text, window, cx)).ok();
        });
        let voice = cx.new(|cx| VoiceControl::new(deliver, cx));
        let mut view = Self {
            chat_id,
            cwd,
            name: name.into(),
            title: None,
            bridge,
            transcript: Transcript::default(),
            scroller,
            input,
            model_select,
            provider_select,
            mode_select,
            effort_select,
            style_select,
            requested_effort: None,
            output_style: None,
            output_styles: Vec::new(),
            mcp_servers: Vec::new(),
            git: None,
            models: Vec::new(),
            requested_model: None,
            provider: CLAUDE.to_owned(),
            provider_loaded: false,
            provider_pinned: false,
            default_pick: None,
            pending_open: None,
            pending_handoff: None,
            open_extras: None,
            claude_model: None,
            opencode_model: None,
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
        };
        view.refresh_git(window, cx);
        view
    }

    /// Starts this chat with the user's defaults: model, effort and permission mode. Call before the session opens.
    pub fn apply_defaults(&mut self, defaults: &ChatDefaults, window: &mut Window, cx: &mut Context<Self>) {
        self.default_pick.clone_from(&defaults.chat_default);
        if let Some(model) = &defaults.model {
            if is_opencode(&self.provider) {
                self.claude_model = Some(model.clone());
            } else {
                self.requested_model = Some(model.clone());
            }
        }
        if let Some(effort) = &defaults.effort {
            self.requested_effort = Some(effort.clone());
            self.effort_select.update(cx, |select, cx| select.set_selected_value(effort, window, cx));
        }
        if let Some(mode) = defaults.permission_mode.as_ref().filter(|mode| PERMISSION_MODES.iter().any(|(value, _)| value == mode)) {
            self.permission_mode = mode.clone();
            self.mode_select.update(cx, |select, cx| select.set_selected_value(mode, window, cx));
        }
        cx.notify();
    }

    /// The branch and uncommitted-changes badge, once git has answered.
    pub fn git(&self) -> Option<&GitBadge> {
        self.git.as_ref()
    }

    /// The output styles this chat's session offers, plugin styles included; empty until the session reports them.
    pub fn output_styles(&self) -> &[String] {
        &self.output_styles
    }

    /// The MCP servers of the session, as `chat.info` last reported them.
    pub fn mcp_servers(&self) -> &[McpServer] {
        &self.mcp_servers
    }

    /// The effort picked for this chat; `None` leaves it to the model.
    pub fn requested_effort(&self) -> Option<&str> {
        self.requested_effort.as_deref()
    }

    /// The output style in force.
    pub fn output_style(&self) -> Option<&str> {
        self.output_style.as_deref()
    }

    /// Who runs this chat: `claude` or `opencode`.
    pub fn provider(&self) -> &str {
        &self.provider
    }

    fn apply_provider_choice(&mut self, choice: cucicode_core::error::AppResult<ChatProviderChoice>, window: &mut Window, cx: &mut Context<Self>) {
        self.provider_loaded = true;
        match choice {
            Ok(choice) => {
                let fallback = self.default_pick.clone().filter(|_| choice.provider.is_none());
                if self.opencode_model.is_none() {
                    self.opencode_model = choice.model.or_else(|| fallback.as_ref().filter(|pick| is_opencode(&pick.provider)).and_then(|pick| pick.model.clone()));
                }
                let provider = provider_or_default(choice.provider.as_deref().or(fallback.as_ref().map(|pick| pick.provider.as_str())));
                if !self.provider_pinned && provider != self.provider {
                    self.use_provider(provider.to_owned(), window, cx);
                }
            }
            Err(error) => log::warn!("cannot read the chat provider of {}: {error}", self.cwd),
        }
        if let Some(resume) = self.pending_open.take() {
            self.open(resume, window, cx);
        }
        cx.notify();
    }

    fn use_provider(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        if is_opencode(&provider) {
            self.claude_model = self.requested_model.take();
            self.requested_model = self.opencode_model.clone();
        } else {
            if let Some(model) = self.requested_model.take() {
                self.opencode_model = Some(model);
            }
            self.requested_model = self.claude_model.take();
        }
        self.provider = provider;
        let placeholder = message_placeholder(&self.provider);
        self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        self.models = Vec::new();
        self.mcp_servers = Vec::new();
        self.output_styles = Vec::new();
        let provider = self.provider.clone();
        self.provider_select.update(cx, |select, cx| select.set_selected_value(&provider, window, cx));
        self.model_select.update(cx, |select, cx| select.set_items(ModelList::from(Vec::new()), window, cx));
    }

    fn save_provider(&self, cx: &mut Context<Self>) {
        let project = PathBuf::from(&self.cwd);
        let model = if is_opencode(&self.provider) { self.requested_model.clone() } else { self.opencode_model.clone() };
        let choice = ChatProviderChoice { provider: Some(self.provider.clone()), model };
        cx.background_spawn(async move {
            if let Err(error) = write_chat_provider(&project, &choice) {
                log::warn!("cannot store the chat provider of {}: {error}", project.display());
            }
        })
        .detach();
    }

    /// Switches between Claude and OpenCode: the project remembers the choice, and the conversation so far goes along to
    /// the new provider with the next message.
    pub fn change_provider(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.provider == value {
            return;
        }
        if self.is_busy() {
            let previous = self.provider.clone();
            self.provider_select.update(cx, |select, cx| select.set_selected_value(&previous, window, cx));
            window.push_notification(Notification::error(BUSY_PROVIDER_MESSAGE), cx);
            return;
        }
        self.provider_pinned = true;
        let conversation = handoff(&self.transcript.rows, agent_name(&self.provider));
        self.use_provider(provider_or_default(Some(&value)).to_owned(), window, cx);
        self.save_provider(cx);
        match conversation {
            Some(conversation) => {
                self.forget_unsent();
                self.pending_handoff = Some(conversation);
                let mut transcript = std::mem::take(&mut self.transcript);
                transcript.session_id = None;
                transcript.rows.push(Row::Notice { error: false, text: switch_notice(agent_name(&self.provider)) });
                self.reset_transcript(transcript, cx);
                self.open(None, window, cx);
            }
            None if self.link != Link::Closed => self.new_chat(window, cx),
            None => {}
        }
        cx.notify();
    }

    /// Reads the project's branch and uncommitted-changes count off the UI thread.
    pub fn refresh_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = PathBuf::from(&self.cwd);
        cx.spawn_in(window, async move |this, cx| {
            let badge = cx.background_spawn(async move { read_badge(&folder) }).await;
            this.update_in(cx, |view, _, cx| {
                if view.git != badge {
                    view.git = badge;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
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
        let opened = self.transcript.take_opened();
        if let Some(index) = opened {
            self.expanded.insert(index);
        }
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
            for index in [touched, opened].into_iter().flatten().filter(|index| *index < wanted) {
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

    /// Adds fields to every `chat.open` of this chat, such as the Write Stories flag and settings for this chat only.
    pub fn with_open_extras(mut self, extras: Value) -> Self {
        self.open_extras = Some(extras);
        self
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
        self.pending_handoff = None;
        self.queue.clear();
        self.in_flight = false;
        self.open_generation += 1;
    }

    /// Shows a stored session and continues it.
    pub fn resume(&mut self, session_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_unsent();
        self.provider_pinned = true;
        let provider = session_provider(&session_id);
        if provider != self.provider {
            self.use_provider(provider.to_owned(), window, cx);
        }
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
        if !self.provider_loaded {
            self.pending_open = Some(resume);
            cx.notify();
            return;
        }
        let mut params = json!({ "chatId": self.chat_id, "cwd": self.cwd, "permissionMode": self.permission_mode, "provider": self.provider });
        if let Some(object) = params.as_object_mut() {
            if let Some(session_id) = resume {
                object.insert("resume".into(), json!(session_id));
            }
            if let Some(model) = &self.requested_model {
                object.insert("model".into(), json!(model));
            }
            if let Some(effort) = &self.requested_effort {
                object.insert("effort".into(), json!(effort));
            }
            if let Some(conversation) = self.pending_handoff.take() {
                object.insert("handoff".into(), json!(conversation));
            }
            if let Some(Value::Object(extras)) = &self.open_extras {
                object.extend(extras.clone());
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
        if is_opencode(&self.provider) {
            self.save_provider(cx);
        }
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
        self.mcp_servers = parse_mcp_servers(info);
        let models = parse_models(info);
        if !models.is_empty() && models != self.models {
            let choices: Vec<Choice> = models.iter().map(|model| Choice { value: model.value.clone(), title: model.name.clone().into() }).collect();
            let picked = pick_model(&models, self.requested_model.as_deref(), self.transcript.model.as_deref()).map(|model| model.value.clone());
            let efforts = effort_choices(&models, picked.as_deref());
            let effort = self.requested_effort.clone().unwrap_or_default();
            self.model_select.update(cx, |select, cx| {
                select.set_items(ModelList::from(choices), window, cx);
                if let Some(value) = &picked {
                    select.set_selected_value(value, window, cx);
                }
            });
            self.effort_select.update(cx, |select, cx| {
                select.set_items(efforts, window, cx);
                select.set_selected_value(&effort, window, cx);
            });
            self.models = models;
        }
        if self.output_style.is_none() {
            self.output_style = current_style(info);
        }
        self.output_styles = style_choices(Some(info), self.output_style.as_deref());
        let styles = style_items(Some(info), self.output_style.as_deref());
        let style = self.output_style.clone();
        self.style_select.update(cx, |select, cx| {
            select.set_items(styles, window, cx);
            if let Some(style) = &style {
                select.set_selected_value(style, window, cx);
            }
        });
        cx.notify();
    }

    /// Switches the effort of this chat. The CLI takes it only at start, so an open session restarts and resumes where it was.
    pub fn change_effort(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let effort = Some(value).filter(|value| !value.is_empty());
        if self.requested_effort == effort {
            return;
        }
        if self.link == Link::Open && self.is_busy() {
            let previous = self.requested_effort.clone().unwrap_or_default();
            self.effort_select.update(cx, |select, cx| select.set_selected_value(&previous, window, cx));
            window.push_notification(Notification::error(BUSY_EFFORT_MESSAGE), cx);
            return;
        }
        self.requested_effort = effort;
        if self.link == Link::Open {
            let session = self.transcript.session_id.clone();
            self.open(session, window, cx);
        }
    }

    /// Switches the output style: in an open session through the engine, otherwise in the project's local settings.
    pub fn change_output_style(&mut self, style: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.output_style.as_deref() == Some(style.as_str()) {
            return;
        }
        self.output_style = Some(style.clone());
        if self.link == Link::Open {
            self.call("chat.setOutputStyle", json!({ "chatId": self.chat_id, "style": style }), window, cx, |view, answer, window, cx| match answer {
                Ok(_) => view.refresh_info(window, cx),
                Err(error) => view.fail("chat.setOutputStyle", error, window, cx),
            });
            return;
        }
        let project = PathBuf::from(&self.cwd);
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx
                .background_spawn(async move {
                    let locations = cucicode_core::settings::claude::SettingsLocations::system()?;
                    cucicode_core::settings::claude::set_value(&locations, cucicode_core::settings::claude::Scope::Local, Some(&project), OUTPUT_STYLE_SETTING, Some(json!(style)))
                })
                .await;
            this.update_in(cx, |view, window, cx| {
                if let Err(error) = saved {
                    view.fail("Saving the style", error.to_string(), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Turns one MCP server of this chat on or off, then reads the servers again.
    pub fn toggle_mcp(&mut self, server: &str, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let params = toggle_params(&self.chat_id, server, enabled);
        self.call("chat.toggleMcpServer", params, window, cx, |view, answer, window, cx| match answer {
            Ok(_) => view.refresh_info(window, cx),
            Err(error) => view.fail("chat.toggleMcpServer", error, window, cx),
        });
    }

    fn user_message_id(&self, index: usize) -> Option<String> {
        match self.transcript.rows.get(index) {
            Some(Row::User { message_id, .. }) => Some(message_id.clone()),
            _ => None,
        }
    }

    /// Previews restoring the files Claude edited after the user message at `index`, then asks before doing it.
    pub fn request_rewind(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(message_id) = self.user_message_id(index) else {
            return;
        };
        let params = rewind_params(&self.chat_id, &message_id, true);
        self.call("chat.rewind", params, window, cx, move |view, answer, window, cx| match answer {
            Err(error) => view.fail("chat.rewind", error, window, cx),
            Ok(answer) => {
                let preview = parse_rewind(&answer);
                if !preview.can_rewind {
                    window.push_notification(Notification::error(preview.refusal()), cx);
                    return;
                }
                let chat = cx.entity();
                let question = SharedString::from(format!("{} Shell commands and subagent edits are not undone.", preview.question()));
                window.open_alert_dialog(cx, move |dialog, _, _| {
                    let (chat, message_id) = (chat.clone(), message_id.clone());
                    dialog.confirm().title(REWIND_TITLE).description(question.clone()).ok_text(REWIND_CONFIRM).on_ok(move |_, window, cx| {
                        chat.update(cx, |view, cx| view.apply_rewind(&message_id, window, cx));
                        true
                    })
                });
            }
        });
    }

    /// Restores the files Claude edited after the message `message_id`.
    pub fn apply_rewind(&mut self, message_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let params = rewind_params(&self.chat_id, message_id, false);
        self.call("chat.rewind", params, window, cx, |view, answer, window, cx| match answer {
            Err(error) => view.fail("chat.rewind", error, window, cx),
            Ok(answer) => {
                let result = parse_rewind(&answer);
                let note = if result.can_rewind { Notification::success(result.restored()) } else { Notification::error(result.refusal()) };
                window.push_notification(note, cx);
            }
        });
    }

    /// Forks the conversation at the user message at `index` into a new stored session and asks the app to open it in a new tab.
    pub fn fork_from(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(message_id) = self.user_message_id(index) else {
            return;
        };
        let Some(session_id) = self.transcript.session_id.clone() else {
            window.push_notification(Notification::error(NO_SESSION_MESSAGE), cx);
            return;
        };
        let title = format!("{} (fork)", self.tab_title());
        let params = fork_params(&self.cwd, &session_id, &self.chat_id, &message_id);
        self.call("sessions.fork", params, window, cx, move |view, answer, window, cx| match answer.map(|answer| forked_session_id(&answer)) {
            Ok(Some(session_id)) => cx.emit(ChatRequest::OpenSession { session_id, title }),
            Ok(None) => view.fail("sessions.fork", "the engine returned no session id".to_owned(), window, cx),
            Err(error) => view.fail("sessions.fork", error, window, cx),
        });
    }

    /// Folds an engine event into the transcript and keeps the scroller in step; when a turn ends, the next queued message goes out.
    pub fn apply_event(&mut self, event: TimelineEvent, window: &mut Window, cx: &mut Context<Self>) {
        let turn_ended = ends_turn(&event);
        self.transcript.apply(event);
        if turn_ended {
            self.in_flight = false;
        }
        self.sync_scroller(cx);
        if turn_ended {
            self.refresh_info(window, cx);
            self.refresh_git(window, cx);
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

    /// Opens the row of the subagent that `tool_use_id` started and scrolls to it.
    pub fn reveal_subagent(&mut self, tool_use_id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.transcript.row_of(tool_use_id) else {
            return;
        };
        self.expanded.insert(index);
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(index..index + 1, cx);
            scroller.scroll_to_item(index, cx);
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
            (Link::Opening, RunState::Idle) => working(format!("Starting {}…", agent_name(&self.provider)).into()),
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

    fn git_label(&self, cx: &gpui_kit::App) -> Option<AnyElement> {
        let badge = self.git.as_ref()?;
        let theme = cx.theme();
        let color = if badge.changed > 0 { theme.warning } else { theme.muted_foreground };
        Some(
            h_flex()
                .id("git-badge")
                .test_support()
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(color)
                .child(Icon::new(AssetIcon::GitBranch).xsmall())
                .child(badge.branch.clone())
                .child(div().id("git-changes").test_support().child(format!("· {}", badge.changes_label())))
                .into_any_element(),
        )
    }

    fn mcp_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chat = cx.entity();
        let connected = connected_count(&self.mcp_servers);
        let label = if self.mcp_servers.is_empty() { MCP_BUTTON_LABEL.to_owned() } else { format!("{MCP_BUTTON_LABEL} {connected}/{}", self.mcp_servers.len()) };
        Popover::new("mcp-popover").trigger(Button::new("mcp").ghost().small().label(label)).content(move |_, _, cx| {
            let (servers, theme) = (chat.read(cx).mcp_servers.clone(), cx.theme().clone());
            let rows = servers.into_iter().enumerate().map(|(index, server)| {
                let chat = chat.clone();
                let name = server.name.clone();
                let color = if server.status.is_on() { theme.muted_foreground } else { theme.border };
                v_flex()
                    .id(("mcp-server", index))
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().min_w_0().truncate().text_sm().child(server.name.clone()))
                            .child(div().text_xs().text_color(color).child(server.status.label()))
                            .child(Switch::new(("mcp-toggle", index)).checked(server.status.is_on()).on_change(move |enabled, window, cx| {
                                let name = name.clone();
                                let enabled = *enabled;
                                chat.update(cx, |view, cx| view.toggle_mcp(&name, enabled, window, cx));
                            })),
                    )
                    .children(server.error.map(|error| div().text_xs().text_color(theme.danger).child(error)))
            });
            let empty = servers_empty(chat.read(cx).mcp_servers.is_empty(), theme.muted_foreground);
            v_flex().w(px(MCP_POPOVER_WIDTH)).gap_2().children(empty).children(rows)
        })
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let git = self.git_label(cx);
        let top = h_flex().gap_3().items_center().child(div().font_semibold().child(self.name.clone())).children(git).child(div().flex_1().child(self.run_indicator(cx))).child(self.meter(cx));
        v_flex().gap_2().px_4().py_2().border_b_1().border_color(border).child(top)
    }

    fn pickers(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let claude = !is_opencode(&self.provider);
        h_flex()
            .gap_2()
            .items_center()
            .child(Select::new(&self.provider_select).id("provider").small().w(px(PROVIDER_SELECT_WIDTH)).menu_width(px(MENU_WIDTH)))
            .child(
                Select::new(&self.model_select)
                    .id("model")
                    .small()
                    .placeholder(MODEL_PLACEHOLDER)
                    .search_placeholder(MODEL_SEARCH_PLACEHOLDER)
                    .w(px(HEADER_SELECT_WIDTH))
                    .menu_width(px(MODEL_MENU_WIDTH)),
            )
            .when(claude, |row| row.child(Select::new(&self.effort_select).id("effort").small().w(px(EFFORT_SELECT_WIDTH)).menu_width(px(MENU_WIDTH))))
            .child(Select::new(&self.style_select).id("output-style").small().placeholder(STYLE_PLACEHOLDER).w(px(STYLE_SELECT_WIDTH)).menu_width(px(MENU_WIDTH)))
            .child(Select::new(&self.mode_select).id("permission-mode").small().w(px(MODE_SELECT_WIDTH)).menu_width(px(MENU_WIDTH)))
            .when(claude, |row| row.child(self.mcp_button(cx)))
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
                .child(h_flex().gap_2().items_end().child(message).child(buttons))
                .child(self.pickers(cx)),
        )
    }

    fn transcript_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if self.visible_rows() == 0 {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child(format!("Ask {} about {}", assistant_name(&self.provider), self.name))
                .into_any_element();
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
