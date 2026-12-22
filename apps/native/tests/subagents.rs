use cucicode_agent::events::SubagentUsage;
use cucicode_native::subagents::{label, totals, usage_line};
use cucicode_native::timeline::{AgentState, Subagent};

fn subagent(task: &str, state: AgentState, usage: Option<SubagentUsage>) -> Subagent {
    Subagent { task_id: task.into(), tool_use_id: None, kind: None, title: "x".into(), activity: None, state, usage }
}

#[test]
fn the_tab_counts_only_running_subagents() {
    assert_eq!(label(&[]), "Subagents");
    assert_eq!(label(&[subagent("a", AgentState::Running, None), subagent("b", AgentState::Done, None)]), "Subagents · 1");
}

#[test]
fn totals_add_up_and_unknown_tokens_are_left_out() {
    let usage = |tokens| Some(SubagentUsage { total_tokens: tokens, tool_uses: 2.0, duration_ms: 1000.0 });
    let both = [subagent("a", AgentState::Done, usage(100.0)), subagent("b", AgentState::Running, usage(50.0)), subagent("c", AgentState::Running, None)];
    assert_eq!(usage_line(&totals(&both)), "150 tokens · 4 tool uses · 2.0s");
    assert_eq!(usage_line(&totals(&[subagent("a", AgentState::Done, usage(0.0))])), "2 tool uses · 1.0s");
}
