use cucicode_native::chat::Choice;
use gpui_kit::component::select::SelectItem;

fn choice(title: &str) -> Choice {
    Choice { value: title.to_owned(), title: title.to_owned().into() }
}

#[test]
fn a_blank_query_matches_every_choice() {
    assert!(choice("Claude · Opus").matches(""));
    assert!(choice("Claude · Opus").matches("  "));
}

#[test]
fn every_word_must_appear_in_the_title_in_any_order_and_case() {
    let model = choice("NVIDIA NIM · Nemotron 3 Ultra");
    assert!(model.matches("nemo ULTRA"));
    assert!(model.matches("nim"));
    assert!(!model.matches("nemotron kimi"));
}

#[test]
fn the_provider_part_of_the_title_is_searchable() {
    assert!(choice("OpenCode · free · Google / Gemini 3.1 Pro Preview").matches("google pro"));
}
