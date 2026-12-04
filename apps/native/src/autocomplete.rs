//! What the composer completes: `/` commands, skills and agents from the session, and `@` project files.

/// The most entries a completion menu shows.
pub const MENU_LIMIT: usize = 10;
const AGENT_MENTION_PREFIX: &str = "agent-";

/// What a slash menu entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    Command,
    Skill,
    Agent,
}

impl CommandKind {
    /// The word shown beside the entry.
    pub fn label(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Skill => "skill",
            Self::Agent => "agent",
        }
    }
}

/// One entry of the slash menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
    pub kind: CommandKind,
}

impl CommandEntry {
    /// The text that replaces what was typed: `/name ` for commands and skills, `@agent-name ` for agents.
    pub fn insertion(&self) -> String {
        match self.kind {
            CommandKind::Agent => format!("@{AGENT_MENTION_PREFIX}{} ", self.name),
            CommandKind::Command | CommandKind::Skill => format!("/{} ", self.name),
        }
    }

    /// What the menu prints for the entry's name.
    pub fn display(&self) -> String {
        match self.kind {
            CommandKind::Agent => format!("@{AGENT_MENTION_PREFIX}{}", self.name),
            CommandKind::Command | CommandKind::Skill => format!("/{}", self.name),
        }
    }
}

/// The menu's entries from what the session reported: the commands of `chat.info` first, with their descriptions, then the names
/// `system_init` lists that `chat.info` did not (skills among them), then the agents. Each name appears once.
pub fn merge_entries(reported: &[CommandEntry], slash_commands: &[String], skills: &[String], agents: &[String]) -> Vec<CommandEntry> {
    let mut entries: Vec<CommandEntry> = Vec::new();
    let mut add = |name: &str, description: &str, argument_hint: &str, kind: CommandKind| {
        let name = name.trim_start_matches('/');
        let invoked_with_slash = |kind: CommandKind| kind != CommandKind::Agent;
        let taken = entries.iter().any(|entry| entry.name == name && invoked_with_slash(entry.kind) == invoked_with_slash(kind));
        if !name.is_empty() && !taken {
            entries.push(CommandEntry { name: name.to_owned(), description: description.to_owned(), argument_hint: argument_hint.to_owned(), kind });
        }
    };
    let slash_kind = |name: &str| if skills.iter().any(|skill| skill == name.trim_start_matches('/')) { CommandKind::Skill } else { CommandKind::Command };
    for command in reported {
        add(&command.name, &command.description, &command.argument_hint, slash_kind(&command.name));
    }
    for name in slash_commands {
        add(name, "", "", slash_kind(name));
    }
    for name in skills {
        add(name, "", "", CommandKind::Skill);
    }
    for name in agents {
        add(name, "", "", CommandKind::Agent);
    }
    entries.sort_by_key(|entry| entry.name.to_lowercase());
    entries
}

/// One row of a completion menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub detail: String,
    pub tag: String,
    pub value: String,
}

/// The slash menu's rows for what was typed after `/`; each row's value is the text that replaces the message.
pub fn command_items(entries: &[CommandEntry], query: &str) -> Vec<MenuItem> {
    filter_entries(entries, query, MENU_LIMIT)
        .into_iter()
        .map(|entry| {
            let detail = if entry.description.is_empty() { entry.argument_hint.clone() } else { entry.description.clone() };
            MenuItem { label: entry.display(), detail, tag: entry.kind.label().to_owned(), value: entry.insertion() }
        })
        .collect()
}

/// The file menu's rows for what was typed after `@`; the label is the file name, the detail its folder, the value its path.
pub fn file_items(files: &[String], query: &str) -> Vec<MenuItem> {
    rank_files(files, query, MENU_LIMIT)
        .into_iter()
        .map(|path| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
            MenuItem { label: name.to_owned(), detail: folder.to_owned(), tag: String::new(), value: path.clone() }
        })
        .collect()
}

/// The row after moving `delta` rows from `active`, wrapping at both ends.
pub fn step(active: usize, count: usize, delta: isize) -> usize {
    if count == 0 {
        return 0;
    }
    let count = count as isize;
    (active as isize + delta).rem_euclid(count) as usize
}

/// The text after `/` while the whole message is still just that command name; `None` when the menu stays closed.
pub fn slash_query(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    (!rest.contains(char::is_whitespace)).then_some(rest)
}

/// The entries that match what was typed: names that start with it first, then names or descriptions that contain it.
pub fn filter_entries<'a>(entries: &'a [CommandEntry], query: &str, limit: usize) -> Vec<&'a CommandEntry> {
    let needle = query.to_lowercase();
    let starts = entries.iter().filter(|entry| entry.name.to_lowercase().starts_with(&needle));
    let contains = entries.iter().filter(|entry| !entry.name.to_lowercase().starts_with(&needle) && format!("{} {}", entry.name, entry.description).to_lowercase().contains(&needle));
    starts.chain(contains).take(limit).collect()
}

/// An `@` reference being typed: the byte offset of its `@` and what follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionQuery {
    pub start: usize,
    pub query: String,
}

/// The `@` reference being typed just before `caret` (a byte offset), if any.
pub fn mention_query(text: &str, caret: usize) -> Option<MentionQuery> {
    let before = text.get(..caret)?;
    let (at, _) = before.match_indices('@').rev().find(|(at, _)| starts_a_word(before, *at))?;
    let rest = &before[at + 1..];
    let query = match rest.strip_prefix('"') {
        Some(quoted) => (!quoted.contains('"')).then_some(quoted)?,
        None => (!rest.contains(|letter: char| letter.is_whitespace() || letter == '"')).then_some(rest)?,
    };
    Some(MentionQuery { start: at, query: query.to_owned() })
}

fn starts_a_word(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_none_or(char::is_whitespace)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn letters_in_order(haystack: &str, needle: &str) -> bool {
    let mut rest = haystack;
    for letter in needle.chars() {
        match rest.find(letter) {
            Some(position) => rest = &rest[position + letter.len_utf8()..],
            None => return false,
        }
    }
    true
}

fn score(path: &str, needle: &str) -> Option<u8> {
    let lower = path.to_lowercase();
    let name = file_name(&lower);
    if needle.is_empty() {
        Some(4)
    } else if name.starts_with(needle) {
        Some(0)
    } else if name.contains(needle) {
        Some(1)
    } else if lower.contains(needle) {
        Some(2)
    } else {
        letters_in_order(&lower, needle).then_some(3)
    }
}

/// The files that match what was typed, best first: file name prefix, then name, then path, then letters in order; shorter paths win ties.
pub fn rank_files(files: &[String], query: &str, limit: usize) -> Vec<String> {
    let needle = query.to_lowercase();
    let mut ranked: Vec<(u8, &String)> = files.iter().filter_map(|path| score(path, &needle).map(|rank| (rank, path))).collect();
    ranked.sort_by(|(left_rank, left), (right_rank, right)| left_rank.cmp(right_rank).then(left.len().cmp(&right.len())).then_with(|| left.cmp(right)));
    ranked.into_iter().take(limit).map(|(_, path)| path.clone()).collect()
}

/// The text with the reference being typed replaced by the chosen file, and the byte offset the caret goes to.
pub fn insert_mention(text: &str, mention: &MentionQuery, caret: usize, path: &str) -> (String, usize) {
    let reference = if path.contains(char::is_whitespace) { format!("@\"{path}\" ") } else { format!("@{path} ") };
    let after = text.get(caret..).unwrap_or_default();
    let after = after.strip_prefix('"').unwrap_or(after);
    let caret = mention.start + reference.len();
    (format!("{}{reference}{after}", &text[..mention.start]), caret)
}

/// The zero-based line and UTF-16 column of a byte offset, which is how the text area places its caret.
pub fn caret_position(text: &str, offset: usize) -> (u32, u32) {
    let before = text.get(..offset).unwrap_or(text);
    let line = before.matches('\n').count();
    let column = before.rsplit('\n').next().unwrap_or_default().encode_utf16().count();
    (u32::try_from(line).unwrap_or(u32::MAX), u32::try_from(column).unwrap_or(u32::MAX))
}
