//! Messages typed while Claude works or waits for an answer: they keep their order and go out one by one as turns end.

use std::collections::VecDeque;

use crate::attachments::PendingAttachment;
use crate::format::shorten;

/// How many messages can wait at once.
pub const QUEUE_LIMIT: usize = 50;
const PREVIEW_CHARS: usize = 80;
const ATTACHMENT_ONLY_PREVIEW: &str = "(attachments only)";

/// A message that has not been sent yet.
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedMessage {
    pub text: String,
    pub attachments: Vec<PendingAttachment>,
}

impl QueuedMessage {
    /// The first line of the text, cut to fit the queue list.
    pub fn preview(&self) -> String {
        let line = shorten(&self.text, PREVIEW_CHARS);
        if line.is_empty() {
            ATTACHMENT_ONLY_PREVIEW.to_owned()
        } else {
            line
        }
    }
}

/// The waiting messages, oldest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MessageQueue {
    items: VecDeque<QueuedMessage>,
}

impl MessageQueue {
    /// Adds a message at the end; `false` when the queue is full.
    pub fn push(&mut self, message: QueuedMessage) -> bool {
        if self.items.len() >= QUEUE_LIMIT {
            return false;
        }
        self.items.push_back(message);
        true
    }

    /// Takes the oldest message.
    pub fn pop_front(&mut self) -> Option<QueuedMessage> {
        self.items.pop_front()
    }

    /// Removes the message at `index`.
    pub fn remove(&mut self, index: usize) -> Option<QueuedMessage> {
        self.items.remove(index)
    }

    /// Drops every message.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// How many messages wait.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether nothing waits.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The waiting messages, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &QueuedMessage> {
        self.items.iter()
    }
}
