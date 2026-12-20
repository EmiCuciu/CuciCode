# CuciCode Native

A GPU-drawn desktop client for Claude Code: GPUI (through gpui-kit) draws the screens and the Rust engine in `crates/agent` runs the chats in the same process. No Node, no webview. It is an experiment about how smooth a native client feels, and it is not a copy of the Tauri app.

## Install and update

Download `CuciCode-Native-<version>-windows-x64-setup.exe` from the newest `native-v*` pre-release and run it: it installs for the current user, with a Start menu entry and an uninstaller, beside the Tauri app. A portable zip is attached as well. On Linux (x64, Wayland or X11, for example Arch with Hyprland), unpack `CuciCode-Native-<version>-linux-x64.tar.gz` and run `./install.sh`: it puts the binary in `~/.local/bin` with a launcher entry. It needs Vulkan, ALSA, libxkbcommon and fontconfig (on Arch: `vulkan-icd-loader alsa-lib libxkbcommon fontconfig`) and does not update itself; take the next release's tar.gz. On macOS (Apple silicon), open `CuciCode-Native-<version>-macos-arm64.dmg` and drag CuciCode Native into Applications. The app is not notarized by Apple, so macOS reports it as damaged or from an unidentified developer; clear the download flag once with `xattr -cr "/Applications/CuciCode Native.app"`, then open it. It does not update itself; take the next release's dmg. Opened from the Finder, it adopts the PATH of your login shell, so `claude`, `git` and `gh` from Homebrew or `~/.local/bin` are found.

The app checks the newest `native-v*` release at startup (set `CUCICODE_NATIVE_NO_UPDATE_CHECK` to skip it) and from the update control in the sidebar. An update is downloaded, its signature is checked against the same key the Tauri app trusts, and only then the installer runs and the app restarts. Installers staged by earlier updates are removed first; one that is still open (an installer that is running) is left, and the new one gets a name of its own. The installer is told to install into `%LOCALAPPDATA%\CuciCode Native`, so an install that an older version placed straight in `%LOCALAPPDATA%` moves into its own folder (delete the leftover `%LOCALAPPDATA%\cucicode-native.exe` if it stays). When Windows or an antivirus refuses to start the installer, the update fails with the reason and a button opens the releases page to download it by hand; nothing tries to get around the block. Behaviour-based antivirus tools (Bitdefender Advanced Threat Control, for example) may flag the unsigned app and quarantine files it touched, such as plugin scripts and npm shims; on a managed laptop ask IT for an exclusion, then restore the files or reinstall the plugin. The Tauri app's updater follows the latest release, so it never picks up a native one.

## Shortcuts

| Keys | Action |
|---|---|
| Ctrl+N | New chat |
| Ctrl+W | Close the tab |
| Ctrl+Tab, Ctrl+PageDown | Next tab |
| Ctrl+Shift+Tab, Ctrl+PageUp | Previous tab |
| Ctrl+L | Focus the composer |
| Ctrl+` | Toggle the terminal |
| Ctrl+, | Open settings |
| Ctrl+K | Search sessions |
| Ctrl+Space | Hold to talk |

A notification appears when a turn ends or Claude waits for you while the window is in the background.

## Run from source

From this folder: `cargo run --release`. It needs the `claude` CLI on the PATH (or `CUCICODE_CLAUDE` pointing at it) and uses the same project list as the Tauri app.

Set `CUCICODE_NATIVE_LOG=<file>` to write the engine's and the screens' diagnostics to a file.

## Screens

- Sidebar: the projects (select one, or add a folder), and under the selected project its stored sessions with their age, plus New chat. Selecting a project brings its most recent tab forward, or opens a tab and starts its Claude Code session at once, so the first message does not wait for it.
- Ticket graph (sidebar): the selected project's tickets from its tracker, read by `cucicode_core::tracker` through `cucicode_orchestration::ticket_graph`. Kaneo when the project's plugin settings choose it, with the address, key and workspace already stored for the plugin (nothing is changed in the plugin); otherwise the GitHub issues of its repo through `gh`. Every ticket, finished ones included, can be a box; Filter opens a dropdown of checkboxes that picks the states and labels shown (every column of the board, even an empty one; unfinished states at first, remembered per tracker project) and the graph is laid out again on what is shown. Boxes stand in layers from left to right: a ticket sits after what blocks or contains it. Each line is labelled: “blocks”, “contains” (parent to sub-task) or “related” (dashed). A ticket is red when something unfinished blocks it, green when it can start now, blue when it is done (a Kaneo column named like Implemented counts), yellow when it is in progress and only related to others, grey when it is in progress otherwise, as the legend explains. Each box shows its state and assignees (“Todo · Tudor I”, or “Unassigned”; namesakes get the last name's initial, or the full name), and its labels as chips. Lines sharing a side of a box get their own points, lines that skip columns run between the rows, and pointing at a box highlights its links (“blocks”/“blocked by”, “contains”/“part of”, “related”) and dims the rest. A Kaneo workspace with several projects shows a button per project; clicking a box opens the ticket. Unlinked tickets are packed in a grid after the linked ones. A mouse wheel zooms around the pointer, a touchpad scrolls the graph in both directions (pinch zooms), dragging with the wheel held (or with the left button while Pan is on) moves the graph, and the toolbar has zoom out, zoom in and Fit. Only the boxes, lines and labels in view are drawn, and the layout is worked out once per filter, so large boards move smoothly. Find (beside Filter) searches the tickets shown by id, assignee or title as you type, centres the first match and highlights it; “n of m” stands beside it, Enter and Shift+Enter step through the matches, Escape clears.
- Write Stories (sidebar): one document of stories for the selected project, one `## <id> <title>` section each and one tab per story (+ starts the next `S` story, × drops one; the graph shows the stories of every tab) (`S1`, `S2` for new stories, the ticket id for existing ones), with `labels:`, `blocks:`, `blocked by:`, `parent:` and `related:` lines under the heading. The right side previews the stories or shows them in the ticket graph as dashed boxes; problems are listed under the editor and a click moves to the line; on a relation line the editor suggests story and ticket ids. Load tickets adds existing tickets to the document, by id or picked from the project's tickets with Browse (or by typing part of a title), Publish creates the new ones in dependency order, updates the existing ones, links them and replaces each `S` id with the real one. The chat below edits the same document through the `read_draft` and `write_draft` tools and always answers in the default output style and continues the project's last story session; story sessions are left out of the Projects session list. Unpublished stories are kept in `~/.claude/cucicode/story-drafts/` (never in the repository) and come back as tabs when Write Stories opens the project again; a publish without errors clears them.
- Tabs: every open chat is a tab over the chat panel, up to 12. Each tab keeps its own session running in the background, and the engine's events are routed to a tab by its chat id. New chat and the `+` button add a tab; picking a stored session opens it in a tab (or brings its tab forward when it is open already); the `x` on a tab closes its chat in the engine. A dot on a tab shows that Claude is working there (blue) or waits for you (amber). The sidebar follows the tab in front.
- Chat header: project name, run state (working, waiting for you), context meter, session cost, model picker (filled from the session) and permission mode picker.
- Transcript: a virtualized list that follows the tail. User and assistant text as Markdown, thinking collapsed, tool calls as one line that opens to the result, subagents as one line that opens to what they did (their text, tool calls and edits as diffs, the last 40 steps) and opens by itself when the subagent starts, permission cards (Allow, Always allow, Deny), `AskUserQuestion` prompts with their options, notices, a thin line with cost and time at the end of each turn, and the reply streaming live.
- Code in replies: fenced code blocks are highlighted (syntect with the TextMate syntaxes of `two-face`, through gpui-component's `syntect` feature: pure Rust, no C compiler, a few megabytes) and carry the language and a Copy button. They have their own colours, apart from the warm theme: a Catppuccin Mocha background and syntax palette in dark mode and Catppuccin Latte in light mode (`code_palette.rs`). A turn's end line has a Copy button that copies Claude's answer from that turn.
- The pipeline start form and a report's large view close on a click outside them, like Cancel. Overlays and screens fade in briefly; the model picker's menu is wide enough for the full model names, and every model list (chat header, start form, Settings) has a search box.
- Settings, Usage, Add-ons, Team plugin and Personal projects have an arrow at the top right that goes back to the current chat.
- Edit, MultiEdit and Write rows open to a red and green line diff (`old_string` against `new_string`, or the written content as added lines), with the file path and the added and removed counts. Diffs show up to 400 lines and count the rest.
- Tool results: an open result is no longer cut at 4,000 characters. It scrolls inside the row up to 320 pixels, and Show all (for results of more than 12 lines) opens the whole text in a dialog. The engine itself keeps the first 20,000 characters of a result (`MAX_RESULT_CHARS` in `crates/agent`); when it cut one, the row says so.
- Composer:
  - Enter sends, Shift+Enter adds a line, the paperclip attaches files, and the button is Stop while Claude works.
  - Queue: a message sent while Claude works or waits for you goes into a queue shown above the composer, each with an `x` to remove it. They go out in order, one per turn, when the turn ends (up to 50 wait). Stop ends the running turn and the next queued message then goes out.
  - Attachments: paste a picture from the clipboard (or copied files), drop files on the chat, or pick them with the paperclip. Pictures (PNG, JPEG, GIF, WebP) and PDFs go as they are, other files when they are text; each must be under 10 MB and a message takes up to 10. They show as chips before sending (with a remove button), reach `chat.send` as `{ name, mediaType, dataBase64 }`, and the user row shows how many were attached.
  - `/` opens a filterable menu when the message is just a command word: the commands of `chat.info` and the slash commands, skills and agents of the session's `system_init`. Up and Down move, Enter or Tab complete, Escape closes. Commands and skills insert `/name `, agents insert `@agent-name `.
  - `@` after a space completes project file paths, best match first (file name prefix, then name, then path, then letters in order). The file list is the one the Tauri app uses (`cucicode_core::project_files`: what git tracks or would track, or a plain walk that skips build folders) and is read once per chat when `@` is first typed.

- Provider: the first picker under the message field switches the chat between Claude (Claude Code on the subscription) and OpenCode · free (OpenCode with its free models, listed live from the session). Switching keeps the transcript and hands the conversation so far to the new provider with the next message; the project remembers the provider and the OpenCode model in `.claude/cucicode/settings.local.json`. OpenCode chats need `opencode` on the PATH (`npm install -g opencode-ai`), follow the permission mode, and get the project's `CLAUDE.md`, rules, output style, hooks, and the plugins' agents, commands, skills and MCP servers; the output style picker works for both providers, while effort and the MCP popover are hidden for OpenCode. OpenCode sessions show in the sidebar marked OpenCode and reopen in OpenCode; they cannot be renamed. When the project's provider is OpenCode, pipeline stages run in OpenCode too, unless the pipeline has its own model (see Pipelines).
- Header controls: model, effort (a change reopens the session with the new effort and resumes it), permission mode, output style (sent to the session as a setting), an MCP servers popover (status of each server, a switch to turn one on or off for this chat), and the git branch with the number of uncommitted changes (refreshed when a turn ends and every 20 seconds).
- User rows: Rewind files to here (previews what would change, asks, then restores the files Claude edited after that message) and Fork from here (copies the conversation up to that message into a new session and opens it in a new tab).
- Sessions in the sidebar: search, rename, delete with a confirmation. The list refreshes every 30 seconds and when a turn ends.
- Screens, reached from the sidebar: Usage (limits, burn rate, totals by model, project and agent, and OpenCode's sessions, tokens and cost by model over the last 30 days), Add-ons (install and remove plugins and marketplaces through the `claude plugin` CLI; installing third-party code asks first) and Settings (projects: add, remove, reorder; prewarm; default model (Claude, OpenCode · free and NVIDIA NIM in one list: a Claude model is Claude Code's `model` setting, an OpenCode or NIM one starts new chats in OpenCode when the project has not chosen a provider), effort, permission mode and output style; Pipeline models, one model list per pipeline of the selected project's plugin; theme light, dark or system; the interface font and the code font, chosen among common fonts such as Adwaita Mono, Cascadia Code, JetBrains Mono and the Nerd Fonts, which must be installed (stored under `native.font` and `native.codeFont`); the NVIDIA NIM API key, kept in the OS keychain as `NVIDIA_API_KEY`, which adds an NVIDIA NIM provider with Nemotron 3 Ultra, Nemotron 3.5 Super VL and Lightning, Kimi K3.1 Pro, Mistral Large 4, MiniMax M3.1 Flash and GLM 5.3 Flash to OpenCode chats; About CuciCode Native with the version, the source link and the models CuciCode can use). Settings are the shared core settings store, so the Tauri app sees them too.

## Terminal

A panel at the bottom of the window, shown and hidden with Ctrl+` or the Terminal button in the tab strip. Each tab is the user's shell (PowerShell on Windows, `$SHELL` elsewhere) started in the selected project's folder by `crates/terminal`; up to 8 tabs, with `+` for another and `x` to close one. Closing the last tab hides the panel, and hiding it keeps the shells running.

- Rendering: `alacritty_terminal` (pinned to 0.26.0) parses the shell's output into a grid with 5,000 lines of scrollback. `terminal/grid.rs` turns the visible grid into rows of styled spans (16 ANSI colors, the 256-color cube and ramp, true color, bold, italic, underline, strikeout, inverse, dim, wide characters), and `terminal/view.rs` paints them on a GPUI canvas with a block cursor (a hollow one when the tab is not focused).
- Size: the panel's pixel size over the font's cell size gives columns and rows (`terminal/metrics.rs`); the emulator is resized and `Terminals::resize` tells the shell.
- Keyboard: `terminal/keys.rs` turns keys into what a shell expects (Enter, Tab, Shift+Tab, Escape, Backspace, arrows in normal and application mode, Home, End, Insert, Delete, Page keys, F1 to F12, Ctrl letters, Alt prefixes). Typing returns the view to the prompt.
- Mouse: drag selects (Alt for a block), the wheel scrolls the history (or sends arrow keys on the alternate screen, as `less` and editors use it), right click copies the selection or pastes when there is none.
- Clipboard: Ctrl+Shift+C or Ctrl+C with a selection copies, Ctrl+Shift+V or Shift+Insert pastes (bracketed when the shell asked for it); Cmd+C and Cmd+V on macOS.
- Not done: IME and dead-key composition (keys go in as typed characters), links, mouse reporting to programs that ask for it, drag-resizing the panel (its height is fixed).

## Voice

A mic button in the composer and a hold-to-talk shortcut (Ctrl+Space), as in the Tauri app, over `crates/voice` (local Whisper, nothing leaves the machine).

- First use: the button reads "Enable voice (148 MB)" and downloads the Whisper base model with a progress bar. The model is kept at `<data dir>/ro.cucicode.desktop/models/ggml-base.bin`, the folder the Tauri app uses, so a model downloaded by either app works in the other.
- Hold the button or Ctrl+Space to record ("Listening…"), release to transcribe ("Transcribing…"); the text is added to the end of the message for editing. A failure shows beside the button.
- There is no level meter (the crate reports none) and no setting to delete the model: the Tauri app has none either, so delete `ggml-base.bin` by hand.

## Pipelines

The team plugin's pipelines run on the Rust engine of `crates/orchestration`, with no Node. `bridge.rs` builds one orchestrator for every project (with the plugin read the way the Tauri app reads it, through `cucicode_orchestration::view` and `sidecar_context`), hands the chat engine the pipeline tools (`run_pipeline`, `pipeline_status`, `resume_pipeline`) and adds the project's plugin context to `chat.open`, so a chat's next message carries what its pipelines did. The Tauri app is the reference for behavior. A project without a team plugin shows none of this.

- Plugin bar above the chat: the plugin's name, version and mode, and its commands from the manifest (pipelines first). A `pipeline` command opens a start form (line, text, toggle, component and pick fields; pick options come from plugin scripts, with groups, search and the fill of other fields); a `skill` or `agent` command sends a message to the chat; a `script` command runs the script and shows its output in a card. `confirm`, `args` and a repo choice for several repos are respected. Repo chips show the branch, a dot for uncommitted changes, the open pull request when the manifest declares `prs`, and a dot while a run uses the repo. A repo without `.claude/repo.json` offers Onboard, which runs the plugin's onboarding pipeline on that repo.
- Every run starts with Update base, which fetches `origin` and fast-forwards each repo's base branch (pulling it when the repo is on it and clean) before the plugin's first stage; what it could not update is listed in its report.
- A run's agent stages use the model set for the pipeline in Settings → Pipeline models, or the one picked in the start form's Model list for that run, on Claude Code or OpenCode whatever the chat uses; unset, each stage keeps its own model on the project's chat provider.
- A run started from a button, the Tasks panel or Onboard opens its own chat tab named after the run. A run a chat proposed (the chat's `run_pipeline` tool) shows a proposal card in that chat: Review and start opens the form with the proposed inputs, Decline closes it, and the run stays in that chat.
- Run card in the chat: stages with status, items per component, notes, the report, live activity with a step count, and time, turns and cost. What a run waits for is answered in the card: approve or stop at a gate (Expand opens the report whole, Export (.md) saves it), Yes or No at a confirmation (a confirmation with an `again` text, like a merge, asks once more in the same card: Yes, I'm sure or Cancel), a form, comments to tick, edit and send (with their diff; afterwards each shows posted, refused, or already on the PR with who said it and a link), Resume where it stopped, Retry, Skip or Stop at a failed stage (Resume continues the stage's agent sessions, so work cut short by a usage limit is not redone; Retry starts the stage over). A run can be stopped and a stopped or failed one resumed with instructions. Stage permission requests and questions from `resume_pipeline` show as Allow or Deny and Yes or No cards.
- Side panels (buttons in the plugin bar and the tab strip): Pipelines (run history with Open chat, Stop, Resume and the running count), Tasks (the open tasks of the manifest's `tasks` script with Mine and All and a search; Run opens the form filled from the ticket, bugfix for bugs and ship-ticket otherwise, switchable; each task shows its run's state) and Inbox (waiting runs, pending proposals and chats that ask for permission across projects, with jump-to).
- Not done: refreshing the pull requests when the window gains focus (they refresh when a run ends and when the project is selected again after a few minutes).

## Team plugin

The sidebar's Team plugin screen replaces the Tauri app's Settings → Team plugin, so Native works without the Tauri app installed. It reads and writes through `cucicode_orchestration` and `cucicode_core::secrets`, off the UI thread, and the Tauri app sees every change.

- Plugin card: name, version, source (installed in Claude Code, or a local folder) and folder, with "Use a local plugin folder…" and "Use the installed plugin". Without an enabled plugin that ships `orchestration.json` the screen says so.
- Keys card (the same for every project, kept in the OS keychain): one row per key of the manifest with its env name, set or not set, a "where to get it" link, the help text, a masked input, Save and Remove, and the keys that are worked out from two others.
- Settings for the selected project: the settings whose `when` holds, as a switch, a select (options from the manifest or from the setting's options script, with the current value kept and an empty "Not chosen" option for scripts, script errors shown under the row) or a text or number input saved with Save, Enter or on leaving the field. Personal, kept in `.claude/cucicode/settings.local.json`.
- Repos card: each repo with its status (no git, removed, onboarded, not onboarded), path, base, protected branches and components, Keep or Remove, and "+ Add repo" with a folder picker.
- Mockups card for the selected project, over `cucicode_orchestration::mockups`, like the orchestration tool's Mockups page: the mockups location and import location (a folder, or a Bitbucket folder link such as `https://bitbucket.org/team/docs/src/main/mockups`) saved with Save or Enter, errors shown; Reload, Update (brings every linked folder up to date; it also runs each time the screen opens), "Import a file…" and "Import a folder…" (a folder is folded into one page) with the system dialog, and "Pull from ticket" when the plugin declares the `mockups.pull` script. The mockups are listed in sections: the mockups location, each repo's `.mockups/` (left out when empty) and the import location, each marked Local or Bitbucket; a linked one shows its branch, last update, its error and Update, and the location a commit message and Publish, with how many files are not published. Mockups are newest first with their title, file name, age, size and a "not published" mark. The picked mockup (else the newest) has "Open in the browser" (Native has no webview, so this replaces the live preview), Undo with the count of kept versions (not in the import location), "Save a copy…" with a save dialog, and Attach to a ticket when the plugin declares `mockups.attach`, showing the link or the error. The list is read again every 2 s while the card is drawn, so an agent's edits show as they happen; all disk, git and script work runs off the UI thread.
- Chats get the mockups location as `ORCH_MOCKUPS_DIR` through the plugin context of `chat.open`, and when it is outside the project's repos (a Bitbucket link's checkout) it is added to the chat's `permissions.additionalDirectories`, so agents can work in it.
- Without a selected project only the plugin and keys show, with "Select a project to change its plugin settings."
- After a change the plugin bar reloads, so "Keys not set" updates.

## Personal projects

The sidebar's Personal projects screen turns the GitHub workflow of `cucicode-extras` (ADR 54) on or off for the selected project; the choice is kept in `.claude/cucicode/settings.local.json`, so the Tauri app follows it. When it is on, the screen shows the same cards as Team plugin for that workflow: its settings (mode, which issues are listed, the started and in-review labels, the test command) and the repos. The plugin bar, pipelines, Tasks (GitHub issues) and pull request chips then come from it in that project only. It needs the `gh` CLI signed in (`gh auth login`); there are no keys.

## Layout of the code

`pipelines/` holds the pipeline screens: `logic` and `model` have no GPUI (ports of the Tauri app's `orchestrationLogic.ts`, the run state and the event parsing), `host` is the orchestrator with its permission and question callbacks, `hub` is the screens' shared state and actions, and `bar`, `form`, `dock` (the run card and the proposal and permission cards of one chat), `panel`, `drawer` and `report` draw them; `tasks` and `inbox` are the Tasks and Inbox panels.

`terminal/` holds the terminal: `keys`, `metrics`, `palette`, `grid` and `emulator` have no GPUI and are tested headless; `view` draws one tab and `panel` holds the tabs. `voice` has the shared recorder (`VoiceModel`) and the composer's control (`VoiceControl`).

Per-screen modules: `usage_screen` and `usage_report`, `addons_screen` and `addons`, `settings_screen` and `preferences`, `session_panel` and `session_list`, `nav` (which screen is shown), `pickers` (effort and style), `mcp`, `git_badge`, `rewind`.

Pure logic lives in plain modules with tests beside the screens: `attachments` (reading files, the `chat.send` shape), `queue`, `autocomplete` (slash and file menus), `diff` (line diffs of tool inputs), `tabs` (open chats and event routing), `timeline` (events folded into rows), `format`, `info`. `chat` is one chat's screen, `rows` draws the transcript rows, `app` is the root with the sidebar and the tab strip.

## Checks

`cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. The tests are headless and run the fake CLIs in `crates/agent/tests/fixtures` and `tests/fixtures` (the echo CLI reports the content blocks it received, which is how attachments are checked). The pipeline tests (`pipelines_ui`) run a fixture pipeline end to end with fake stage executors, the fixture plugin in `tests/fixtures/plugin` for the tasks, pull request and command scripts, and the MCP fake CLI for a chat that proposes a pipeline. `cargo test --test app real -- --ignored` runs the screens against the real `claude` CLI on Haiku and spends usage.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

The Windows executable and installer are built from this repository by GitHub Actions (`.github/workflows/release-native.yml`) and signed only after a person approves each release in SignPath. The artifact configurations SignPath applies are in `.signpath/artifact-configurations`.

| Role | Members |
|---|---|
| Authors and committers | [EmiCuciu](https://github.com/EmiCuciu) |
| Reviewers | [EmiCuciu](https://github.com/EmiCuciu) |
| Approvers | [EmiCuciu](https://github.com/EmiCuciu) |

## Privacy

CuciCode Native collects no telemetry and sends nothing about you or your use of it to its authors. It connects to other systems only for what you use:

- **GitHub**, when it starts, to check for a newer `native-v*` release and to download an update you accept. Set `CUCICODE_NATIVE_NO_UPDATE_CHECK=1` to turn the check off.
- **Anthropic**, through the `claude` command you installed and signed in to: your chats go to Claude under your own account and Anthropic's terms, and the usage meter reads your plan's usage there.
- **NVIDIA NIM**, through OpenCode, only in chats where you pick an NVIDIA model after saving your own NVIDIA API key.
- **Hugging Face**, once, to download the Whisper speech model when you set up push-to-talk. Your voice is transcribed on your computer and never leaves it.
- **GitHub, Bitbucket, Linear, Jira or Kaneo**, only through the team or personal workflow plugin you install, with the keys you give it, for the projects you open.

API keys you save are kept in your operating system's credential store.
