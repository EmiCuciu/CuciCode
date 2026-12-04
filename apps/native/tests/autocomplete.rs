use cucicode_native::autocomplete::{
    caret_position, command_items, file_items, filter_entries, insert_mention, mention_query, merge_entries, rank_files, slash_query, step, CommandEntry, CommandKind, MentionQuery, MENU_LIMIT,
};

fn entry(name: &str, description: &str, kind: CommandKind) -> CommandEntry {
    CommandEntry { name: name.to_owned(), description: description.to_owned(), argument_hint: String::new(), kind }
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn the_slash_menu_opens_only_while_the_message_is_one_command_word() {
    assert_eq!(slash_query("/"), Some(""));
    assert_eq!(slash_query("/rev"), Some("rev"));
    assert_eq!(slash_query("/cucicode:build"), Some("cucicode:build"));
    assert_eq!(slash_query("/review now"), None);
    assert_eq!(slash_query("see /review"), None);
    assert_eq!(slash_query(""), None);
}

#[test]
fn names_that_start_with_the_query_come_before_names_or_descriptions_that_contain_it() {
    let entries = vec![
        entry("compact", "Summarise the conversation", CommandKind::Command),
        entry("review", "Review the changes", CommandKind::Command),
        entry("preview", "", CommandKind::Skill),
        entry("init", "Create a CLAUDE.md", CommandKind::Command),
    ];
    let names = |query: &str| filter_entries(&entries, query, MENU_LIMIT).into_iter().map(|found| found.name.as_str()).collect::<Vec<_>>();
    assert_eq!(names("rev"), ["review", "preview"]);
    assert_eq!(names("REV"), ["review", "preview"]);
    assert_eq!(names("summar"), ["compact"]);
    assert_eq!(names("zzz"), Vec::<&str>::new());
    assert_eq!(names("").len(), 4);
    assert_eq!(filter_entries(&entries, "", 2).len(), 2);
}

#[test]
fn what_chat_info_and_system_init_report_is_merged_without_duplicates() {
    let reported =
        vec![entry("compact", "Summarise", CommandKind::Command), CommandEntry { name: "review".into(), description: "Review".into(), argument_hint: "<pr>".into(), kind: CommandKind::Command }];
    let merged = merge_entries(&reported, &strings(&["compact", "review", "cucicode:build"]), &strings(&["cucicode:build", "cucicode:fix"]), &strings(&["Explore", "review"]));
    let shape: Vec<(&str, CommandKind)> = merged.iter().map(|found| (found.name.as_str(), found.kind)).collect();
    assert_eq!(
        shape,
        [
            ("compact", CommandKind::Command),
            ("cucicode:build", CommandKind::Skill),
            ("cucicode:fix", CommandKind::Skill),
            ("Explore", CommandKind::Agent),
            ("review", CommandKind::Command),
            ("review", CommandKind::Agent)
        ]
    );
    assert_eq!(merged.iter().find(|found| found.name == "review" && found.kind == CommandKind::Command).map(|found| found.description.as_str()), Some("Review"));
}

#[test]
fn commands_insert_a_slash_and_agents_an_at_mention() {
    assert_eq!(entry("review", "", CommandKind::Command).insertion(), "/review ");
    assert_eq!(entry("Explore", "", CommandKind::Agent).insertion(), "@agent-Explore ");
    let items = command_items(&[entry("review", "Review the changes", CommandKind::Command)], "re");
    assert_eq!((items[0].label.as_str(), items[0].detail.as_str(), items[0].tag.as_str(), items[0].value.as_str()), ("/review", "Review the changes", "command", "/review "));
}

#[test]
fn an_at_reference_is_found_before_the_caret_and_only_at_a_word_start() {
    assert_eq!(mention_query("look at @src/ma", 15), Some(MentionQuery { start: 8, query: "src/ma".into() }));
    assert_eq!(mention_query("@", 1), Some(MentionQuery { start: 0, query: String::new() }));
    assert_eq!(mention_query("mail me@example.com", 19), None);
    assert_eq!(mention_query("@done and more", 14), None);
    assert_eq!(mention_query("@\"my file", 9), Some(MentionQuery { start: 0, query: "my file".into() }));
    assert_eq!(mention_query("@\"closed\" tail", 14), None);
    assert_eq!(mention_query("see @a and @b", 13), Some(MentionQuery { start: 11, query: "b".into() }));
    assert_eq!(mention_query("no mention", 10), None);
}

#[test]
fn files_rank_by_name_prefix_then_name_then_path_then_letters_in_order() {
    let files = strings(&["docs/main-notes.md", "src/main.rs", "src/domain/model.rs", "README.md", "src/lib.rs", "tests/main_test.rs"]);
    assert_eq!(rank_files(&files, "main", 10), ["src/main.rs", "docs/main-notes.md", "tests/main_test.rs", "src/domain/model.rs"]);
    assert_eq!(rank_files(&files, "domain", 10), ["src/domain/model.rs", "docs/main-notes.md"]);
    assert_eq!(rank_files(&files, "tmt", 10), ["tests/main_test.rs"]);
    assert_eq!(rank_files(&files, "readme", 10), ["README.md"]);
    assert_eq!(rank_files(&files, "", 3).len(), 3);
    assert!(rank_files(&files, "qqq", 10).is_empty());
}

#[test]
fn file_rows_show_the_name_with_its_folder() {
    let items = file_items(&strings(&["src/deep/main.rs", "Cargo.toml"]), "");
    let shape: Vec<(&str, &str, &str)> = items.iter().map(|item| (item.label.as_str(), item.detail.as_str(), item.value.as_str())).collect();
    assert!(shape.contains(&("main.rs", "src/deep", "src/deep/main.rs")));
    assert!(shape.contains(&("Cargo.toml", "", "Cargo.toml")));
}

#[test]
fn choosing_a_file_replaces_the_reference_and_puts_the_caret_after_it() {
    let mention = mention_query("check @ma please", 9).unwrap();
    assert_eq!(insert_mention("check @ma please", &mention, 9, "src/main.rs"), ("check @src/main.rs  please".to_owned(), 19));
    let spaced = mention_query("@my", 3).unwrap();
    assert_eq!(insert_mention("@my", &spaced, 3, "my notes.txt"), ("@\"my notes.txt\" ".to_owned(), 16));
}

#[test]
fn the_highlight_wraps_around_the_menu() {
    assert_eq!(step(0, 3, 1), 1);
    assert_eq!(step(2, 3, 1), 0);
    assert_eq!(step(0, 3, -1), 2);
    assert_eq!(step(0, 0, 1), 0);
}

#[test]
fn the_caret_is_placed_by_line_and_utf16_column() {
    assert_eq!(caret_position("abc", 3), (0, 3));
    assert_eq!(caret_position("ab\ncd", 4), (1, 1));
    assert_eq!(caret_position("Bună\nz", "Bună".len()), (0, 4));
}
