use std::sync::Mutex;

use cucicode_agent::chat::ChatOpen;

use super::*;

fn drafts() -> (Arc<StoryDrafts>, Arc<Mutex<Vec<(String, String)>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let drafts = StoryDrafts::new(Arc::new(move |chat: &str, text: &str| locked(&sink).push((chat.to_owned(), text.to_owned()))));
    (drafts, seen)
}

fn open(chat: &str) -> ChatOpen {
    ChatOpen { chat_id: chat.to_owned(), ..ChatOpen::default() }
}

#[test]
fn only_chats_opened_for_stories_get_the_tools() {
    let (drafts, _) = drafts();
    let provider = drafts.provider();
    assert!(provider(&open("a"), &json!({})).is_none());
    assert!(provider(&open("a"), &json!({ "storyWriter": true })).is_some_and(|server| server.name() == STORY_SERVER));
}

#[tokio::test]
async fn the_agent_reads_and_replaces_the_screen_document() {
    let (drafts, seen) = drafts();
    drafts.set("a", "## S1 First\n\nBody\n");
    let Some(server) = drafts.provider()(&open("a"), &json!({ "storyWriter": true })) else {
        return;
    };
    assert!(server.take_context().is_some_and(|brief| brief.contains("write_draft")));
    assert!(server.take_context().is_none());
    assert!(server.call(READ_DRAFT, json!({}), StopSignal::never()).await.text.contains("S1 First"));
    let answer = server.call(WRITE_DRAFT, json!({ "text": "## S1\n" }), StopSignal::never()).await;
    assert!(answer.text.contains("line 1"));
    assert_eq!(drafts.get("a"), "## S1\n");
    assert_eq!(locked(&seen).as_slice(), [("a".to_owned(), "## S1\n".to_owned())]);
    assert!(server.call(WRITE_DRAFT, json!({}), StopSignal::never()).await.is_error);
}

#[test]
fn the_first_provider_that_offers_tools_wins() {
    let (drafts, _) = drafts();
    let none: ToolProvider = Arc::new(|_, _| None);
    let combined = first_provider(vec![none, drafts.provider()]);
    assert!(combined(&open("a"), &json!({ "storyWriter": true })).is_some());
    assert!(combined(&open("a"), &json!({})).is_none());
}
