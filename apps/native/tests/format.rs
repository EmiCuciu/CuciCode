use cucicode_native::format::{format_cost, format_duration, format_share, relative_age};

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
