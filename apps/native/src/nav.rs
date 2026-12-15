//! The screens the sidebar switches between.

/// What the main panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Chat,
    Usage,
    Addons,
    TeamPlugin,
    Personal,
    Graph,
    Stories,
    Settings,
}

impl Screen {
    /// The screens that have their own sidebar entry besides the chat, in the order they are listed.
    pub const ENTRIES: [Screen; 6] = [Screen::Stories, Screen::Graph, Screen::Usage, Screen::Addons, Screen::TeamPlugin, Screen::Personal];

    /// The name on the sidebar entry.
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::Usage => "Usage",
            Self::Addons => "Add-ons",
            Self::TeamPlugin => "Team plugin",
            Self::Personal => "Personal projects",
            Self::Graph => "Ticket graph",
            Self::Stories => "Write Stories",
            Self::Settings => "Settings",
        }
    }

    /// The element id of the sidebar entry, for tests.
    pub fn entry_id(self) -> &'static str {
        match self {
            Self::Chat => "nav-chat",
            Self::Usage => "nav-usage",
            Self::Addons => "nav-addons",
            Self::TeamPlugin => "nav-team-plugin",
            Self::Personal => "nav-personal",
            Self::Graph => "nav-ticket-graph",
            Self::Stories => "nav-stories",
            Self::Settings => "nav-settings",
        }
    }
}
