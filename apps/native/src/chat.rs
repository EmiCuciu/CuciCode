//! The chat screen: header with model, permission mode, context and cost, the virtualized transcript, and the composer.
//! One [`ChatView`] belongs to one chat id and keeps that chat's [`Transcript`]; the app routes engine events to it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use cucicode_agent::events::TimelineEvent;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Icon, IconName, IndexPath, Sizable, StyledExt, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Entity, IntoElement, Render, SharedString, Window};
use serde_json::{json, Value};

use crate::bridge::Bridge;
use crate::format::{format_cost, format_share};
use crate::info::{parse_context, parse_history, parse_models, pick_model, ModelChoice};
use crate::question::{self, Question};
use crate::rows::render_row;
use crate::timeline::{RunState, Transcript};
use crate::transcript::outgoing;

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
const FULL_PERCENT: f64 = 100.0;
const DEFAULT_PERMISSION_MODE: &str = "default";
const WORKING_LABEL: &str = "Working…";
const STARTING_LABEL: &str = "Starting Claude Code…";
const WAITING_LABEL: &str = "Waiting for you";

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

/// The chat screen of one project.
pub struct ChatView {
    chat_id: String,
    cwd: String,
    name: SharedString,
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
    pending: Vec<String>,
    had_draft: bool,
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
        cx.subscribe_in(&input, window, |view: &mut Self, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = event {
                view.send(window, cx);
            }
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
        Self {
            chat_id,
            cwd,
            name: name.into(),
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
            pending: Vec::new(),
            had_draft: false,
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

    /// The chat id the engine knows this chat by.
    pub fn chat_id(&self) -> &str {
        &self.chat_id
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
        self.pending.clear();
        self.reset_transcript(Transcript::default(), cx);
        self.open(None, window, cx);
    }

    /// Shows a stored session and continues it.
    pub fn resume(&mut self, session_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pending.clear();
        self.open_generation += 1;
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
                    for text in std::mem::take(&mut view.pending) {
                        view.transmit(text, window, cx);
                    }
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

    fn transmit(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.call_reporting("chat.send", json!({ "chatId": self.chat_id, "text": text }), window, cx);
    }

    /// Sends what is typed when Claude is idle; whitespace alone is not sent.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.transcript.run_state != RunState::Idle {
            return;
        }
        let typed = self.input.read(cx).value();
        let Some(text) = outgoing(&typed) else {
            return;
        };
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        match self.link {
            Link::Open => self.transmit(text, window, cx),
            Link::Opening => self.pending.push(text),
            Link::Closed | Link::Failed => {
                self.pending.push(text);
                self.open(None, window, cx);
            }
        }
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

    /// Folds an engine event into the transcript and keeps the scroller in step.
    pub fn apply_event(&mut self, event: TimelineEvent, window: &mut Window, cx: &mut Context<Self>) {
        let turn_ended = matches!(event, TimelineEvent::Result { .. });
        self.transcript.apply(event);
        self.sync_scroller(cx);
        if turn_ended {
            self.refresh_info(window, cx);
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

    fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.transcript.run_state != RunState::Idle;
        let action = if running {
            Button::new("stop").danger().icon(Icon::new(IconName::Square)).label("Stop").on_click(cx.listener(|view, _, window, cx| view.stop(window, cx)))
        } else {
            Button::new("send").primary().icon(Icon::new(IconName::ArrowUp)).label("Send").on_click(cx.listener(|view, _, window, cx| view.send(window, cx)))
        };
        h_flex().gap_2().p_3().items_end().justify_center().child(
            h_flex()
                .w_full()
                .max_w(px(CONTENT_WIDTH))
                .gap_2()
                .items_end()
                .child(
                    div()
                        .id("message")
                        .test_support()
                        .flex_1()
                        .on_click(cx.listener(|view, _, window, cx| view.input.update(cx, |input, cx| input.focus(window, cx))))
                        .child(Textarea::new(&self.input).aria_label(MESSAGE_PLACEHOLDER)),
                )
                .child(action),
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
        let (background, foreground) = (theme.background, theme.foreground);
        let transcript = self.transcript_view(cx);
        v_flex().size_full().bg(background).text_color(foreground).child(self.header(cx)).child(transcript).child(self.composer(cx))
    }
}
