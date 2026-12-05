use cucicode_core::claude_cli::{CliScope, PluginAction};
use cucicode_core::toolkit::model::PluginInfo;
use cucicode_native::addons::{addon_state, is_plausible_source, parse_catalog, pinned_source, plugin_id, profile_steps, shipped_catalog, short_commit, toggle_steps, AddonState};

const CATALOG: &str = r#"{
  "addons": [
    { "id": "ponytail", "plugin": "ponytail", "marketplace": "ponytail", "repo": "o/ponytail", "commit": "ebd8654c2c627f721eb8f9c0d1bd4090a29f9e10", "version": "1", "group": "coding", "title": "ponytail" },
    { "id": "caveman", "plugin": "caveman", "marketplace": "caveman", "repo": "o/caveman", "commit": "41d4d9afb04a62a4ced3285326998b44895493b1", "version": "2", "group": "style", "title": "caveman" },
    { "id": "adhd", "plugin": "adhd", "marketplace": "adhd", "repo": "o/adhd", "commit": "08ef2113990e2578f5f3097763211f0d53dc0f87", "version": "3", "group": "style", "title": "adhd" },
    { "title": "no id" }
  ],
  "profiles": [ { "id": "economic", "title": "Economic", "summary": "less", "enabled": ["ponytail", "caveman"] } ]
}"#;

fn plugin(id: &str, enabled: bool) -> PluginInfo {
    PluginInfo { id: id.into(), name: id.into(), marketplace: None, scope: "user".into(), version: None, path: String::new(), enabled }
}

#[test]
fn the_catalog_is_read_and_entries_without_an_id_are_skipped() {
    let catalog = parse_catalog(CATALOG);
    assert_eq!(catalog.addons.len(), 3);
    assert!(catalog.addons[1].is_style);
    assert!(!catalog.addons[0].is_style);
    assert_eq!(catalog.profiles[0].enabled, ["ponytail", "caveman"]);
    assert_eq!(parse_catalog("not json").addons.len(), 0);
}

#[test]
fn the_catalog_the_tauri_app_ships_is_the_one_native_reads() {
    let catalog = shipped_catalog();
    assert!(catalog.addons.iter().any(|addon| addon.id == "caveman"));
    assert!(catalog.addons.iter().all(|addon| addon.commit.len() == 40));
    assert!(!catalog.profiles.is_empty());
}

#[test]
fn installs_are_pinned_to_the_reviewed_commit() {
    let catalog = parse_catalog(CATALOG);
    let addon = &catalog.addons[0];
    assert_eq!(plugin_id(addon), "ponytail@ponytail");
    assert_eq!(pinned_source(addon), "o/ponytail#ebd8654c2c627f721eb8f9c0d1bd4090a29f9e10");
    assert_eq!(short_commit(addon), "ebd8654c2c62");
}

#[test]
fn the_state_follows_the_installed_plugins() {
    let catalog = parse_catalog(CATALOG);
    let addon = &catalog.addons[0];
    assert_eq!(addon_state(addon, &[]), AddonState::Missing);
    assert_eq!(addon_state(addon, &[plugin("ponytail@ponytail", false)]), AddonState::Off);
    assert_eq!(addon_state(addon, &[plugin("ponytail@ponytail", false), plugin("ponytail@ponytail", true)]), AddonState::On);
    assert_eq!(addon_state(addon, &[plugin("other@x", true)]), AddonState::Missing);
}

#[test]
fn turning_a_style_on_turns_the_other_styles_off() {
    let catalog = parse_catalog(CATALOG);
    let plugins = [plugin("caveman@caveman", true), plugin("adhd@adhd", false)];
    let steps = toggle_steps(&catalog, &catalog.addons[2], true, CliScope::User, &plugins);
    assert_eq!(steps.len(), 2);
    assert_eq!((steps[0].action, steps[0].plugin.as_str()), (PluginAction::Enable, "adhd@adhd"));
    assert_eq!((steps[1].action, steps[1].plugin.as_str()), (PluginAction::Disable, "caveman@caveman"));
    let off = toggle_steps(&catalog, &catalog.addons[2], false, CliScope::Local, &plugins);
    assert_eq!(off.len(), 1);
    assert_eq!(off[0].scope, CliScope::Local);
}

#[test]
fn a_profile_turns_its_addons_on_and_the_rest_off_and_reports_the_missing() {
    let catalog = parse_catalog(CATALOG);
    let plugins = [plugin("caveman@caveman", false), plugin("adhd@adhd", true)];
    let (steps, missing) = profile_steps(&catalog, &catalog.profiles[0], CliScope::User, &plugins);
    let summary: Vec<(PluginAction, &str)> = steps.iter().map(|step| (step.action, step.plugin.as_str())).collect();
    assert_eq!(summary, [(PluginAction::Enable, "caveman@caveman"), (PluginAction::Disable, "adhd@adhd")]);
    assert_eq!(missing.iter().map(|addon| addon.id.as_str()).collect::<Vec<_>>(), ["ponytail"]);
}

#[test]
fn a_marketplace_source_must_look_like_one() {
    assert!(is_plausible_source("owner/repo"));
    assert!(is_plausible_source(" https://example.com/x.git "));
    assert!(!is_plausible_source(""));
    assert!(!is_plausible_source("--help"));
    assert!(!is_plausible_source("two words"));
}
