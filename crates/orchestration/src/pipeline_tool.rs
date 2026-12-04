//! What the chat's pipeline tools say to the chat's agent: their names and descriptions. The tools themselves are served by the host.

use crate::protocol::{InputType, PipelineSummary};

/// The MCP server that offers the pipeline tools.
pub const PIPELINE_SERVER: &str = "cucicode_pipelines";
/// Proposes a pipeline; the user decides whether it starts.
pub const RUN_PIPELINE_TOOL: &str = "mcp__cucicode_pipelines__run_pipeline";
/// Reports how a pipeline of the chat is doing.
pub const PIPELINE_STATUS_TOOL: &str = "mcp__cucicode_pipelines__pipeline_status";
/// Goes on with a failed or stopped pipeline, after asking the user.
pub const RESUME_PIPELINE_TOOL: &str = "mcp__cucicode_pipelines__resume_pipeline";
/// Tools the session lets through without its own prompt: run and resume ask the user themselves, status never asks.
pub const PIPELINE_TOOLS: [&str; 3] = [RUN_PIPELINE_TOOL, PIPELINE_STATUS_TOOL, RESUME_PIPELINE_TOOL];

/// The description of `pipeline_status`.
pub const PIPELINE_STATUS_DESCRIPTION: &str = "How a pipeline in this chat is doing: each stage's status, time and turns, what it waits for, and a failed stage's note and report. Use it when the user asks about a pipeline (its status, why it failed) instead of guessing.";

/// The description of `resume_pipeline`.
pub const RESUME_PIPELINE_DESCRIPTION: &str = "Go on with this chat's latest pipeline that failed, was stopped, or is paused on a failed stage: the stage it ended on runs again; finished stages are not repeated. Use it when the user asks to continue or retry, after fixing what made it fail. Pass the user's instructions (what to do differently) in their words: the next agent gets them once, inside its own earlier session when it ran before. The user is always asked first.";

fn input_type(kind: InputType) -> &'static str {
    match kind {
        InputType::Component => "a component id",
        InputType::Toggle => "true/false",
        _ => "text",
    }
}

/// The description of `run_pipeline`, listing the plugin's pipelines and their inputs.
pub fn pipeline_tool_description(pipelines: &[PipelineSummary]) -> String {
    let lines: Vec<String> = pipelines
        .iter()
        .map(|pipeline| {
            let inputs =
                pipeline.inputs.iter().map(|input| format!("{}{} ({}): {}", input.name, if input.required { "" } else { "?" }, input_type(input.kind), input.label)).collect::<Vec<_>>().join("; ");
            let what = if pipeline.description.is_empty() { &pipeline.title } else { &pipeline.description };
            format!("- {}: {what}{}", pipeline.name, if inputs.is_empty() { String::new() } else { format!(" Inputs: {inputs}.") })
        })
        .collect();
    let mut out = vec![
        "Propose one of the team plugin's pipelines for work bigger than a small direct change. It runs beside this chat in plain".to_owned(),
        "code, with its own specialist agents, and its outcome comes back to you. The user always decides whether it starts.".to_owned(),
        "Propose it when a request spans several components, needs a migration or design, or is a planned feature; a reported".to_owned(),
        "bug from a ticket; or shipping work done here. Make small changes directly instead.".to_owned(),
        String::new(),
        "Pipelines:".to_owned(),
    ];
    if lines.is_empty() {
        out.push("- (none: the plugin declares no pipelines)".to_owned());
    } else {
        out.extend(lines);
    }
    out.join("\n")
}
