//! Reads and writes Claude Code's stored sessions, the Rust twin of the Agent SDK's `listSessions`,
//! `getSessionMessages`, `renameSession`, `deleteSession` and `forkSession`.
//!
//! A session is a JSONL transcript at `<config dir>/projects/<folder from the project path>/<sessionId>.jsonl`.
//! Not ported: git worktree sessions, Windows drive-letter spelling variants, compaction relinking of preserved
//! segments, the queued-command rewrite of attachments, and the fork-only side records (content replacements,
//! data flow, derived-from).

use crate::events::SessionSummary;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const CONFIG_DIR_VARIABLE: &str = "CLAUDE_CONFIG_DIR";
const DEFAULT_CONFIG_FOLDER: &str = ".claude";
const PROJECTS_FOLDER: &str = "projects";
const TRANSCRIPT_EXTENSION: &str = ".jsonl";
const FOLDER_NAME_LIMIT: usize = 200;
const EDGE_BYTES: u64 = 65536;
const PROMPT_LIMIT: usize = 200;
const TRANSCRIPT_TYPES: [&str; 5] = ["user", "assistant", "attachment", "system", "progress"];
const FORK_TITLE_SUFFIX: &str = " (fork)";
const FORK_TITLE_FALLBACK: &str = "Forked session";
const VERBATIM_PREFIX: &str = r"\\?\";
const UNC_VERBATIM_PREFIX: &str = r"\\?\UNC\";
const FORK_RESET_KEYS: [&str; 7] = ["teamName", "agentName", "sessionKind", "slug", "sourceToolAssistantUUID", "summarizedTurnPromptUuids", "droppedPromptUuids"];

/// The folder Claude Code keeps every project's sessions under, honouring `CLAUDE_CONFIG_DIR`.
pub fn projects_root() -> Option<PathBuf> {
    let base = match std::env::var_os(CONFIG_DIR_VARIABLE) {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => dirs::home_dir()?.join(DEFAULT_CONFIG_FOLDER),
    };
    Some(base.join(PROJECTS_FOLDER))
}

/// The stored sessions of a project, newest first, at most `limit` of them when it is above zero.
pub fn list_sessions(root: &Path, cwd: &Path, limit: Option<usize>) -> io::Result<Vec<SessionSummary>> {
    let mut newest: HashMap<String, SessionSummary> = HashMap::new();
    for dir in project_dirs(root, cwd) {
        let Ok(files) = fs::read_dir(&dir) else { continue };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(TRANSCRIPT_EXTENSION).filter(|id| is_session_id(id)) else { continue };
            let Some(summary) = summarize(&file.path(), id) else { continue };
            match newest.get(id) {
                Some(known) if known.last_modified >= summary.last_modified => {}
                _ => {
                    newest.insert(id.to_string(), summary);
                }
            }
        }
    }
    let mut sessions: Vec<SessionSummary> = newest.into_values().collect();
    sessions.sort_by(|a, b| b.last_modified.total_cmp(&a.last_modified).then_with(|| b.session_id.cmp(&a.session_id)));
    if let Some(limit) = limit.filter(|limit| *limit > 0) {
        sessions.truncate(limit);
    }
    Ok(sessions)
}

/// The messages of a session as `getSessionMessages` yields them: the conversation along the parent chain of the
/// latest leaf, without sidechains, meta and system entries. An unknown or malformed id gives an empty list.
pub fn session_messages(root: &Path, cwd: &Path, session_id: &str) -> io::Result<Vec<Value>> {
    if !is_session_id(session_id) {
        return Ok(Vec::new());
    }
    let Some(path) = find_transcript(root, cwd, session_id) else { return Ok(Vec::new()) };
    let entries = parse_entries(&fs::read(path)?);
    Ok(conversation(&entries))
}

/// Gives a session a title by appending a `custom-title` entry to its transcript.
pub fn rename_session(root: &Path, cwd: &Path, session_id: &str, title: &str) -> io::Result<()> {
    ensure_session_id(session_id)?;
    let title = title.trim();
    if title.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "title must be non-empty"));
    }
    let path = existing_transcript(root, cwd, session_id)?;
    let line = format!("{}\n", json!({ "type": "custom-title", "customTitle": title, "sessionId": session_id }));
    OpenOptions::new().append(true).open(path)?.write_all(line.as_bytes())
}

/// Removes a session's transcript and its sidecar folder.
pub fn delete_session(root: &Path, cwd: &Path, session_id: &str) -> io::Result<()> {
    ensure_session_id(session_id)?;
    let path = existing_transcript(root, cwd, session_id)?;
    fs::remove_file(&path)?;
    match fs::remove_dir_all(path.with_extension("")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Copies a session into a new one with fresh message ids and a `(fork)` title; returns the new session id.
/// With `up_to_message_id` the copy ends with that message (the SDK's `forkSession` option `upToMessageId`).
pub fn fork_session(root: &Path, cwd: &Path, session_id: &str, up_to_message_id: Option<&str>) -> io::Result<String> {
    ensure_session_id(session_id)?;
    let path = existing_transcript(root, cwd, session_id)?;
    let bytes = fs::read(&path)?;
    let mut transcript: Vec<Value> = parse_entries(&bytes).into_iter().filter(|entry| !truthy(entry, "isSidechain")).collect();
    if let Some(message_id) = up_to_message_id {
        let position = transcript
            .iter()
            .position(|entry| text_field(entry, "uuid") == Some(message_id))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("Message {message_id} not found in session {session_id}")))?;
        transcript.truncate(position + 1);
    }
    let forked_id = uuid::Uuid::new_v4().to_string();
    let now = now_iso();
    let mut lines = fork_entries(&transcript, session_id, &forked_id, &now)?;
    let title = fork_title(&bytes);
    lines.push(json!({ "type": "custom-title", "sessionId": forked_id, "customTitle": title, "uuid": uuid::Uuid::new_v4().to_string(), "timestamp": now }));
    let mut text = String::new();
    for line in &lines {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    let target = path.with_file_name(format!("{forked_id}{TRANSCRIPT_EXTENSION}"));
    write_new_file(&target, text.as_bytes())?;
    Ok(forked_id)
}

fn write_new_file(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(target)?.write_all(bytes)
}

fn not_found(session_id: &str, cwd: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("Session {session_id} not found in project directory for {}", cwd.display()))
}

fn ensure_session_id(session_id: &str) -> io::Result<()> {
    if is_session_id(session_id) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Invalid sessionId: {session_id}")))
    }
}

fn is_session_id(id: &str) -> bool {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let parts: Vec<&str> = id.split('-').collect();
    parts.len() == GROUPS.len() && parts.iter().zip(GROUPS).all(|(part, len)| part.len() == len && part.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn existing_transcript(root: &Path, cwd: &Path, session_id: &str) -> io::Result<PathBuf> {
    find_transcript(root, cwd, session_id).ok_or_else(|| not_found(session_id, cwd))
}

fn find_transcript(root: &Path, cwd: &Path, session_id: &str) -> Option<PathBuf> {
    project_dirs(root, cwd).into_iter().map(|dir| dir.join(format!("{session_id}{TRANSCRIPT_EXTENSION}"))).find(|path| fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0))
}

fn project_folder_name(path: &str) -> String {
    let units: Vec<u16> = path.encode_utf16().collect();
    let sanitized: String = units.iter().map(|&unit| if unit < 128 && (unit as u8).is_ascii_alphanumeric() { unit as u8 as char } else { '-' }).collect();
    if units.len() <= FOLDER_NAME_LIMIT {
        return sanitized;
    }
    let hash = units.iter().fold(0i32, |hash, &unit| hash.wrapping_shl(5).wrapping_sub(hash).wrapping_add(i32::from(unit)));
    format!("{}-{}", &sanitized[..FOLDER_NAME_LIMIT], base36(i64::from(hash).unsigned_abs()))
}

fn base36(mut number: u64) -> String {
    if number == 0 {
        return "0".to_string();
    }
    let mut digits = Vec::new();
    while number > 0 {
        digits.push(char::from_digit((number % 36) as u32, 36).unwrap_or('0'));
        number /= 36;
    }
    digits.iter().rev().collect()
}

fn resolved_path(cwd: &Path) -> String {
    let resolved = fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf()).to_string_lossy().into_owned();
    if let Some(rest) = resolved.strip_prefix(UNC_VERBATIM_PREFIX) {
        format!(r"\\{rest}")
    } else {
        resolved.strip_prefix(VERBATIM_PREFIX).map(str::to_string).unwrap_or(resolved)
    }
}

/// The folder under `root` where Claude Code keeps the transcripts of the project at `cwd`.
pub fn session_folder(root: &Path, cwd: &Path) -> PathBuf {
    root.join(project_folder_name(&resolved_path(cwd)))
}

fn project_dirs(root: &Path, cwd: &Path) -> Vec<PathBuf> {
    let name = project_folder_name(&resolved_path(cwd));
    let exact = root.join(&name);
    let mut dirs = Vec::new();
    if exact.is_dir() {
        dirs.push(exact.clone());
    }
    if name.len() > FOLDER_NAME_LIMIT {
        let fold = |text: &str| if cfg!(windows) { text.to_lowercase() } else { text.to_string() };
        let prefix = fold(&format!("{}-", &name[..FOLDER_NAME_LIMIT]));
        let siblings = fs::read_dir(root).into_iter().flatten().flatten();
        for sibling in siblings {
            let path = sibling.path();
            if path.is_dir() && path != exact && fold(&sibling.file_name().to_string_lossy()).starts_with(&prefix) {
                dirs.push(path);
            }
        }
    }
    dirs
}

fn truthy(entry: &Value, key: &str) -> bool {
    match entry.get(key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|number| number != 0.0),
        Some(Value::Array(_) | Value::Object(_)) => true,
        _ => false,
    }
}

fn text_field<'a>(entry: &'a Value, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Value::as_str)
}

fn summarize(path: &Path, id: &str) -> Option<SessionSummary> {
    let (head, tail, size, modified) = read_edges(path)?;
    let first_line = head.split('\n').next().unwrap_or_default();
    if first_line.contains("\"isSidechain\":true") || first_line.contains("\"isSidechain\": true") {
        return None;
    }
    let custom_title = [(&tail, "custom-title"), (&head, "custom-title"), (&tail, "ai-title"), (&head, "ai-title")]
        .into_iter()
        .filter_map(|(text, kind)| last_typed_string(text, kind))
        .find(|title| !title.is_empty());
    let first_prompt = first_prompt(&head).map(|prompt| crate::chat::without_handoff(&prompt).to_owned()).filter(|prompt| !prompt.is_empty());
    let summary = custom_title
        .clone()
        .or_else(|| last_string(&tail, "lastPrompt", None).map(|text| crate::chat::without_handoff(&text).to_owned()).filter(|text| !text.is_empty()))
        .or_else(|| last_string(&tail, "summary", None).filter(|text| !text.is_empty()))
        .or_else(|| first_prompt.clone())
        .or_else(|| attachment_prompt(&head).map(str::to_string))?;
    let created_at = first_raw_string(&head, "timestamp").and_then(|stamp| parse_iso_millis(&stamp)).map(|millis| millis as f64);
    let git_branch = last_raw_string(&tail, "gitBranch").or_else(|| first_raw_string(&head, "gitBranch")).filter(|branch| !branch.is_empty());
    Some(SessionSummary { session_id: id.to_string(), title: summary, first_prompt, last_modified: modified as f64, created_at, git_branch, file_size: Some(size as f64), provider: None })
}

fn read_edges(path: &Path) -> Option<(String, String, u64, i64)> {
    let mut file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut head = Vec::new();
    (&mut file).take(EDGE_BYTES).read_to_end(&mut head).ok()?;
    if head.is_empty() {
        return None;
    }
    let tail = if meta.len() > EDGE_BYTES {
        file.seek(SeekFrom::Start(meta.len() - EDGE_BYTES)).ok()?;
        let mut bytes = Vec::new();
        (&mut file).take(EDGE_BYTES).read_to_end(&mut bytes).ok()?;
        bytes
    } else {
        head.clone()
    };
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).map_or(0, |elapsed| ((elapsed.as_nanos() + 500_000) / 1_000_000) as i64);
    Some((String::from_utf8_lossy(&head).into_owned(), String::from_utf8_lossy(&tail).into_owned(), meta.len(), modified))
}

fn string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'"' => return Some(index),
            _ => index += 1,
        }
    }
    None
}

fn unescape(raw: &str) -> String {
    if raw.contains('\\') {
        serde_json::from_str::<String>(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_string())
    } else {
        raw.to_string()
    }
}

fn raw_patterns(key: &str) -> [String; 2] {
    [format!("\"{key}\":\""), format!("\"{key}\": \"")]
}

fn first_raw_string(text: &str, key: &str) -> Option<String> {
    raw_patterns(key).iter().find_map(|pattern| {
        let start = text.find(pattern.as_str())? + pattern.len();
        let end = string_end(text.as_bytes(), start)?;
        Some(unescape(&text[start..end]))
    })
}

fn last_raw_string(text: &str, key: &str) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for pattern in raw_patterns(key) {
        let mut from = 0;
        while let Some(found) = text[from..].find(pattern.as_str()) {
            let at = from + found;
            let start = at + pattern.len();
            let end = string_end(text.as_bytes(), start);
            if let (Some(end), true) = (end, best.as_ref().is_none_or(|(known, _)| at > *known)) {
                best = Some((at, unescape(&text[start..end])));
            }
            from = end.map_or(text.len(), |end| end + 1);
        }
    }
    best.map(|(_, value)| value)
}

fn last_typed_string(text: &str, kind: &str) -> Option<String> {
    let key = match kind {
        "custom-title" => "customTitle",
        _ => "aiTitle",
    };
    last_string(text, key, Some(kind))
}

fn last_string(text: &str, key: &str, kind: Option<&str>) -> Option<String> {
    let needle = format!("\"{key}\":");
    let type_markers = kind.map(|kind| [format!("\"type\":\"{kind}\""), format!("\"type\": \"{kind}\"")]);
    for line in text.rsplit('\n') {
        if !line.contains(&needle) || type_markers.as_ref().is_some_and(|markers| !markers.iter().any(|marker| line.contains(marker.as_str()))) {
            continue;
        }
        let parsed = serde_json::from_str::<Value>(line).ok().or_else(|| {
            let marker = type_markers.as_ref()?.first()?;
            let start = line.rfind(&format!("{{{marker}"))?;
            let before = line[..start].chars().next_back();
            let embedded = start > 0 && !matches!(before, Some(':' | ',' | '['));
            embedded.then(|| serde_json::from_str::<Value>(&line[start..]).ok()).flatten()
        });
        let Some(entry) = parsed else { continue };
        if kind.is_some_and(|kind| text_field(&entry, "type") != Some(kind)) {
            continue;
        }
        if let Some(value) = text_field(&entry, key) {
            return Some(value.to_string());
        }
    }
    None
}

fn first_prompt(text: &str) -> Option<String> {
    let mut command_fallback = String::new();
    for line in text.split('\n') {
        if !(line.contains("\"type\":\"user\"") || line.contains("\"type\": \"user\"")) {
            continue;
        }
        if ["\"tool_result\"", "\"isMeta\":true", "\"isMeta\": true", "\"isCompactSummary\":true", "\"isCompactSummary\": true"].iter().any(|marker| line.contains(marker)) {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        if let Some(prompt) = prompt_of(&entry, &mut command_fallback) {
            return Some(prompt);
        }
    }
    Some(command_fallback)
}

fn prompt_of(entry: &Value, command_fallback: &mut String) -> Option<String> {
    if text_field(entry, "type") != Some("user") || truthy_true(entry, "isMeta") || truthy_true(entry, "isCompactSummary") {
        return None;
    }
    let content = entry.get("message")?.get("content")?;
    let mut texts: Vec<&str> = Vec::new();
    match content {
        Value::String(text) => texts.push(text),
        Value::Array(blocks) => {
            for block in blocks.iter().filter(|block| block.is_object()) {
                match text_field(block, "type") {
                    Some("tool_result") => return None,
                    Some("text") => texts.extend(text_field(block, "text")),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    for text in texts {
        let flattened = text.replace('\n', " ");
        let flattened = flattened.trim();
        if flattened.is_empty() {
            continue;
        }
        if let Some(command) = between(flattened, "<command-name>", "</command-name>") {
            if command_fallback.is_empty() {
                *command_fallback = command.to_string();
            }
            continue;
        }
        if let Some(input) = between(flattened, "<bash-input>", "</bash-input>") {
            return Some(format!("! {}", input.trim()));
        }
        if is_machine_text(flattened) {
            continue;
        }
        return Some(truncate_prompt(flattened));
    }
    None
}

fn truthy_true(entry: &Value, key: &str) -> bool {
    entry.get(key) == Some(&Value::Bool(true))
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

fn is_machine_text(text: &str) -> bool {
    let body = text.trim_start();
    let mut chars = body.chars();
    let tag_start = chars.next() == Some('<') && chars.next().is_some_and(|letter| letter.is_ascii_lowercase());
    if tag_start {
        let after_name = body[2..].trim_start_matches(|letter: char| letter.is_alphanumeric() || letter == '_' || letter == '-');
        if after_name.chars().next().is_some_and(|next| next.is_whitespace() || next == '>') {
            return true;
        }
    }
    body.strip_prefix("[Request interrupted by user").is_some_and(|rest| rest.contains(']'))
}

fn truncate_prompt(text: &str) -> String {
    if text.encode_utf16().count() <= PROMPT_LIMIT {
        return text.to_string();
    }
    let kept: Vec<u16> = text.encode_utf16().take(PROMPT_LIMIT).collect();
    format!("{}…", String::from_utf16_lossy(&kept).trim_end_matches('\u{FFFD}').trim())
}

fn attachment_prompt(head: &str) -> Option<&'static str> {
    for line in head.split('\n') {
        if !(line.contains("\"type\":\"user\"") || line.contains("\"type\": \"user\"")) || line.contains("\"tool_result\"") || line.contains("\"isMeta\":true") || line.contains("\"isMeta\": true") {
            continue;
        }
        if line.contains("\"type\":\"image\"") || line.contains("\"type\": \"image\"") {
            return Some("Image");
        }
        if line.contains("\"type\":\"document\"") || line.contains("\"type\": \"document\"") {
            return Some("Document");
        }
    }
    None
}

fn edge_texts(bytes: &[u8]) -> (String, String) {
    let edge = EDGE_BYTES as usize;
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(edge)]).into_owned();
    let tail = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(edge)..]).into_owned();
    (head, tail)
}

fn fork_title(bytes: &[u8]) -> String {
    let (head, tail) = edge_texts(bytes);
    let base = last_typed_string(&tail, "custom-title")
        .or_else(|| last_typed_string(&head, "custom-title"))
        .filter(|title| !title.is_empty())
        .or_else(|| last_typed_string(&tail, "ai-title").filter(|title| !title.is_empty()))
        .or_else(|| last_typed_string(&head, "ai-title").filter(|title| !title.is_empty()))
        .or_else(|| first_prompt(&head).filter(|prompt| !prompt.is_empty()))
        .unwrap_or_else(|| FORK_TITLE_FALLBACK.to_string());
    format!("{base}{FORK_TITLE_SUFFIX}")
}

fn parse_entries(bytes: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim_start()).ok())
        .filter(|entry| text_field(entry, "type").is_some_and(|kind| TRANSCRIPT_TYPES.contains(&kind)) && text_field(entry, "uuid").is_some())
        .collect()
}

struct Transcript<'a> {
    entries: &'a [Value],
    by_uuid: HashMap<&'a str, usize>,
    unique: Vec<usize>,
    parents: Vec<Option<&'a str>>,
}

impl<'a> Transcript<'a> {
    fn new(entries: &'a [Value]) -> Self {
        let mut by_uuid = HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            if let Some(uuid) = text_field(entry, "uuid") {
                by_uuid.insert(uuid, index);
            }
        }
        let unique = (0..entries.len()).filter(|index| text_field(&entries[*index], "uuid").and_then(|uuid| by_uuid.get(uuid)) == Some(index)).collect();
        let parents = entries.iter().map(|entry| text_field(entry, "parentUuid").filter(|parent| !parent.is_empty())).collect();
        let mut transcript = Self { entries, by_uuid, unique, parents };
        transcript.relink_preserved_segments();
        transcript
    }

    fn relink_preserved_segments(&mut self) {
        for boundary in self.unique.clone() {
            let entry = &self.entries[boundary];
            if text_field(entry, "type") != Some("system") || text_field(entry, "subtype") != Some("compact_boundary") {
                continue;
            }
            let Some(metadata) = entry.get("compactMetadata") else { continue };
            if let Some(preserved) = metadata.get("preservedMessages").filter(|preserved| !preserved.is_null()) {
                self.relink_preserved_messages(preserved);
            } else if let Some(segment) = metadata.get("preservedSegment").filter(|segment| !segment.is_null()) {
                self.relink_preserved_segment(segment);
            }
        }
    }

    fn relink_preserved_messages(&mut self, preserved: &'a Value) {
        let uuids: Vec<&'a str> = preserved.get("uuids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let anchor = text_field(preserved, "anchorUuid");
        let indices: Option<Vec<usize>> = uuids.iter().map(|uuid| self.by_uuid.get(uuid).copied()).collect();
        let (Some(indices), Some(first), Some(last)) = (indices, uuids.first().copied(), uuids.last().copied()) else { return };
        let mut previous = anchor;
        for (index, uuid) in indices.iter().zip(&uuids) {
            self.parents[*index] = previous;
            previous = Some(uuid);
        }
        for index in self.unique.clone() {
            if self.parents[index] == anchor && self.uuid(index) != first {
                self.parents[index] = Some(last);
            }
        }
    }

    fn relink_preserved_segment(&mut self, segment: &'a Value) {
        let (head, anchor, tail) = (text_field(segment, "headUuid"), text_field(segment, "anchorUuid"), text_field(segment, "tailUuid"));
        if let Some(head_index) = head.and_then(|head| self.by_uuid.get(head).copied()) {
            self.parents[head_index] = anchor;
        }
        for index in self.unique.clone() {
            if self.parents[index] == anchor && Some(self.uuid(index)) != head {
                self.parents[index] = tail;
            }
        }
    }

    fn uuid(&self, index: usize) -> &'a str {
        text_field(&self.entries[index], "uuid").unwrap_or_default()
    }

    fn parent(&self, index: usize) -> Option<usize> {
        let parent = self.parents[index]?;
        self.by_uuid.get(parent).copied()
    }

    fn kind(&self, index: usize) -> &'a str {
        text_field(&self.entries[index], "type").unwrap_or_default()
    }

    fn is_message(&self, index: usize) -> bool {
        matches!(self.kind(index), "user" | "assistant")
    }

    fn is_main_thread(&self, index: usize) -> bool {
        let entry = &self.entries[index];
        let fork_briefing = self.kind(index) == "attachment" && entry.get("attachment").and_then(|attachment| text_field(attachment, "type")) == Some("fork_briefing");
        !truthy(entry, "isSidechain") && !truthy(entry, "teamName") && self.kind(index) != "progress" && !fork_briefing
    }

    fn first_message_up(&self, start: usize, dead: &HashSet<usize>) -> (Option<usize>, Vec<usize>) {
        let mut walked = Vec::new();
        let mut seen = HashSet::new();
        let mut current = Some(start);
        while let Some(index) = current {
            if dead.contains(&index) || seen.contains(&index) {
                break;
            }
            if self.is_message(index) {
                return (Some(index), walked);
            }
            seen.insert(index);
            walked.push(index);
            current = self.parent(index);
        }
        (None, walked)
    }

    fn leaf(&self) -> Option<usize> {
        let parents: HashSet<&str> = self.unique.iter().filter_map(|index| self.parents[*index]).collect();
        let live_parents: HashSet<&str> = self.unique.iter().filter(|index| self.is_main_thread(**index)).filter_map(|index| self.parents[*index]).collect();
        let mut candidates: Vec<usize> = self.unique.iter().copied().filter(|index| self.is_main_thread(*index) && !live_parents.contains(self.uuid(*index))).collect();
        candidates.sort_by(|a, b| b.cmp(a));
        let mut dead = HashSet::new();
        for candidate in candidates {
            let (found, walked) = self.first_message_up(candidate, &dead);
            if found.is_some() {
                return found;
            }
            dead.extend(walked);
        }
        let reached: Vec<usize> = self.unique.iter().copied().filter(|index| !parents.contains(self.uuid(*index))).filter_map(|index| self.first_message_up(index, &HashSet::new()).0).collect();
        let preferred: Vec<usize> = reached.iter().copied().filter(|index| self.is_main_thread(*index) && !truthy(&self.entries[*index], "isMeta")).collect();
        if preferred.is_empty() {
            reached.into_iter().max()
        } else {
            preferred.into_iter().max()
        }
    }

    fn chain(&self, leaf: usize) -> Vec<usize> {
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        let mut current = Some(leaf);
        while let Some(index) = current {
            if !seen.insert(index) {
                break;
            }
            chain.push(index);
            current = self.parent(index);
        }
        chain.reverse();
        chain
    }

    fn message_id(&self, index: usize) -> Option<&'a str> {
        if self.kind(index) != "assistant" {
            return None;
        }
        self.entries[index].get("message")?.get("id")?.as_str()
    }

    fn block_ids(&self, index: usize, block_type: &str, field: &str) -> Vec<&'a str> {
        let Some(Value::Array(blocks)) = self.entries[index].get("message").and_then(|message| message.get("content")) else { return Vec::new() };
        blocks.iter().filter(|block| text_field(block, "type") == Some(block_type)).filter_map(|block| text_field(block, field)).collect()
    }

    fn is_tool_result_reply(&self, index: usize) -> bool {
        self.kind(index) == "user" && self.parents[index].is_some() && !self.block_ids(index, "tool_result", "tool_use_id").is_empty()
    }

    fn same_thread(&self, a: usize, b: usize) -> bool {
        truthy(&self.entries[a], "isSidechain") == truthy(&self.entries[b], "isSidechain") && self.entries[a].get("agentId") == self.entries[b].get("agentId")
    }

    fn with_sibling_branches(&self, chain: Vec<usize>) -> Vec<usize> {
        let assistants: Vec<usize> = chain.iter().copied().filter(|index| self.kind(*index) == "assistant").collect();
        if assistants.is_empty() {
            return chain;
        }
        let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut owners: HashMap<&str, Option<usize>> = HashMap::new();
        let mut replies = Vec::new();
        for index in self.unique.iter().copied() {
            if let Some(message_id) = self.message_id(index) {
                groups.entry(message_id).or_default().push(index);
                for tool_use in self.block_ids(index, "tool_use", "id") {
                    let owner = match owners.get(tool_use) {
                        None => Some(index),
                        Some(Some(known)) if self.message_id(*known) == Some(message_id) => Some(index),
                        Some(_) => None,
                    };
                    owners.insert(tool_use, owner);
                }
            } else if self.is_tool_result_reply(index) {
                replies.push(index);
            }
        }
        let mut children: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut linked: HashSet<(&str, usize)> = HashSet::new();
        let mut link = |parent: &'a str, child: usize| {
            if linked.insert((parent, child)) {
                children.entry(parent).or_default().push(child);
            }
        };
        for reply in replies {
            let entry = &self.entries[reply];
            let parent = self.parents[reply].unwrap_or_default();
            link(parent, reply);
            let source = text_field(entry, "sourceToolAssistantUUID").filter(|source| *source != parent).and_then(|source| self.by_uuid.get(source).copied());
            if let Some(source) = source.filter(|source| self.same_thread(reply, *source)) {
                link(self.uuid(source), reply);
            }
            for tool_use in self.block_ids(reply, "tool_result", "tool_use_id") {
                if let Some(Some(owner)) = owners.get(tool_use).copied() {
                    if self.same_thread(reply, owner) {
                        link(self.uuid(owner), reply);
                    }
                }
            }
        }
        let answered: HashSet<&str> = chain.iter().flat_map(|index| self.block_ids(*index, "tool_result", "tool_use_id")).collect();
        let mut included: HashSet<&str> = chain.iter().map(|index| self.uuid(*index)).collect();
        let mut last_of_message: HashMap<&str, usize> = HashMap::new();
        for index in assistants.iter().copied() {
            if let Some(message_id) = self.message_id(index) {
                last_of_message.insert(message_id, index);
            }
        }
        let mut extras: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut handled: HashSet<&str> = HashSet::new();
        for index in assistants {
            let Some(message_id) = self.message_id(index) else { continue };
            if !handled.insert(message_id) {
                continue;
            }
            let group = groups.get(message_id).cloned().unwrap_or_else(|| vec![index]);
            let group_uuids: HashSet<&str> = group.iter().map(|member| self.uuid(*member)).collect();
            let siblings: Vec<usize> = group.iter().copied().filter(|member| !included.contains(self.uuid(*member))).collect();
            let mut direct = Vec::new();
            let mut indirect = Vec::new();
            let mut seen_children = HashSet::new();
            for member in &group {
                for child in children.get(self.uuid(*member)).into_iter().flatten().copied() {
                    if included.contains(self.uuid(child)) || !seen_children.insert(child) {
                        continue;
                    }
                    if self.parents[child].is_some_and(|parent| group_uuids.contains(parent)) {
                        direct.push(child);
                    } else {
                        indirect.push(child);
                    }
                }
            }
            if !indirect.is_empty() {
                let mut satisfied = answered.clone();
                satisfied.extend(direct.iter().flat_map(|child| self.block_ids(*child, "tool_result", "tool_use_id")));
                indirect.sort_unstable();
                for child in indirect {
                    let ids = self.block_ids(child, "tool_result", "tool_use_id");
                    let owned_here = ids.iter().any(|id| !satisfied.contains(id) && matches!(owners.get(id), Some(Some(owner)) if group_uuids.contains(self.uuid(*owner))));
                    if owned_here {
                        satisfied.extend(ids);
                        direct.push(child);
                    }
                }
            }
            if siblings.is_empty() && direct.is_empty() {
                continue;
            }
            let by_time = |a: &usize, b: &usize| text_field(&self.entries[*a], "timestamp").unwrap_or_default().cmp(text_field(&self.entries[*b], "timestamp").unwrap_or_default());
            let mut added: Vec<usize> = siblings;
            added.sort_by(by_time);
            direct.sort_by(by_time);
            added.extend(direct);
            included.extend(added.iter().map(|member| self.uuid(*member)));
            if let Some(anchor) = last_of_message.get(message_id) {
                extras.insert(self.uuid(*anchor), added);
            }
        }
        let mut ordered = Vec::new();
        for index in chain {
            ordered.push(index);
            if let Some(added) = extras.get(self.uuid(index)) {
                ordered.extend(added.iter().copied());
            }
        }
        ordered
    }
}

fn visible_in_history(entry: &Value) -> bool {
    let kind = text_field(entry, "type");
    if !matches!(kind, Some("user" | "assistant")) {
        return false;
    }
    let shown_meta = matches!(entry.get("origin").and_then(|origin| text_field(origin, "kind")), Some("channel" | "observer"));
    if truthy(entry, "isMeta") && !shown_meta {
        return false;
    }
    !truthy(entry, "isSidechain") && !truthy(entry, "teamName")
}

fn history_message(entry: &Value) -> Value {
    let mut message = serde_json::Map::new();
    message.insert("type".into(), entry.get("type").cloned().unwrap_or(Value::Null));
    message.insert("uuid".into(), entry.get("uuid").cloned().unwrap_or(Value::Null));
    message.insert("session_id".into(), entry.get("sessionId").cloned().unwrap_or(Value::Null));
    message.insert("message".into(), entry.get("message").cloned().unwrap_or(Value::Null));
    message.insert("parent_tool_use_id".into(), Value::Null);
    message.insert("parent_agent_id".into(), Value::Null);
    for (flag, key) in [("interruptedByShutdown", "interruptedByShutdown"), ("isCompactSummary", "isCompactSummary")] {
        if truthy_true(entry, flag) {
            message.insert(key.into(), Value::Bool(true));
        }
    }
    if truthy_true(entry, "isMeta") || truthy_true(entry, "isCompactSummary") || truthy_true(entry, "isVisibleInTranscriptOnly") {
        message.insert("is_meta".into(), Value::Bool(true));
    }
    for flag in ["isQueuedCommand", "isCompletedLocalCommand"] {
        if truthy_true(entry, flag) {
            message.insert(flag.into(), Value::Bool(true));
        }
    }
    for key in ["timestamp", "origin"] {
        match entry.get(key) {
            Some(Value::Null) | None => {}
            Some(value) => {
                message.insert(key.into(), value.clone());
            }
        }
    }
    Value::Object(message)
}

fn conversation(entries: &[Value]) -> Vec<Value> {
    let transcript = Transcript::new(entries);
    let Some(leaf) = transcript.leaf() else { return Vec::new() };
    let chain = transcript.with_sibling_branches(transcript.chain(leaf));
    chain.into_iter().map(|index| &entries[index]).filter(|entry| visible_in_history(entry)).map(history_message).collect()
}

fn fork_entries(transcript: &[Value], source_id: &str, forked_id: &str, now: &str) -> io::Result<Vec<Value>> {
    let mut new_ids: HashMap<&str, String> = HashMap::new();
    let mut by_uuid: HashMap<&str, &Value> = HashMap::new();
    for entry in transcript {
        let uuid = text_field(entry, "uuid").unwrap_or_default();
        new_ids.insert(uuid, uuid::Uuid::new_v4().to_string());
        by_uuid.insert(uuid, entry);
    }
    let kept: Vec<&Value> = transcript.iter().filter(|entry| text_field(entry, "type") != Some("progress")).collect();
    if kept.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Session {source_id} has no messages to fork")));
    }
    let kept_ids: HashMap<&str, &String> = kept.iter().filter_map(|entry| text_field(entry, "uuid").map(|uuid| (uuid, &new_ids[uuid]))).collect();
    let mut forked = Vec::with_capacity(kept.len());
    for (position, entry) in kept.iter().enumerate() {
        let uuid = text_field(entry, "uuid").unwrap_or_default();
        let mut copy = entry.as_object().cloned().unwrap_or_default();
        let parent = closest_kept_parent(entry, &by_uuid, &new_ids);
        copy.insert("uuid".into(), json!(new_ids[uuid]));
        copy.insert("parentUuid".into(), parent.map_or(Value::Null, Value::String));
        if let Some(logical) = entry.get("logicalParentUuid").filter(|logical| !logical.is_null()) {
            let mapped = logical.as_str().and_then(|logical| kept_ids.get(logical)).map_or(Value::Null, |id| json!(id));
            copy.insert("logicalParentUuid".into(), mapped);
        }
        copy.insert("sessionId".into(), json!(forked_id));
        if position + 1 == kept.len() {
            copy.insert("timestamp".into(), json!(now));
        }
        copy.insert("isSidechain".into(), Value::Bool(false));
        for key in FORK_RESET_KEYS.iter().chain(["turnAttributionKey"].iter()) {
            copy.shift_remove(*key);
        }
        copy.insert("forkedFrom".into(), json!({ "sessionId": source_id, "messageUuid": uuid }));
        forked.push(Value::Object(copy));
    }
    Ok(forked)
}

fn closest_kept_parent(entry: &Value, by_uuid: &HashMap<&str, &Value>, new_ids: &HashMap<&str, String>) -> Option<String> {
    let mut seen = HashSet::new();
    let mut current = text_field(entry, "parentUuid").filter(|parent| !parent.is_empty());
    while let Some(uuid) = current {
        let Some(ancestor) = by_uuid.get(uuid) else { break };
        if text_field(ancestor, "type") != Some("progress") {
            return new_ids.get(uuid).cloned();
        }
        if !seen.insert(uuid) {
            return new_ids.get(uuid).cloned();
        }
        current = text_field(ancestor, "parentUuid").filter(|parent| !parent.is_empty());
    }
    None
}

fn now_iso() -> String {
    let millis = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as i64);
    iso_from_millis(millis)
}

fn iso_from_millis(millis: i64) -> String {
    let days = millis.div_euclid(86_400_000);
    let of_day = millis.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", of_day / 3_600_000, of_day / 60_000 % 60, of_day / 1000 % 60, of_day % 1000)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_iso_millis(stamp: &str) -> Option<i64> {
    let number = |from: usize, to: usize| stamp.get(from..to)?.parse::<i64>().ok();
    let (year, month, day, hour, minute, second) = (number(0, 4)?, number(5, 7)?, number(8, 10)?, number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let mut rest = stamp.get(19..)?;
    let mut millis = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits: String = fraction.chars().take_while(char::is_ascii_digit).collect();
        millis = format!("{digits:0<3}").get(..3)?.parse::<i64>().ok()?;
        rest = &fraction[digits.len()..];
    }
    let offset_minutes = match rest.chars().next() {
        None | Some('Z') => 0,
        Some(sign @ ('+' | '-')) => {
            let hours = rest.get(1..3)?.parse::<i64>().ok()?;
            let minutes = rest.get(4..6).or_else(|| rest.get(3..5))?.parse::<i64>().ok()?;
            (hours * 60 + minutes) * if sign == '-' { -1 } else { 1 }
        }
        Some(_) => return None,
    };
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset_minutes * 60;
    Some(seconds * 1000 + millis)
}

#[cfg(test)]
#[path = "../tests/unit/sessions.rs"]
mod tests;
