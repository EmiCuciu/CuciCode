//! The `AskUserQuestion` prompt: its questions as Claude Code sends them, the picks a person makes,
//! and the `answers` object the engine expects back.

use serde_json::{Map, Value};

/// The tool name Claude Code uses when it asks the person questions.
pub const ASK_USER_QUESTION: &str = "AskUserQuestion";
const ANSWER_SEPARATOR: &str = ", ";

/// One option of a question.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestionOption {
    pub label: String,
    pub description: Option<String>,
}

/// One question with its options.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: Option<String>,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// The questions in the tool input; entries without a question text are skipped.
pub fn parse_questions(input: &Value) -> Vec<Question> {
    let Some(questions) = input.get("questions").and_then(Value::as_array) else {
        return Vec::new();
    };
    questions
        .iter()
        .filter_map(|entry| {
            let question = text(entry, "question")?;
            let options = entry
                .get("options")
                .and_then(Value::as_array)
                .map(|options| options.iter().filter_map(|option| Some(QuestionOption { label: text(option, "label")?, description: text(option, "description") })).collect())
                .unwrap_or_default();
            Some(Question { question, header: text(entry, "header"), options, multi_select: entry.get("multiSelect").and_then(Value::as_bool).unwrap_or(false) })
        })
        .collect()
}

/// A pick: a single-select question keeps one label, a multi-select question toggles it.
pub fn toggle(chosen: &mut Vec<String>, label: &str, multi_select: bool) {
    if let Some(position) = chosen.iter().position(|picked| picked == label) {
        chosen.remove(position);
    } else if multi_select {
        chosen.push(label.to_owned());
    } else {
        chosen.clear();
        chosen.push(label.to_owned());
    }
}

/// Whether every question has at least one pick.
pub fn is_complete(questions: &[Question], chosen: &[Vec<String>]) -> bool {
    questions.iter().enumerate().all(|(index, _)| chosen.get(index).is_some_and(|picks| !picks.is_empty()))
}

/// The `answers` object: each question's text mapped to its picks, joined by `, ` in the order the options are listed.
pub fn build_answers(questions: &[Question], chosen: &[Vec<String>]) -> Value {
    let mut answers = Map::new();
    for (index, question) in questions.iter().enumerate() {
        let picks = chosen.get(index).map(Vec::as_slice).unwrap_or_default();
        let ordered: Vec<&str> = question.options.iter().map(|option| option.label.as_str()).filter(|label| picks.iter().any(|pick| pick == label)).collect();
        let joined = if ordered.is_empty() { picks.join(ANSWER_SEPARATOR) } else { ordered.join(ANSWER_SEPARATOR) };
        answers.insert(question.question.clone(), Value::String(joined));
    }
    Value::Object(answers)
}
