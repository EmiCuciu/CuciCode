use std::collections::HashMap;
use std::fs;

use super::*;

struct Fake(HashMap<PathBuf, Vec<u8>>);

impl AssetSource for Fake {
    fn read_text(&self, path: &Path) -> Option<String> {
        self.0.get(path).map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
}

fn root() -> PathBuf {
    PathBuf::from("/site")
}

fn fake() -> Fake {
    let files: [(&str, &[u8]); 5] = [
        ("css/app.css", b"@import 'base.css' screen; .logo { background: url(\"../img/logo.png\") }"),
        ("css/base.css", b"body { font: url(../fonts/a.woff2) }"),
        ("img/logo.png", b"PNG"),
        ("fonts/a.woff2", b"W"),
        ("img/hero.gif", b"GIF"),
    ];
    Fake(files.into_iter().map(|(path, bytes)| (root().join(path), bytes.to_vec())).collect())
}

#[test]
fn tells_local_references_from_urls_rooted_paths_and_fragments() {
    assert!(is_local_ref("img/a.png") && is_local_ref("../a.css"));
    for reference in ["https://x/a.png", "data:image/png;base64,AA", "//cdn/a.css", "/a.css", "#top", "  "] {
        assert!(!is_local_ref(reference), "{reference}");
    }
}

#[test]
fn never_resolves_outside_the_page_folder() {
    assert_eq!(resolve_within(&root(), &root().join("css"), "../img/a%20b.png?v=1"), Some(root().join("img").join("a b.png")));
    assert_eq!(resolve_within(&root(), &root(), "../../etc/passwd"), None);
    assert_eq!(resolve_within(&root(), &root(), "."), None);
}

#[test]
fn folds_stylesheets_images_and_fonts_into_one_page() {
    let html = r#"<html><head><link rel="stylesheet" href="css/app.css"><link rel="icon" href="img/logo.png"><link rel="stylesheet" href="https://cdn/x.css"></head>
<body style='background: url(img/hero.gif)'><img src="img/logo.png" alt=""><img src="missing.png"><style>.a { background: url(img/hero.gif) }</style></body></html>"#;
    let folded = fold_html(html, &root(), &root(), &fake());
    let png = format!("data:image/png;base64,{}", base64(b"PNG"));
    let gif = format!("data:image/gif;base64,{}", base64(b"GIF"));
    let woff = format!("data:font/woff2;base64,{}", base64(b"W"));
    assert!(folded.contains(&format!("<style>@media screen {{body {{ font: url({woff}) }}}} .logo {{ background: url(\"{png}\") }}</style>")), "{folded}");
    assert!(folded.contains(&format!("<link rel=\"icon\" href=\"{png}\">")));
    assert!(folded.contains("href=\"https://cdn/x.css\""));
    assert!(folded.contains(&format!("<img src=\"{png}\" alt=\"\">")));
    assert!(folded.contains("<img src=\"missing.png\">"));
    assert!(folded.contains(&format!("style='background: url({gif})'")));
    assert!(folded.contains(&format!(".a {{ background: url({gif}) }}")));
}

#[test]
fn imports_a_folder_by_its_index_page_named_after_its_title() {
    let dir = std::env::temp_dir().join(format!("cucicode-fold-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("site")).unwrap();
    fs::write(dir.join("site").join("index.html"), "<title>Home page</title><link rel=\"stylesheet\" href=\"a.css\">").unwrap();
    fs::write(dir.join("site").join("about.html"), "<p>about</p>").unwrap();
    fs::write(dir.join("site").join("a.css"), "p{}").unwrap();
    let folder = read_import(&dir.join("site")).unwrap();
    assert_eq!(folder.name, "Home page");
    assert!(folder.html.contains("<style>p{}</style>"));
    assert_eq!(read_import(&dir.join("site").join("about.html")).unwrap().name, "about");
    fs::create_dir_all(dir.join("two")).unwrap();
    fs::write(dir.join("two").join("a.html"), "").unwrap();
    fs::write(dir.join("two").join("b.html"), "").unwrap();
    assert!(read_import(&dir.join("two")).is_err());
    assert!(read_import(&dir.join("site").join("a.css")).is_err());
    let _ = fs::remove_dir_all(dir);
}
