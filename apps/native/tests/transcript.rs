use cucicode_native::timeline::Row;
use cucicode_native::transcript::{message_count_from, outgoing, sample_rows, sample_transcript, Author, DEFAULT_MESSAGE_COUNT};

#[test]
fn the_sample_alternates_authors_and_varies_row_height() {
    let messages = sample_transcript(8);
    assert_eq!(messages.len(), 8);
    assert!(messages.iter().step_by(2).all(|message| message.author == Author::User));
    assert!(messages.iter().skip(1).step_by(2).all(|message| message.author == Author::Claude));
    assert!(messages[1].text.contains("```rust"));
    assert!(!messages[3].text.contains("```"));
}

#[test]
fn only_typed_text_is_sent() {
    assert_eq!(outgoing("  salut, ăâîșț \n"), Some("salut, ăâîșț".to_owned()));
    assert_eq!(outgoing(" \n\t"), None);
}

#[test]
fn the_message_count_falls_back_to_the_default() {
    assert_eq!(message_count_from(Some(" 120 ")), 120);
    assert_eq!(message_count_from(Some("many")), DEFAULT_MESSAGE_COUNT);
    assert_eq!(message_count_from(None), DEFAULT_MESSAGE_COUNT);
}

#[test]
fn sample_rows_mix_users_replies_and_tool_calls() {
    let rows = sample_rows(16);
    assert_eq!(rows.len(), 16);
    assert!(matches!(rows[0], Row::User { .. }));
    assert!(matches!(rows[3], Row::Tool { .. }));
    assert!(matches!(rows[5], Row::Assistant { .. }));
}
