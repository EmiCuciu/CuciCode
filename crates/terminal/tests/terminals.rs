use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cucicode_core::error::AppResult;
use cucicode_terminal::{TerminalEvent, Terminals};

const WAIT: Duration = Duration::from_secs(30);
const CURSOR_QUERY: &str = "\x1b[6n";
const CURSOR_ANSWER: &str = "\x1b[1;1R";

fn echo_command() -> &'static str {
    if cfg!(windows) {
        "Write-Output ('pty' + '-ok')"
    } else {
        "echo pty\"\"-ok"
    }
}

fn open(terminals: &Terminals, id: &str, command: Option<&str>) -> AppResult<mpsc::Receiver<TerminalEvent>> {
    let (sender, receiver) = mpsc::channel();
    let events = Arc::new(move |event| {
        let _ = sender.send(event);
    });
    terminals.open(id, &std::env::temp_dir(), 80, 24, command, events)?;
    Ok(receiver)
}

fn read_until(terminals: &Terminals, id: &str, receiver: &mpsc::Receiver<TerminalEvent>, needle: &str) -> String {
    let deadline = Instant::now() + WAIT;
    let mut output = String::new();
    while !output.contains(needle) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(event) = receiver.recv_timeout(remaining) else { break };
        if let TerminalEvent::Output { data, .. } = event {
            if data.contains(CURSOR_QUERY) {
                let _ = terminals.write(id, CURSOR_ANSWER);
            }
            output.push_str(&data);
        }
    }
    output
}

#[test]
fn spawns_a_shell_and_delivers_its_output_to_the_callback() -> AppResult<()> {
    let terminals = Terminals::default();
    let receiver = open(&terminals, "echo", Some(echo_command()))?;
    let output = read_until(&terminals, "echo", &receiver, "pty-ok");
    terminals.close("echo");
    assert!(output.contains("pty-ok"), "unexpected terminal output: {output:?}");
    Ok(())
}

#[test]
fn writes_into_a_running_terminal_and_resizes_it() -> AppResult<()> {
    let terminals = Terminals::default();
    let receiver = open(&terminals, "typed", None)?;
    terminals.resize("typed", 100, 30)?;
    terminals.write("typed", &format!("{}\r", echo_command()))?;
    let output = read_until(&terminals, "typed", &receiver, "pty-ok");
    terminals.close("typed");
    assert!(output.contains("pty-ok"), "unexpected terminal output: {output:?}");
    Ok(())
}

#[test]
fn reports_an_exit_after_the_terminal_is_closed() -> AppResult<()> {
    let terminals = Terminals::default();
    let receiver = open(&terminals, "closing", None)?;
    terminals.close("closing");
    let deadline = Instant::now() + WAIT;
    let mut exited = false;
    while !exited {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining) {
            Ok(TerminalEvent::Exit { id, .. }) => exited = id == "closing",
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(exited);
    assert!(terminals.write("closing", "x").is_err());
    Ok(())
}

#[test]
fn rejects_a_bad_id_and_a_missing_folder() -> AppResult<()> {
    let terminals = Terminals::default();
    let events = Arc::new(|_: TerminalEvent| {});
    assert!(terminals.open("bad id", &std::env::temp_dir(), 80, 24, None, events.clone()).is_err());
    assert!(terminals.open("ok", &std::env::temp_dir().join("cucicode-missing-folder"), 80, 24, None, events).is_err());
    assert!(terminals.write("unknown", "x").is_err());
    assert!(terminals.resize("unknown", 80, 24).is_ok());
    Ok(())
}
