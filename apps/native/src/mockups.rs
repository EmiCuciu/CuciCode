//! The pure parts of the Mockups part of the Team plugin screen: which sections show and how they are titled, the
//! lines under a section and a mockup, and the notes after an action. They follow the orchestration tool's Mockups page.

use std::path::Path;
use std::time::Duration;

use cucicode_orchestration::mockups::remote::RemoteStatus;
use cucicode_orchestration::mockups::{Mockup, MockupSection, SectionSource, MOCKUPS_DIR};

use crate::format::{format_size, pluralize, relative_age};

/// How often the list is read again while the part shows, so an agent's edits appear as they happen.
pub const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// The badge of a folder kept in sync with Bitbucket.
pub const REMOTE_BADGE: &str = "Bitbucket";
/// The badge of a folder on this computer.
pub const LOCAL_BADGE: &str = "Local";
const LOCATION_TITLE: &str = "Mockups location";
const IMPORT_TITLE: &str = "Import location";
const NOT_DOWNLOADED: &str = "Not downloaded yet";
const READ_ONLY: &str = "read-only";
const NEVER_COMMITTED: &str = "never committed";
const SEPARATOR: &str = " · ";

/// The sections the part lists: every one but a repo's own `.mockups/` with nothing in it.
pub fn shown_sections(sections: &[MockupSection]) -> Vec<&MockupSection> {
    sections.iter().filter(|section| section.source != SectionSource::Repo || !section.mockups.is_empty()).collect()
}

/// A section's heading: the mockups or import location, or the repo a `.mockups/` folder is in.
pub fn section_title(section: &MockupSection) -> String {
    match section.source {
        SectionSource::Location => LOCATION_TITLE.to_owned(),
        SectionSource::Import => IMPORT_TITLE.to_owned(),
        SectionSource::Repo => section.label.strip_suffix(&format!("/{MOCKUPS_DIR}")).unwrap_or(&section.label).to_owned(),
    }
}

/// Where a section's files are, with its branch when it is linked to Bitbucket.
pub fn section_where(section: &MockupSection) -> String {
    let mut parts = vec![section.label.clone()];
    if section.source == SectionSource::Repo {
        parts.push(NEVER_COMMITTED.to_owned());
    }
    if let Some(branch) = section.remote.as_ref().and_then(|remote| remote.branch.clone()) {
        parts.push(branch);
    }
    parts.join(SEPARATOR)
}

/// When a linked folder was last brought up to date, and whether it is read-only.
pub fn update_line(status: &RemoteStatus, read_only: bool, now_ms: f64) -> String {
    let mut line = match status.updated_at_ms {
        Some(at) => format!("Updated {}", relative_age(now_ms, at as f64)),
        None => NOT_DOWNLOADED.to_owned(),
    };
    if read_only {
        line.push_str(SEPARATOR);
        line.push_str(READ_ONLY);
    }
    line
}

/// The line under a mockup's title: its file name, age and size.
pub fn mockup_line(mockup: &Mockup, now_ms: f64) -> String {
    [mockup.name.clone(), relative_age(now_ms, mockup.modified_ms as f64), format_size(mockup.size)].join(SEPARATOR)
}

/// The mockup a file names, in any section.
pub fn find_mockup<'a>(sections: &'a [MockupSection], file: &Path) -> Option<(&'a MockupSection, &'a Mockup)> {
    sections.iter().find_map(|section| section.mockups.iter().find(|mockup| mockup.file == file).map(|mockup| (section, mockup)))
}

/// The mockup an action works on: the one picked, else the newest of the first section that has any.
pub fn selected_mockup<'a>(sections: &'a [MockupSection], picked: Option<&Path>) -> Option<(&'a MockupSection, &'a Mockup)> {
    picked.and_then(|file| find_mockup(sections, file)).or_else(|| shown_sections(sections).into_iter().find_map(|section| section.mockups.first().map(|mockup| (section, mockup))))
}

/// What Undo tells: the version put back, and how many earlier ones are still kept.
pub fn undo_note(left: usize) -> String {
    match left {
        0 => "Back to the previous version.".to_owned(),
        left => format!("Back to the previous version ({left} more kept)."),
    }
}

/// What pulling a ticket's mockups tells when it worked.
pub fn pulled_note(count: usize, ticket: &str) -> String {
    format!("Pulled {} from {}.", pluralize(count, "mockup"), ticket.trim())
}

/// What attaching a mockup tells when it worked: the ticket, and where the file is when the script says.
pub fn attached_note(ticket: &str, url: Option<&str>) -> String {
    match url {
        Some(url) => format!("Attached to {}: {url}", ticket.trim()),
        None => format!("Attached to {}.", ticket.trim()),
    }
}

/// What publishing tells when it worked.
pub fn published_note(status: &RemoteStatus) -> String {
    format!("Published to {} on {}.", status.label, status.branch.as_deref().unwrap_or("its branch"))
}
