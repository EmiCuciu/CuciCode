//! What the update control shows: the state of the check and the download, and the words and numbers that describe it.

use super::plan::AvailableUpdate;

/// The most a percentage reads.
pub const FULL_PERCENT: u8 = 100;

/// Where the update flow stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(AvailableUpdate),
    Downloading {
        update: AvailableUpdate,
        received: u64,
        total: Option<u64>,
    },
    Verifying(AvailableUpdate),
    Failed(String),
}

/// How far a download is, in whole percent; `None` while the total size is unknown.
pub fn percent(received: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|total| *total > 0)?;
    let done = u128::from(received.min(total)) * u128::from(FULL_PERCENT) / u128::from(total);
    u8::try_from(done).ok()
}

impl UpdateStatus {
    /// One line that says where things stand.
    pub fn label(&self) -> String {
        match self {
            Self::Idle => String::new(),
            Self::Checking => "Checking for updates…".to_owned(),
            Self::UpToDate => "You are up to date".to_owned(),
            Self::Available(update) => format!("Update available v{}", update.version),
            Self::Downloading { update, received, total } => match percent(*received, *total) {
                Some(done) => format!("Downloading v{} {done}%", update.version),
                None => format!("Downloading v{}…", update.version),
            },
            Self::Verifying(update) => format!("Verifying v{}…", update.version),
            Self::Failed(reason) => format!("Update failed: {reason}"),
        }
    }

    /// Whether a check or a download is running, so another one must not start.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading { .. } | Self::Verifying(_))
    }
}
