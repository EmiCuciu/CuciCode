mod update_support;

use cucicode_native::update::config::{MANIFEST_ASSET, TAG_PREFIX};
use cucicode_native::update::releases::{native_version, newest, parse_releases};
use update_support::release_listing;

#[test]
fn only_native_tags_are_kept_and_the_tauri_releases_are_never_offered() {
    let releases = parse_releases(&release_listing()).unwrap();
    let tags: Vec<&str> = releases.iter().map(|release| release.tag.as_str()).collect();
    assert_eq!(tags, ["native-v0.2.0", "native-v0.10.0"]);
    assert!(releases.iter().all(|release| release.tag.starts_with(TAG_PREFIX)));
}

#[test]
fn drafts_and_unreadable_versions_are_skipped() {
    let releases = parse_releases(&release_listing()).unwrap();
    assert!(releases.iter().all(|release| release.tag != "native-v0.11.0" && release.tag != "native-vbroken"));
}

#[test]
fn the_newest_release_is_the_highest_version_not_the_first_listed() {
    let releases = parse_releases(&release_listing()).unwrap();
    let newest = newest(releases).unwrap();
    assert_eq!(newest.tag, "native-v0.10.0");
    assert_eq!(newest.manifest_url(), Some("https://example.test/native-v0.10.0/latest-native.json"));
}

#[test]
fn a_release_without_the_manifest_has_no_manifest_url_and_no_releases_means_no_newest() {
    let releases = parse_releases(r#"[{ "tag_name": "native-v1.0.0", "draft": false, "assets": [{ "name": "other.txt", "browser_download_url": "https://x.test/other.txt" }] }]"#).unwrap();
    assert_eq!(releases.len(), 1);
    assert!(releases[0].manifest_url().is_none());
    assert_eq!(MANIFEST_ASSET, "latest-native.json");
    assert!(newest(Vec::new()).is_none());
    assert!(parse_releases("{}").is_err());
    assert!(parse_releases("nonsense").is_err());
}

#[test]
fn a_tag_names_a_native_version_only_with_the_native_prefix() {
    assert_eq!(native_version("native-v1.2.3").map(|version| version.to_string()), Some("1.2.3".to_owned()));
    assert!(native_version("v1.2.3").is_none());
    assert!(native_version("1.2.3").is_none());
    assert!(native_version("native-1.2.3").is_none());
    assert!(native_version("native-v").is_none());
}
