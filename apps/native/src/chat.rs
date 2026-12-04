use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{div, prelude::*, px, Context, Entity, IntoElement, PathPromptOptions, Render, SharedString, Window};

use crate::transcript::{outgoing, Author, Message};

const NO_FILE_CHOSEN: &str = "No file chosen";
const MESSAGE_PLACEHOLDER: &str = "Message Claude";

/// The trial chat screen: a virtual list of Markdown messages, a message box, and a button that opens the system file dialog.
pub struct ChatView {
    messages: Vec<Message>,
    scroller: Entity<MessageScrollerState>,
    input: Entity<InputState>,
    chosen_file: SharedString,
}

impl ChatView {
    pub fn new(messages: Vec<Message>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let count = messages.len();
        let scroller = cx.new(|cx| MessageScrollerState::new(count, cx));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(MESSAGE_PLACEHOLDER));
        cx.subscribe_in(&input, window, |view: &mut Self, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = event {
                view.send(window, cx);
            }
        })
        .detach();
        scroller.update(cx, |state, cx| state.scroll_to_end(cx));
        Self { messages, scroller, input, chosen_file: NO_FILE_CHOSEN.into() }
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn scroller(&self) -> &Entity<MessageScrollerState> {
        &self.scroller
    }

    pub fn chosen_file(&self) -> &SharedString {
        &self.chosen_file
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value();
        let Some(text) = outgoing(&typed) else {
            return;
        };
        self.messages.push(Message::from_user(text));
        self.scroller.update(cx, |state, cx| {
            state.append(1, cx);
            state.scroll_to_end(cx);
        });
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn choose_file(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            view.update(cx, |view, cx| {
                view.chosen_file = path.display().to_string().into();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for ChatView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let messages = self.messages.clone();
        let theme = cx.theme();
        let (user_background, claude_background) = (theme.secondary, theme.background);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                MessageScroller::new("transcript", self.scroller.clone(), move |index, _, _| {
                    let message = &messages[index];
                    let background = if message.author == Author::User { user_background } else { claude_background };
                    div().px_4().py_2().bg(background).child(TextView::markdown(("message", index), message.text.clone()))
                })
                .flex_1(),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .p_2()
                    .items_center()
                    .child(div().flex_1().child(Input::new(&self.input).id("message")))
                    .child(Button::new("send").primary().label("Send").on_click(cx.listener(|view, _, window, cx| view.send(window, cx))))
                    .child(Button::new("choose-file").label("Attach file").on_click(cx.listener(|view, _, _, cx| view.choose_file(cx)))),
            )
            .child(div().px_4().pb_2().text_size(px(12.)).child(self.chosen_file.clone()))
    }
}
