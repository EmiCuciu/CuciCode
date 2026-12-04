# CuciCode Native

A GPU-drawn desktop client for Claude Code: GPUI (through gpui-kit) draws the screens and the Rust engine in `crates/agent` runs the chats in the same process. No Node, no webview. It is an experiment about how smooth a native client feels, and it is not a copy of the Tauri app.

## Run

From this folder: `cargo run --release`. It needs the `claude` CLI on the PATH (or `CUCICODE_CLAUDE` pointing at it) and uses the same project list as the Tauri app.

Set `CUCICODE_NATIVE_LOG=<file>` to write the engine's and the screens' diagnostics to a file.

## Screens

- Sidebar: the projects (select one, or add a folder), and under the selected project its stored sessions with their age, plus New chat. Selecting a project starts its Claude Code session at once, so the first message does not wait for it; selecting a session resumes it.
- Chat header: project name, run state (working, waiting for you), context meter, session cost, model picker (filled from the session) and permission mode picker.
- Transcript: a virtualized list that follows the tail. User and assistant text as Markdown, thinking collapsed, tool calls as one line that opens to the result, permission cards (Allow, Always allow, Deny), `AskUserQuestion` prompts with their options, notices, a thin line with cost and time at the end of each turn, and the reply streaming live.
- Composer: Enter sends, Shift+Enter adds a line, the button is Stop while Claude works.

## Checks

`cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. The tests are headless and run the fake CLI in `crates/agent/tests/fixtures`. `cargo test --test app real -- --ignored` runs the screens against the real `claude` CLI on Haiku and spends usage.
