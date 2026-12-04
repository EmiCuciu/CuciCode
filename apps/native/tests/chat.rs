use std::time::{Duration, Instant};

use cucicode_native::transcript::{sample_transcript, Author, DEFAULT_MESSAGE_COUNT};
use cucicode_native::ChatView;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowHandle, WindowOptions};

const FRAME_BUDGET: Duration = Duration::from_secs(2);

fn open_chat(cx: &mut TestAppContext, count: usize) -> (WindowHandle<Root>, Entity<ChatView>) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(960.), px(720.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..WindowOptions::default() };
        let opened = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| ChatView::new(sample_transcript(count), window, cx)));
        let Some((window, chat)) = opened.ok().and_then(|(window, chat)| Some((window.downcast::<Root>()?, chat))) else {
            unreachable!("the chat window opens inside a gpui-kit Root");
        };
        (window, chat)
    })
}

#[gpui_kit::test]
fn five_thousand_messages_draw_within_the_frame_budget(cx: &mut TestAppContext) {
    let (window, chat) = open_chat(cx, DEFAULT_MESSAGE_COUNT);
    let started = Instant::now();
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
    let first_frame = started.elapsed();
    assert!(first_frame < FRAME_BUDGET, "the first frame took {first_frame:?}");
    cx.read(|cx| {
        assert_eq!(chat.read(cx).scroller().read(cx).item_count(), DEFAULT_MESSAGE_COUNT);
        assert!(chat.read(cx).scroller().read(cx).is_following_tail());
    });
}

#[gpui_kit::test]
fn typed_diacritics_are_sent_and_the_box_clears(cx: &mut TestAppContext) {
    let (window, chat) = open_chat(cx, 10);
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.click("message", cx);
        window.input("Bună, ăâîșț ĂÂÎȘȚ", cx);
        assert_eq!(window.find("message").value(), Some("Bună, ăâîșț ĂÂÎȘȚ"));
        window.press("enter", cx);
    })
    .unwrap();
    cx.read(|cx| {
        let view = chat.read(cx);
        assert_eq!(view.messages().len(), 11);
        let last = &view.messages()[10];
        assert_eq!((last.author, last.text.as_str()), (Author::User, "Bună, ăâîșț ĂÂÎȘȚ"));
        assert_eq!(view.input().read(cx).value().as_ref(), "");
        assert_eq!(view.scroller().read(cx).item_count(), 11);
    });
}

#[gpui_kit::test]
fn the_send_button_ignores_an_empty_box(cx: &mut TestAppContext) {
    let (window, chat) = open_chat(cx, 3);
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.click("message", cx);
        window.input("   ", cx);
        window.click("send", cx);
    })
    .unwrap();
    cx.read(|cx| assert_eq!(chat.read(cx).messages().len(), 3));
}
