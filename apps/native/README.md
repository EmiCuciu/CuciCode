# CuciCode Native

A GPU-drawn desktop client for Claude Code: GPUI (through gpui-kit) draws the screens and the Rust engine in `crates/agent` runs the chats in the same process. No Node, no webview. It is an experiment about how smooth a native client feels, and it is not a copy of the Tauri app.

## Run

From this folder: `cargo run --release`. It needs the `claude` CLI on the PATH (or `CUCICODE_CLAUDE` pointing at it) and uses the same project list as the Tauri app.

Set `CUCICODE_NATIVE_LOG=<file>` to write the engine's and the screens' diagnostics to a file.

## Screens

- Sidebar: the projects (select one, or add a folder), and under the selected project its stored sessions with their age, plus New chat. Selecting a project brings its most recent tab forward, or opens a tab and starts its Claude Code session at once, so the first message does not wait for it.
- Tabs: every open chat is a tab over the chat panel, up to 12. Each tab keeps its own session running in the background, and the engine's events are routed to a tab by its chat id. New chat and the `+` button add a tab; picking a stored session opens it in a tab (or brings its tab forward when it is open already); the `x` on a tab closes its chat in the engine. A dot on a tab shows that Claude is working there (blue) or waits for you (amber). The sidebar follows the tab in front.
- Chat header: project name, run state (working, waiting for you), context meter, session cost, model picker (filled from the session) and permission mode picker.
- Transcript: a virtualized list that follows the tail. User and assistant text as Markdown, thinking collapsed, tool calls as one line that opens to the result, permission cards (Allow, Always allow, Deny), `AskUserQuestion` prompts with their options, notices, a thin line with cost and time at the end of each turn, and the reply streaming live.
- Code in replies: fenced code blocks are highlighted (syntect with the TextMate syntaxes of `two-face`, through gpui-component's `syntect` feature: pure Rust, no C compiler, a few megabytes) and carry the language and a Copy button.
- Edit, MultiEdit and Write rows open to a red and green line diff (`old_string` against `new_string`, or the written content as added lines), with the file path and the added and removed counts. Diffs show up to 400 lines and count the rest.
- Tool results: an open result is no longer cut at 4,000 characters. It scrolls inside the row up to 320 pixels, and Show all (for results of more than 12 lines) opens the whole text in a dialog. The engine itself keeps the first 20,000 characters of a result (`MAX_RESULT_CHARS` in `crates/agent`); when it cut one, the row says so.
- Composer:
  - Enter sends, Shift+Enter adds a line, the paperclip attaches files, and the button is Stop while Claude works.
  - Queue: a message sent while Claude works or waits for you goes into a queue shown above the composer, each with an `x` to remove it. They go out in order, one per turn, when the turn ends (up to 50 wait). Stop ends the running turn and the next queued message then goes out.
  - Attachments: paste a picture from the clipboard (or copied files), drop files on the chat, or pick them with the paperclip. Pictures (PNG, JPEG, GIF, WebP) and PDFs go as they are, other files when they are text; each must be under 10 MB and a message takes up to 10. They show as chips before sending (with a remove button), reach `chat.send` as `{ name, mediaType, dataBase64 }`, and the user row shows how many were attached.
  - `/` opens a filterable menu when the message is just a command word: the commands of `chat.info` and the slash commands, skills and agents of the session's `system_init`. Up and Down move, Enter or Tab complete, Escape closes. Commands and skills insert `/name `, agents insert `@agent-name `.
  - `@` after a space completes project file paths, best match first (file name prefix, then name, then path, then letters in order). The file list is the one the Tauri app uses (`cucicode_core::project_files`: what git tracks or would track, or a plain walk that skips build folders) and is read once per chat when `@` is first typed.

- Header controls: model, effort (a change reopens the session with the new effort and resumes it), permission mode, output style (sent to the session as a setting), an MCP servers popover (status of each server, a switch to turn one on or off for this chat), and the git branch with the number of uncommitted changes (refreshed when a turn ends and every 20 seconds).
- User rows: Rewind files to here (previews what would change, asks, then restores the files Claude edited after that message) and Fork from here (copies the conversation up to that message into a new session and opens it in a new tab).
- Sessions in the sidebar: search, rename, delete with a confirmation. The list refreshes every 30 seconds and when a turn ends.
- Screens, reached from the sidebar: Usage (limits, burn rate and totals by model, project and agent), Stories (list, details, create, edit, status, archive; Run is disabled until a Rust pipeline engine exists), Add-ons (install and remove plugins and marketplaces through the `claude plugin` CLI; installing third-party code asks first) and Settings (projects: add, remove, reorder; prewarm; default model, effort and permission mode; theme light, dark or system). Settings are the shared core settings store, so the Tauri app sees them too.

## Layout of the code

Per-screen modules: `usage_screen` and `usage_report`, `stories_screen` and `stories_view`, `addons_screen` and `addons`, `settings_screen` and `preferences`, `session_panel` and `session_list`, `nav` (which screen is shown), `pickers` (effort and style), `mcp`, `git_badge`, `rewind`.

Pure logic lives in plain modules with tests beside the screens: `attachments` (reading files, the `chat.send` shape), `queue`, `autocomplete` (slash and file menus), `diff` (line diffs of tool inputs), `tabs` (open chats and event routing), `timeline` (events folded into rows), `format`, `info`. `chat` is one chat's screen, `rows` draws the transcript rows, `app` is the root with the sidebar and the tab strip.

## Checks

`cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. The tests are headless and run the fake CLIs in `crates/agent/tests/fixtures` and `tests/fixtures` (the echo CLI reports the content blocks it received, which is how attachments are checked). `cargo test --test app real -- --ignored` runs the screens against the real `claude` CLI on Haiku and spends usage.
