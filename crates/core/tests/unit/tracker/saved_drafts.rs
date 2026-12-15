use super::*;

#[test]
fn saved_tabs_come_back_and_an_empty_save_removes_the_file() {
    let folder = std::env::temp_dir().join(format!("cucicode-saved-drafts-{}", std::process::id()));
    let file = folder.join("drafts.json");
    assert!(load(&file).unwrap().is_empty());
    save(&file, &["## S1 First".to_owned(), "  ".to_owned(), "## S2 Second".to_owned()]).unwrap();
    assert_eq!(load(&file).unwrap(), vec!["## S1 First".to_owned(), "## S2 Second".to_owned()]);
    save(&file, &[" ".to_owned()]).unwrap();
    assert!(!file.exists());
    save(&file, &[]).unwrap();
    std::fs::remove_dir_all(&folder).ok();
}
