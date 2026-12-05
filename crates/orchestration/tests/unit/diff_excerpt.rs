use super::*;

const DIFF: &str = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n";

#[test]
fn focuses_the_line_inside_a_hunk() {
    let excerpt = diff_excerpt(DIFF, 3, 30).unwrap();
    assert!(excerpt.in_diff);
    assert_eq!(excerpt.lines.len(), 4);
    assert_eq!(excerpt.focus, 2);
}

#[test]
fn clips_to_the_lines_around_the_focus() {
    let excerpt = diff_excerpt(DIFF, 3, 1).unwrap();
    assert_eq!((excerpt.lines.len(), excerpt.focus), (3, 1));
}

#[test]
fn marks_a_line_outside_every_hunk_and_ignores_line_zero() {
    let excerpt = diff_excerpt(DIFF, 40, 30).unwrap();
    assert!(!excerpt.in_diff);
    assert!(excerpt.lines.is_empty());
    assert_eq!(excerpt.focus, -1);
    assert!(diff_excerpt(DIFF, 0, 30).is_none());
}
