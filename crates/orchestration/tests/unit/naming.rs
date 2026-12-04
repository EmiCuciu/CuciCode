use super::*;
use serde_json::json;

fn keys(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn names_a_branch_after_the_ticket_and_the_first_words() {
    assert_eq!(branch_name(Some("NEX-142"), "Export orders to CSV for finance now", None), "feature/NEX-142-export-orders-to-csv-for-finance");
    assert_eq!(branch_name(Some("142"), "Export orders", None), "feature/NEX-142-export-orders");
}

#[test]
fn keeps_the_tickets_own_key_when_it_is_written_before_the_number() {
    let naming = Naming { ticket: Some("feature/NEX-{ticket}-{slug}".to_owned()), no_ticket: None };
    assert_eq!(branch_name(Some("WEB-12"), "Fix it", Some(&naming)), "feature/WEB-12-fix-it");
}

#[test]
fn falls_back_to_chore_without_a_ticket_and_to_a_default_slug_without_words() {
    assert_eq!(branch_name(None, "Tidy up", None), "chore/tidy-up");
    assert!(branch_name(None, "!!!", None).starts_with("chore/"));
}

#[test]
fn names_the_chat_after_the_ticket_and_the_pipeline() {
    let inputs = json!({ "ticket": " NEX-9 " }).as_object().cloned().unwrap();
    assert_eq!(chat_title("Ship a ticket", &inputs), "NEX-9 · Ship a ticket");
    assert_eq!(chat_title("Ship a ticket", &Map::new()), "Ship a ticket");
}

#[test]
fn reads_a_script_result_from_the_whole_output_or_its_last_line() {
    let (shown, result) = script_result("{\"a\":1}");
    assert_eq!((shown.as_str(), result.unwrap()["a"].clone()), ("{\"a\":1}", json!(1)));
    let (shown, result) = script_result("done\n{\"a\":2}");
    assert_eq!((shown.as_str(), result.unwrap()["a"].clone()), ("done", json!(2)));
    let (shown, result) = script_result("plain");
    assert_eq!((shown.as_str(), result), ("plain", None));
}

#[test]
fn finds_the_last_result_in_the_text_that_has_every_key() {
    let text = "Plan.\n```json\n{\"title\":\"A\",\"components\":[]}\n```\nlater\n```json\n{\"title\":\"B\"}\n```";
    assert_eq!(result_in_text(text, &keys(&["title", "components"])).unwrap()["title"], json!("A"));
    assert_eq!(result_in_text(text, &keys(&["title"])).unwrap()["title"], json!("B"));
    assert!(result_in_text("nothing here", &keys(&["title"])).is_none());
    assert_eq!(result_in_text("done\n{\"title\":\"C\"}", &keys(&["title"])).unwrap()["title"], json!("C"));
}
