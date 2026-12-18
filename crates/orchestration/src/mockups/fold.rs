//! Folds an imported HTML page into one self-contained mockup: its local stylesheets inlined, its images and fonts as
//! data URIs. The content is untrusted: only files inside the page's own folder are read, nothing is run, and remote
//! references stay as written.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use regex::{Captures, Regex};

use cucicode_core::error::{AppError, AppResult};

use super::{is_page, title_of, BYTES_PER_MEGABYTE, MAX_BYTES};
use crate::base64;

const MAX_IMPORT_DEPTH: usize = 4;
const INDEX_PAGE: &str = "index";
const MIME_TYPES: [(&str, &str); 13] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("svg", "image/svg+xml"),
    ("ico", "image/x-icon"),
    ("bmp", "image/bmp"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
];
const MEDIA_ATTRIBUTES: [&str; 2] = ["src", "poster"];

/// What folding reads: a file's text or bytes, or None for a missing file, one outside the root, or one too big.
pub trait AssetSource {
    fn read_text(&self, path: &Path) -> Option<String>;
    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>>;
}

/// Reads files under one folder only, links resolved so none leads out of it, each up to the size limit.
pub struct FolderSource {
    root: PathBuf,
}

impl FolderSource {
    pub fn new(root: &Path) -> AppResult<Self> {
        Ok(Self { root: root.canonicalize()? })
    }

    fn inside(&self, path: &Path) -> Option<PathBuf> {
        let real = path.canonicalize().ok()?;
        let fits = real.strip_prefix(&self.root).is_ok_and(|rest| !rest.as_os_str().is_empty());
        let metadata = std::fs::metadata(&real).ok()?;
        (fits && metadata.is_file() && metadata.len() <= MAX_BYTES).then_some(real)
    }
}

impl AssetSource for FolderSource {
    fn read_text(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(self.inside(path)?).ok()
    }

    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        std::fs::read(self.inside(path)?).ok()
    }
}

fn pattern(cell: &'static OnceLock<Option<Regex>>, source: &str) -> Option<&'static Regex> {
    cell.get_or_init(|| Regex::new(source).ok()).as_ref()
}

fn scheme_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r"(?i)^(?:[a-z][a-z0-9+.-]*:|/|#)")
}

fn url_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r#"(?i)url\(\s*(?:"([^"]+?)"|'([^']+?)'|([^'")]+?))\s*\)"#)
}

fn import_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r#"(?i)@import\s+(?:url\(\s*)?(?:"([^"'\s;)]+)"|'([^"'\s;)]+)'|([^'")\s;]+))\s*\)?\s*([^;]*);"#)
}

fn link_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r"(?i)<link\b[^>]*>")
}

fn media_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r"(?i)<(?:img|source|video|audio|input|image)\b[^>]*>")
}

fn style_block_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r"(?is)(<style\b[^>]*>)(.*?)(</style>)")
}

fn style_attribute_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r#"(?i)(\sstyle\s*=\s*)(?:"([^"]*)"|'([^']*)')"#)
}

fn closing_style_pattern() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    pattern(&CELL, r"(?i)</style")
}

fn attribute_pattern(name: &str) -> Option<Regex> {
    Regex::new(&format!(r#"(?i)(\s{name}\s*=\s*)(?:"([^"]*)"|'([^']*)')"#)).ok()
}

fn replace_all(regex: Option<&Regex>, text: &str, mut with: impl FnMut(&Captures) -> String) -> String {
    match regex {
        Some(regex) => regex.replace_all(text, |captures: &Captures| with(captures)).into_owned(),
        None => text.to_owned(),
    }
}

fn first_of<'a>(captures: &'a Captures, groups: &[usize]) -> (&'a str, &'static str) {
    const QUOTES: [&str; 3] = ["\"", "'", ""];
    groups.iter().zip(QUOTES).find_map(|(group, quote)| captures.get(*group).map(|found| (found.as_str(), quote))).unwrap_or(("", ""))
}

/// A reference to a file next to the page: not a URL with a scheme, not protocol-relative, not rooted, not a fragment.
pub fn is_local_ref(reference: &str) -> bool {
    let trimmed = reference.trim();
    !trimmed.is_empty() && !scheme_pattern().is_some_and(|regex| regex.is_match(trimmed))
}

fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn bare(reference: &str) -> String {
    let path = reference.trim().split(['?', '#']).next().unwrap_or_default();
    percent_decoded(path).unwrap_or_else(|| path.to_owned())
}

fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// The reference's file under `root`, or None when it points outside it.
pub fn resolve_within(root: &Path, from_dir: &Path, reference: &str) -> Option<PathBuf> {
    if !is_local_ref(reference) {
        return None;
    }
    let path = lexical(&from_dir.join(bare(reference)));
    let fits = path.strip_prefix(lexical(root)).is_ok_and(|rest| !rest.as_os_str().is_empty());
    fits.then_some(path)
}

fn mime_of(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    MIME_TYPES.iter().find(|(known, _)| *known == extension).map(|(_, mime)| *mime)
}

struct Inliner<'a> {
    root: &'a Path,
    source: &'a dyn AssetSource,
}

impl Inliner<'_> {
    fn stylesheet(&self, reference: &str, from_dir: &Path, depth: usize) -> Option<String> {
        let path = resolve_within(self.root, from_dir, reference)?;
        let css = self.source.read_text(&path)?;
        Some(self.css(&css, path.parent().unwrap_or(self.root), depth))
    }

    fn asset(&self, reference: &str, from_dir: &Path) -> Option<String> {
        let path = resolve_within(self.root, from_dir, reference)?;
        let mime = mime_of(&path)?;
        let bytes = self.source.read_bytes(&path)?;
        Some(format!("data:{mime};base64,{}", base64(&bytes)))
    }

    fn css(&self, css: &str, dir: &Path, depth: usize) -> String {
        let imported = replace_all(import_pattern(), css, |captures| {
            let whole = captures.get(0).map(|found| found.as_str()).unwrap_or_default();
            let (reference, _) = first_of(captures, &[1, 2, 3]);
            let media = captures.get(4).map(|found| found.as_str().trim()).unwrap_or_default();
            if !is_local_ref(reference) || depth >= MAX_IMPORT_DEPTH {
                return whole.to_owned();
            }
            match self.stylesheet(reference, dir, depth + 1) {
                Some(inline) if !media.is_empty() => format!("@media {media} {{{inline}}}"),
                Some(inline) => inline,
                None => whole.to_owned(),
            }
        });
        replace_all(url_pattern(), &imported, |captures| {
            let whole = captures.get(0).map(|found| found.as_str()).unwrap_or_default();
            let (reference, quote) = first_of(captures, &[1, 2, 3]);
            match is_local_ref(reference).then(|| self.asset(reference, dir)).flatten() {
                Some(next) => format!("url({quote}{next}{quote})"),
                None => whole.to_owned(),
            }
        })
    }

    fn html(&self, html: &str, dir: &Path) -> String {
        let href = attribute_pattern("href");
        let rel = attribute_pattern("rel");
        let linked = replace_all(link_pattern(), html, |captures| {
            let tag = captures.get(0).map(|found| found.as_str()).unwrap_or_default();
            let Some(target) = attribute(href.as_ref(), tag).filter(|target| is_local_ref(target)) else {
                return tag.to_owned();
            };
            let relation = attribute(rel.as_ref(), tag).unwrap_or_default().to_lowercase();
            let words: Vec<&str> = relation.split_whitespace().collect();
            if words.contains(&"stylesheet") {
                return match self.stylesheet(&target, dir, 1) {
                    Some(inline) => format!("<style>{}</style>", replace_all(closing_style_pattern(), &inline, |_| "<\\/style".to_owned())),
                    None => tag.to_owned(),
                };
            }
            if words.contains(&"icon") {
                if let Some(next) = self.asset(&target, dir) {
                    return set_attribute(href.as_ref(), tag, &next);
                }
            }
            tag.to_owned()
        });
        let media_attributes: Vec<Option<Regex>> = MEDIA_ATTRIBUTES.iter().map(|name| attribute_pattern(name)).collect();
        let with_media = replace_all(media_pattern(), &linked, |captures| {
            let mut tag = captures.get(0).map(|found| found.as_str()).unwrap_or_default().to_owned();
            for regex in &media_attributes {
                if let Some(next) = attribute(regex.as_ref(), &tag).filter(|value| is_local_ref(value)).and_then(|value| self.asset(&value, dir)) {
                    tag = set_attribute(regex.as_ref(), &tag, &next);
                }
            }
            tag
        });
        let with_blocks = replace_all(style_block_pattern(), &with_media, |captures| {
            let part = |group: usize| captures.get(group).map(|found| found.as_str()).unwrap_or_default();
            format!("{}{}{}", part(1), self.css(part(2), dir, 0), part(3))
        });
        replace_all(style_attribute_pattern(), &with_blocks, |captures| {
            let prefix = captures.get(1).map(|found| found.as_str()).unwrap_or_default();
            let (css, quote) = first_of(captures, &[2, 3]);
            format!("{prefix}{quote}{}{quote}", self.css(css, dir, 0))
        })
    }
}

fn attribute(regex: Option<&Regex>, tag: &str) -> Option<String> {
    let captures = regex?.captures(tag)?;
    Some(first_of(&captures, &[2, 3]).0.to_owned())
}

fn set_attribute(regex: Option<&Regex>, tag: &str, value: &str) -> String {
    let Some(regex) = regex else { return tag.to_owned() };
    regex
        .replacen(tag, 1, |captures: &Captures| {
            let prefix = captures.get(1).map(|found| found.as_str()).unwrap_or_default();
            let quote = if captures.get(3).is_some() { "'" } else { "\"" };
            format!("{prefix}{quote}{value}{quote}")
        })
        .into_owned()
}

/// One self-contained document: local CSS, images and fonts under `root` inlined; anything else stays as written.
pub fn fold_html(html: &str, root: &Path, entry_dir: &Path, source: &dyn AssetSource) -> String {
    Inliner { root, source }.html(html, entry_dir)
}

/// An imported page: the folded HTML and a name for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedPage {
    pub html: String,
    pub name: String,
}

fn invalid<T>(message: impl Into<String>) -> AppResult<T> {
    Err(AppError::Invalid(message.into()))
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// An HTML file, or a folder with an `index.html` (or a single page), as one self-contained page named after its
/// title, else the file or folder name.
pub fn read_import(path: &Path) -> AppResult<ImportedPage> {
    let (page, root) = if path.is_dir() {
        let mut pages: Vec<PathBuf> = std::fs::read_dir(path)?.filter_map(Result::ok).map(|entry| entry.path()).filter(|file| file.is_file() && is_page(file)).collect();
        pages.sort();
        let index = pages.iter().find(|page| stem(page).eq_ignore_ascii_case(INDEX_PAGE)).cloned().or_else(|| (pages.len() == 1).then(|| pages[0].clone()));
        match index {
            Some(index) => (index, path.to_path_buf()),
            None if pages.is_empty() => return invalid("That folder has no HTML page."),
            None => return invalid("That folder has several pages and no index.html: pick the page itself."),
        }
    } else if is_page(path) {
        (path.to_path_buf(), path.parent().map(Path::to_path_buf).unwrap_or_default())
    } else {
        return invalid("A mockup is an HTML file (or a folder with one).");
    };
    if std::fs::metadata(&page)?.len() > MAX_BYTES {
        return invalid(format!("That page is over {} MB.", MAX_BYTES / BYTES_PER_MEGABYTE));
    }
    let text = std::fs::read_to_string(&page)?;
    let source = FolderSource::new(&root)?;
    let html = fold_html(&text, &root, page.parent().unwrap_or(&root), &source);
    let title = title_of(&html);
    let name = if !title.is_empty() {
        title
    } else if page == path {
        stem(path)
    } else {
        root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    };
    Ok(ImportedPage { html, name })
}

#[cfg(test)]
#[path = "../../tests/unit/mockups/fold.rs"]
mod tests;
