//! The branch and the uncommitted-changes count shown in a chat's header, read through `cucicode_core::git_ops`.

use std::path::Path;
use std::time::Duration;

use cucicode_core::git_ops::{working_tree, WorkingTree};

/// How often the header asks git again, besides when a turn ends.
pub const GIT_REFRESH_INTERVAL: Duration = Duration::from_secs(20);

/// What the header shows about a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitBadge {
    pub branch: String,
    pub changed: usize,
}

impl GitBadge {
    /// The count as text: `clean`, `1 change` or `3 changes`.
    pub fn changes_label(&self) -> String {
        match self.changed {
            0 => "clean".to_owned(),
            1 => "1 change".to_owned(),
            count => format!("{count} changes"),
        }
    }
}

/// The badge for a working tree; a detached or unborn head shows as such.
pub fn badge_for(tree: &WorkingTree) -> GitBadge {
    GitBadge { branch: tree.branch.clone().unwrap_or_else(|| "(unknown)".to_owned()), changed: tree.changed }
}

/// Reads the folder's branch and changes; `None` when it is not a git repository.
pub fn read_badge(folder: &Path) -> Option<GitBadge> {
    working_tree(folder).ok().map(|tree| badge_for(&tree))
}
