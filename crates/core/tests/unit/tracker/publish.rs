use super::*;

#[derive(Default)]
struct Fake {
    existing: HashSet<TicketEdge>,
    created: Vec<String>,
    updated: Vec<String>,
    links: Vec<TicketEdge>,
    fail_on: Option<String>,
    next: u32,
}

impl StoryWriter for Fake {
    fn existing_edges(&self) -> HashSet<TicketEdge> {
        self.existing.clone()
    }

    fn create(&mut self, story: &DraftStory) -> AppResult<String> {
        if self.fail_on.as_deref() == Some(story.id.as_str()) {
            return Err(AppError::Invalid("tracker down".to_owned()));
        }
        self.next += 1;
        self.created.push(story.id.clone());
        Ok(format!("NEX-{}", 100 + self.next))
    }

    fn update(&mut self, story: &DraftStory) -> AppResult<()> {
        self.updated.push(story.id.clone());
        Ok(())
    }

    fn link(&mut self, edge: &TicketEdge) -> AppResult<bool> {
        self.links.push(edge.clone());
        Ok(edge.kind != RelationKind::Related)
    }
}

const DOCUMENT: &str = "## S2 Second\nblocked by: S1\nrelated: NEX-3\n\nBody two\n## S1 First\nblocks: NEX-12\n\nBody one\n## NEX-12 Existing\n";

#[test]
fn new_stories_are_created_in_order_linked_and_renamed_in_the_document() {
    let mut fake = Fake { existing: [TicketEdge { from: "NEX-12".into(), to: "NEX-3".into(), kind: RelationKind::Related }].into_iter().collect(), ..Fake::default() };
    let outcome = publish_with(&mut fake, DOCUMENT).unwrap_or_default();
    assert_eq!(fake.created, vec!["S1".to_owned(), "S2".to_owned()]);
    assert_eq!(fake.updated, vec!["NEX-12".to_owned()]);
    assert!(fake.links.contains(&TicketEdge { from: "NEX-101".into(), to: "NEX-102".into(), kind: RelationKind::Blocks }));
    assert!(fake.links.contains(&TicketEdge { from: "NEX-101".into(), to: "NEX-12".into(), kind: RelationKind::Blocks }));
    assert_eq!(outcome.linked, 2);
    assert_eq!(outcome.notes.len(), 1);
    assert!(outcome.document.starts_with("## NEX-102 Second\nblocked by: NEX-101"));
    assert_eq!(outcome.created[0], CreatedTicket { draft_id: "S2".into(), ticket_id: "NEX-102".into() });
    assert_eq!(outcome.error, None);
}

#[test]
fn a_failure_keeps_what_was_created_in_the_document() {
    let mut fake = Fake { fail_on: Some("S2".to_owned()), ..Fake::default() };
    let outcome = publish_with(&mut fake, DOCUMENT).unwrap_or_default();
    assert!(outcome.error.is_some());
    assert!(outcome.document.contains("## NEX-101 First"));
    assert!(outcome.document.contains("## S2 Second"));
    assert!(fake.links.is_empty());
}

#[test]
fn a_document_with_blocking_problems_is_refused() {
    let mut fake = Fake::default();
    assert!(publish_with(&mut fake, "## S1\n").is_err());
    assert!(fake.created.is_empty());
}

#[test]
fn a_loaded_ticket_lists_its_links() {
    let edges = vec![
        TicketEdge { from: "NEX-1".into(), to: "NEX-2".into(), kind: RelationKind::Blocks },
        TicketEdge { from: "NEX-0".into(), to: "NEX-1".into(), kind: RelationKind::Subtask },
        TicketEdge { from: "NEX-9".into(), to: "NEX-1".into(), kind: RelationKind::Related },
    ];
    let story = story_of("NEX-1", "T".into(), Vec::new(), "B".into(), &edges);
    assert_eq!((story.blocks, story.parent, story.related), (vec!["NEX-2".to_owned()], Some("NEX-0".to_owned()), vec!["NEX-9".to_owned()]));
}
