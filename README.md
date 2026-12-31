# CuciCode

A desktop workspace for Claude Code that makes agentic software development visible, controllable and repeatable.

CuciCode runs Claude Code through the official Claude Agent SDK and shows every step of its work: messages, tool calls, subagents, hooks, permissions and cost. It does not replace Claude Code or keep its own copy of the configuration. It reads and edits the same files Claude Code uses (`~/.claude`, `<project>/.claude`), so a project set up in CuciCode behaves the same when opened with `claude` in a terminal.

## What it does

| Area | What you get |
|---|---|
| Transparent sessions | Chat with a live timeline of tool calls, nested subagent threads (in Native each subagent row says whether it is running, done, failed or stopped, also for one started in the background, and the Subagents side panel lists them with their current step, tool uses and time), hook runs and permission requests, with context, rewind and per-turn cost |
| Agentic workflows | Plan, stories, build, review and merge as approval-gated pipelines, each story in its own git worktree; or a team plugin's own pipelines, with their commands and settings |
| Guardrails | Code Rules, protected paths, branch protection and tool budgets enforced by hooks, so they hold in the app and in the terminal alike |
| Toolkit | Agents, skills, commands, MCP servers, plugins, marketplaces and memory, with secrets kept in the operating system keychain |
| Usage and cost | Token and cost figures per session and project, plan limits, and tips grounded in the recorded usage |
| Daily work | Integrated terminal, local voice input, Rust Mode, a command palette, notifications, signed automatic updates, and a choice of UI font and code font (any installed font) in Settings → CuciCode app |
| Free models | Switch a chat from Claude to OpenCode and work with its free models (Big Pickle and others) without spending the Claude subscription. CLAUDE.md, rules, the output style, hooks and the plugins' agents, commands, skills and MCP servers still apply, the team plugin's pipelines run their stages in OpenCode too, OpenCode sessions show in the sidebar, the conversation carries over when you switch, and the project remembers the choice. With an NVIDIA API key (Settings → CuciCode app), OpenCode chats also reach the NVIDIA NIM models. Settings → CuciCode app → Defaults (Settings in Native) picks the model new chats start with from Claude, OpenCode and NIM in one list, and Pipeline models gives each pipeline its own model (a strong one to ship a ticket, a light one to review a pull request); every pipeline first updates its base branch. Every model list has a search box to find a model by name. Settings → About lists every model CuciCode can use |

## Plugins

CuciCode ships two Claude Code plugins in the marketplace at the repository root:

- **`cucicode-extras`**, for every project and beside a team plugin such as nexttech-toolkit: the guard hooks behind CuciCode's settings, the `rust-dev` and `rust-checks` agents, the `rust` skill, the `fix-comments` skill (say "fix comments" or "rezolvă comentariile" on a GitHub or Bitbucket PR), the ADHD Caveman output style, and a GitHub workflow for personal projects: Ship issue, Fix a bug and Ship pipelines over GitHub Issues and pull requests through the `gh` CLI, turned on per project in Settings → Personal projects (ADR 54).
- **`cucicode`**, the workflow for projects without a team plugin: roles, stage skills and the delegation rule.

Both are installed from Settings → Workflow (CuciCode). See [ADR 44](docs/DECISIONS.md).

## Built with

| Layer | Technology |
|---|---|
| Desktop shell | Tauri 2 and Rust |
| Interface | React, TypeScript, Vite, Tailwind CSS, Zustand |
| Agent runtime | Node.js sidecar on the Claude Agent SDK |
| Contracts | zod schemas shared by the interface and the sidecar; Rust types exported to TypeScript |
| Terminal and voice | xterm.js over a native pseudo-terminal; on-device Whisper transcription |
| CuciCode Native | GPUI through gpui-kit, on the Rust engine (`apps/native`); a separate app that works on its own |

## CuciCode Native

A second app with the same purpose, built for speed: GPUI draws the window straight on the GPU and the Rust engine runs Claude Code in the same process, with no Node and no webview. Each app works on its own, so you can install only the one you prefer; both read the same Claude Code settings, projects and keychain keys, so you can also switch between them. Install it with the setup file from the newest `native-v*` pre-release; it updates itself from later native releases and needs the `claude` CLI on the PATH. See [apps/native/README.md](apps/native/README.md).

### Why Native is lighter and faster

| | CuciCode (Tauri) | CuciCode Native (GPUI) |
|---|---|---|
| Drawing the window | A webview (WebView2 on Windows) renders HTML and CSS built by React | GPUI renders every frame on the GPU (DirectX on Windows), the way the Zed editor does |
| Interface code | React, TypeScript, Tailwind, Zustand, bundled by Vite | Rust only, with gpui-kit components |
| Running Claude Code | A Node.js sidecar on the Claude Agent SDK, which starts the `claude` CLI | The Rust engine (`crates/agent`) talks to the `claude` CLI's stream-json protocol in the app's own process |
| Processes | The app, the webview's browser processes and the Node sidecar | The app and the `claude` CLI |
| Messages between parts | Tauri commands and events, serialized to JSON, plus the sidecar's stdio protocol | Direct Rust calls, no serialization inside the app |
| Long chats | Webview layout and DOM nodes grow with the transcript | A virtualized transcript: only the visible rows are laid out and drawn |
| Pipelines | The Node pipeline engine in the sidecar, or the Rust one for projects whose chats use OpenCode | The Rust pipeline engine (`crates/orchestration`) |
| Installer | About 154 MB (v0.3.0) | About 12 MB (v0.2.1) |
| Updates | The `v*` releases | The `native-v*` pre-releases |
| What it shares | Rust crates `core`, `orchestration`, `terminal` and `voice`, the plugins, and the settings files | The same |

The Tauri app still has screens Native does not: the Workflow settings (code rules, roles and model routing, checkpoints), CuciCode's own story pipeline, the toolkit editor and the learning panels. Native is a pre-release and gets those features in later versions.

## Install

Download the Windows installer from [Releases](https://github.com/EmiCuciu/CuciCode/releases). The app updates itself from signed releases. Sign in once with `claude` in a terminal; CuciCode uses that login and never handles credentials.

For OpenCode chats, install OpenCode with `npm install -g opencode-ai`. No login is needed for the free models. See [ADR 52 and 53](docs/DECISIONS.md) for what OpenCode chats do and do not support.

## Develop

```sh
npm install
npm run dev
```

| Check | Command |
|---|---|
| Types | `npm run typecheck` |
| UI, sidecar and plugin tests | `npm test` |
| Rust lints and format | `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all -- --check` |
| Rust tests | `cargo test --workspace` |

## Documentation

- [Architecture](docs/ARCHITECTURE.md): processes, protocol, layout and internals
- [Workflows](docs/WORKFLOWS.md): how the pipelines and plugins are set up and used
- [Decisions](docs/DECISIONS.md): the architecture decision records
- [Roadmap](docs/ROADMAP.md): phases and status
- [AGENTS.md](AGENTS.md): conventions for contributors and coding agents
