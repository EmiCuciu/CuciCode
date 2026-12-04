use super::*;

#[test]
fn keeps_a_split_multibyte_character_for_the_next_chunk() {
    let mut chunker = Utf8Chunker::default();
    let bytes = "é✓".as_bytes();
    assert_eq!(chunker.push(&bytes[..1]), "");
    assert_eq!(chunker.push(&bytes[1..3]), "é");
    assert_eq!(chunker.push(&bytes[3..]), "✓");
    assert_eq!(chunker.push(b"plain"), "plain");
}

#[test]
fn replaces_invalid_bytes_instead_of_stalling() {
    let mut chunker = Utf8Chunker::default();
    assert_eq!(chunker.push(&[b'a', 0xff, b'b']), "a\u{fffd}b");
    assert_eq!(chunker.push(b"c"), "c");
}

#[test]
fn clamps_a_tiny_size_to_the_minimum() {
    let clamped = size(1, 1);
    assert_eq!((clamped.cols, clamped.rows), (MIN_COLS, MIN_ROWS));
    let kept = size(120, 40);
    assert_eq!((kept.cols, kept.rows), (120, 40));
}
