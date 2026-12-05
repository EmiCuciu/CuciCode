//! The tab strip over the chat panel: which chats are open, which one shows, and which chat an engine event belongs to.

/// The most chats open at once.
pub const TAB_LIMIT: usize = 12;

/// One open chat and what the app keeps for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab<T> {
    pub chat_id: String,
    pub project_id: String,
    pub payload: T,
}

/// The open chats in the order they were opened, and the one in front.
#[derive(Debug, Clone, PartialEq)]
pub struct Tabs<T> {
    tabs: Vec<Tab<T>>,
    active: Option<String>,
    issued: u64,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self { tabs: Vec::new(), active: None, issued: 0 }
    }
}

impl<T> Tabs<T> {
    /// A chat id no other tab of this strip has had; it starts with the project id so logs show where a chat belongs.
    pub fn next_chat_id(&mut self, project_id: &str) -> String {
        self.issued += 1;
        format!("{project_id}#{}", self.issued)
    }

    /// Whether no more tabs can be opened.
    pub fn is_full(&self) -> bool {
        self.tabs.len() >= TAB_LIMIT
    }

    /// Adds a tab and brings it to the front; `false` when the strip is full.
    pub fn open(&mut self, tab: Tab<T>) -> bool {
        if self.tabs.len() >= TAB_LIMIT {
            return false;
        }
        self.active = Some(tab.chat_id.clone());
        self.tabs.push(tab);
        true
    }

    /// Removes a tab. When it was in front, the tab next to it comes forward, preferring one of the same project.
    pub fn close(&mut self, chat_id: &str) -> Option<Tab<T>> {
        let index = self.tabs.iter().position(|tab| tab.chat_id == chat_id)?;
        let closed = self.tabs.remove(index);
        if self.active.as_deref() == Some(chat_id) {
            let same_project = |position: &usize| self.tabs[*position].project_id == closed.project_id;
            let before = (0..index).rev().find(&same_project);
            let after = (index..self.tabs.len()).find(&same_project);
            let adjacent = index.checked_sub(1).or_else(|| (index < self.tabs.len()).then_some(index));
            self.active = before.or(after).or(adjacent).map(|position| self.tabs[position].chat_id.clone());
        }
        Some(closed)
    }

    /// Brings a tab to the front; `false` when there is no such tab.
    pub fn activate(&mut self, chat_id: &str) -> bool {
        let known = self.tabs.iter().any(|tab| tab.chat_id == chat_id);
        if known {
            self.active = Some(chat_id.to_owned());
        }
        known
    }

    /// The tab an engine event for `chat_id` belongs to, in front or not.
    pub fn route(&self, chat_id: &str) -> Option<&Tab<T>> {
        self.tabs.iter().find(|tab| tab.chat_id == chat_id)
    }

    /// The tab in front.
    pub fn active(&self) -> Option<&Tab<T>> {
        self.active.as_deref().and_then(|chat_id| self.route(chat_id))
    }

    /// The tab `delta` places from the one in front, wrapping around the ends; the first tab when none is in front.
    pub fn step(&self, delta: isize) -> Option<&Tab<T>> {
        let count = isize::try_from(self.tabs.len()).ok().filter(|count| *count > 0)?;
        let current = self.active.as_deref().and_then(|chat_id| self.tabs.iter().position(|tab| tab.chat_id == chat_id));
        let target = match current.and_then(|index| isize::try_from(index).ok()) {
            Some(index) => (index + delta).rem_euclid(count),
            None => 0,
        };
        self.tabs.get(usize::try_from(target).ok()?)
    }

    /// The tab of a project that was in front most recently: the front tab when it belongs to the project, else its last tab.
    pub fn latest_of(&self, project_id: &str) -> Option<&Tab<T>> {
        self.active().filter(|tab| tab.project_id == project_id).or_else(|| self.tabs.iter().rev().find(|tab| tab.project_id == project_id))
    }

    /// Every tab, in the order they were opened.
    pub fn iter(&self) -> impl Iterator<Item = &Tab<T>> {
        self.tabs.iter()
    }

    /// How many tabs are open.
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// Whether no tab is open.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }
}
