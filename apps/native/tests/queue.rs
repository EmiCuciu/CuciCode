use cucicode_native::attachments::PendingAttachment;
use cucicode_native::queue::{MessageQueue, QueuedMessage, QUEUE_LIMIT};

fn message(text: &str) -> QueuedMessage {
    QueuedMessage { text: text.to_owned(), attachments: Vec::new() }
}

#[test]
fn messages_go_out_in_the_order_they_were_queued() {
    let mut queue = MessageQueue::default();
    assert!(queue.push(message("first")));
    assert!(queue.push(message("second")));
    assert!(queue.push(message("third")));
    assert_eq!(queue.len(), 3);
    assert_eq!(queue.pop_front().map(|next| next.text), Some("first".to_owned()));
    assert_eq!(queue.pop_front().map(|next| next.text), Some("second".to_owned()));
    assert_eq!(queue.pop_front().map(|next| next.text), Some("third".to_owned()));
    assert!(queue.pop_front().is_none());
    assert!(queue.is_empty());
}

#[test]
fn a_queued_message_can_be_removed_without_disturbing_the_others() {
    let mut queue = MessageQueue::default();
    for text in ["a", "b", "c"] {
        queue.push(message(text));
    }
    assert_eq!(queue.remove(1).map(|removed| removed.text), Some("b".to_owned()));
    assert!(queue.remove(5).is_none());
    let left: Vec<&str> = queue.iter().map(|queued| queued.text.as_str()).collect();
    assert_eq!(left, ["a", "c"]);
    queue.clear();
    assert!(queue.is_empty());
}

#[test]
fn the_queue_refuses_messages_past_its_limit() {
    let mut queue = MessageQueue::default();
    for number in 0..QUEUE_LIMIT {
        assert!(queue.push(message(&number.to_string())));
    }
    assert!(!queue.push(message("one too many")));
    assert_eq!(queue.len(), QUEUE_LIMIT);
}

#[test]
fn the_preview_is_the_first_line_cut_short_and_names_attachment_only_messages() {
    assert_eq!(message("first line\nsecond line").preview(), "first line");
    assert!(message(&"x".repeat(500)).preview().ends_with('…'));
    let only_files = QueuedMessage { text: String::new(), attachments: vec![PendingAttachment::from_bytes("a.txt", "text/plain", b"hi")] };
    assert_eq!(only_files.preview(), "(attachments only)");
}
