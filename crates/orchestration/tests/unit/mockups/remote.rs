use super::*;

const LINK: &str = "https://bitbucket.org/team/tech-community-docu/src/main/design/mockups/";

#[test]
fn reads_a_bitbucket_folder_link() {
    let link = parse_link(LINK).unwrap();
    assert_eq!((link.workspace.as_str(), link.repo.as_str(), link.branch.as_deref()), ("team", "tech-community-docu", Some("main")));
    assert_eq!(link.folder, ["design", "mockups"]);
    assert_eq!(link.clone_url(), "https://bitbucket.org/team/tech-community-docu.git");
    assert_eq!(link.ssh_url(), "git@ssh.bitbucket.org:team/tech-community-docu.git");
    let plain = parse_link("https://bitbucket.org/team/designs.git").unwrap();
    assert_eq!((plain.repo.as_str(), plain.branch, plain.folder.len()), ("designs", None, 0));
    assert_eq!(parse_link("https://github.com/o/r/tree/dev/x").unwrap().ssh_url(), "git@github.com:o/r.git");
    assert!(parse_link("https://bitbucket.org/team/docs/src/main/../x").is_none());
    assert!(parse_link("https://bitbucket.org/team").is_none());
    assert!(parse_link("C:/work/docs").is_none());
}

#[test]
fn tells_links_from_folders() {
    assert!(is_repo_link(LINK) && is_repo_link(" git@ssh.bitbucket.org:team/docs.git"));
    assert!(!is_repo_link("/Users/me/docs") && !is_repo_link("C:\\work\\docs"));
    assert!(same_folder(Some(LINK), Some("https://bitbucket.org/team/tech-community-docu/src/main/design/mockups")));
    assert!(!same_folder(Some(LINK), Some("https://bitbucket.org/team/tech-community-docu/src/dev/design/mockups")));
    assert!(!same_folder(Some("/w/docs"), Some("/w/docs")));
}

#[test]
fn keeps_one_checkout_per_link_and_kind() {
    let root = PathBuf::from("/data/mockup-repos");
    let location = RemoteFolder::new(LINK, FolderKind::Location, &root).unwrap();
    let import = RemoteFolder::new(LINK, FolderKind::Import, &root).unwrap();
    assert_ne!(location.checkout, import.checkout);
    assert_eq!(location.checkout.parent(), Some(root.as_path()));
    assert_eq!(location.dir, location.checkout.join("design").join("mockups"));
    assert_eq!(location.label, "tech-community-docu/design/mockups");
    assert_eq!(RemoteFolder::new(LINK, FolderKind::Location, &root).unwrap().checkout, location.checkout);
}

#[test]
fn lists_unpublished_paths_inside_the_folder() {
    let output = " M design/mockups/tabs.html\n?? design/mockups/new page.html\nR  design/mockups/a.html -> design/mockups/b.html\n?? \"design/mockups/q\u{e9}.html\"\n";
    assert_eq!(porcelain_paths(output, "design/mockups"), ["tabs.html", "new page.html", "b.html", "qé.html"]);
    assert_eq!(porcelain_paths(" M tabs.html\n", ""), ["tabs.html"]);
}
