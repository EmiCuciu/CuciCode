mod update_support;

use cucicode_native::update::manifest::parse_version;
use cucicode_native::update::status::{percent, UpdateStatus};
use cucicode_native::update::AvailableUpdate;

fn update() -> AvailableUpdate {
    AvailableUpdate { version: parse_version("0.2.0").unwrap(), notes: None, url: "https://example.test/setup.exe".to_owned(), signature: "c2ln".to_owned() }
}

#[test]
fn download_progress_is_a_whole_percent_and_unknown_without_a_total() {
    assert_eq!(percent(0, Some(200)), Some(0));
    assert_eq!(percent(50, Some(200)), Some(25));
    assert_eq!(percent(200, Some(200)), Some(100));
    assert_eq!(percent(500, Some(200)), Some(100));
    assert_eq!(percent(50, Some(0)), None);
    assert_eq!(percent(50, None), None);
    assert_eq!(percent(u64::MAX, Some(u64::MAX)), Some(100));
}

#[test]
fn the_label_says_what_the_person_can_do_next() {
    assert_eq!(UpdateStatus::Idle.label(), "");
    assert_eq!(UpdateStatus::Checking.label(), "Checking for updates…");
    assert_eq!(UpdateStatus::UpToDate.label(), "You are up to date");
    assert_eq!(UpdateStatus::Available(update()).label(), "Update available v0.2.0");
    assert_eq!(UpdateStatus::Downloading { update: update(), received: 30, total: Some(60) }.label(), "Downloading v0.2.0 50%");
    assert_eq!(UpdateStatus::Downloading { update: update(), received: 30, total: None }.label(), "Downloading v0.2.0…");
    assert_eq!(UpdateStatus::Verifying(update()).label(), "Verifying v0.2.0…");
    assert_eq!(UpdateStatus::Failed("offline".to_owned()).label(), "Update failed: offline");
}

#[test]
fn a_check_or_a_download_in_progress_blocks_another() {
    assert!(UpdateStatus::Checking.is_busy());
    assert!(UpdateStatus::Downloading { update: update(), received: 0, total: None }.is_busy());
    assert!(UpdateStatus::Verifying(update()).is_busy());
    assert!(!UpdateStatus::Idle.is_busy());
    assert!(!UpdateStatus::UpToDate.is_busy());
    assert!(!UpdateStatus::Available(update()).is_busy());
    assert!(!UpdateStatus::Failed(String::new()).is_busy());
}
