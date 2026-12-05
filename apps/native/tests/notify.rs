use cucicode_native::notify::{notice_for, FINISHED_TITLE, WAITING_TITLE};
use cucicode_native::timeline::RunState;

#[test]
fn a_turn_that_ends_in_the_background_says_so() {
    let notice = notice_for(RunState::Running, RunState::Idle, false, "Fix the build").unwrap();
    assert_eq!(notice.title, FINISHED_TITLE);
    assert_eq!(notice.body, "Fix the build");
}

#[test]
fn claude_waiting_for_an_answer_in_the_background_says_so() {
    let from_running = notice_for(RunState::Running, RunState::WaitingForYou, false, "Fix the build").unwrap();
    assert_eq!(from_running.title, WAITING_TITLE);
    assert_eq!(notice_for(RunState::Idle, RunState::WaitingForYou, false, "Chat").map(|notice| notice.title), Some(WAITING_TITLE));
    assert_eq!(notice_for(RunState::WaitingForYou, RunState::Idle, false, "Chat").map(|notice| notice.title), Some(FINISHED_TITLE));
}

#[test]
fn nothing_is_sent_while_the_window_is_in_front() {
    assert!(notice_for(RunState::Running, RunState::Idle, true, "Chat").is_none());
    assert!(notice_for(RunState::Running, RunState::WaitingForYou, true, "Chat").is_none());
}

#[test]
fn nothing_is_sent_when_the_state_did_not_change_or_work_only_began() {
    assert!(notice_for(RunState::Idle, RunState::Idle, false, "Chat").is_none());
    assert!(notice_for(RunState::Running, RunState::Running, false, "Chat").is_none());
    assert!(notice_for(RunState::WaitingForYou, RunState::WaitingForYou, false, "Chat").is_none());
    assert!(notice_for(RunState::Idle, RunState::Running, false, "Chat").is_none());
    assert!(notice_for(RunState::WaitingForYou, RunState::Running, false, "Chat").is_none());
}
