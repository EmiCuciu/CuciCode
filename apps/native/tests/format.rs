use cucicode_native::format::{clip, format_cost, format_duration, format_share, format_size, pluralize, relative_age, shorten};

const NOW: f64 = 1_700_000_000_000.0;
const MINUTE: f64 = 60_000.0;
const HOUR: f64 = 60.0 * MINUTE;
const DAY: f64 = 24.0 * HOUR;

#[test]
fn ages_read_as_the_largest_whole_unit() {
    assert_eq!(relative_age(NOW, NOW - 10_000.0), "just now");
    assert_eq!(relative_age(NOW, NOW - 5.0 * MINUTE), "5m ago");
    assert_eq!(relative_age(NOW, NOW - 3.0 * HOUR - 20.0 * MINUTE), "3h ago");
    assert_eq!(relative_age(NOW, NOW - 2.0 * DAY), "2d ago");
    assert_eq!(relative_age(NOW, NOW - 14.0 * DAY), "2w ago");
    assert_eq!(relative_age(NOW, NOW - 90.0 * DAY), "3mo ago");
    assert_eq!(relative_age(NOW, NOW - 800.0 * DAY), "2y ago");
}

#[test]
fn a_time_in_the_future_is_just_now() {
    assert_eq!(relative_age(NOW, NOW + HOUR), "just now");
}

#[test]
fn costs_keep_four_decimals_below_a_cent() {
    assert_eq!(format_cost(0.0), "$0.00");
    assert_eq!(format_cost(0.0042), "$0.0042");
    assert_eq!(format_cost(1.5), "$1.50");
}

#[test]
fn durations_switch_to_minutes() {
    assert_eq!(format_duration(900.0), "0.9s");
    assert_eq!(format_duration(65_000.0), "1m 05s");
}

#[test]
fn context_shares_are_whole_percentages() {
    assert_eq!(format_share(0.424), "42%");
    assert_eq!(format_share(1.0), "100%");
}

#[test]
fn sizes_read_in_bytes_kilobytes_and_megabytes() {
    assert_eq!(format_size(512), "512 B");
    assert_eq!(format_size(1536), "1.5 KB");
    assert_eq!(format_size(3 * 1024 * 1024), "3.0 MB");
}

#[test]
fn counts_take_a_plural_unless_there_is_one() {
    assert_eq!(pluralize(1, "attachment"), "1 attachment");
    assert_eq!(pluralize(0, "attachment"), "0 attachments");
    assert_eq!(pluralize(3, "file"), "3 files");
}

#[test]
fn text_is_clipped_on_character_boundaries_and_shortened_to_its_first_line() {
    assert_eq!(clip("Bună ziua", 4), ("Bună", true));
    assert_eq!(clip("short", 10), ("short", false));
    assert_eq!(shorten("  first line\nsecond", 40), "first line");
    assert_eq!(shorten("abcdef", 3), "abc…");
}
