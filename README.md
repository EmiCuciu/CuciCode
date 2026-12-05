# CuciCode

A desktop workspace for Claude Code that makes agentic software development visible, controllable and repeatable.

CuciCode runs Claude Code through the official Claude Agent SDK and shows every step of its work: messages, tool calls, subagents, hooks, permissions and cost. It does not replace Claude Code or keep its own copy of the configuration. It reads and edits the same files Claude Code uses (`~/.claude`, `<project>/.claude`), so a project set up in CuciCode behaves the same when opened with `claude` in a terminal.

## What it does

| Area | What you get |
|---|---|
| Transparent sessions | Chat with a live timeline of tool calls, nested subagent threads, hook runs and permission requests, with context, rewind and per-turn cost |
| Agentic workflows | Plan, stories, build, review and merge as approval-gated pipelines, each story in its own git worktree; or a team plugin's own pipelines, with their commands and settings |
| Guardrails | Code Rules, protected paths, branch protection and tool budgets enforced by hooks, so they hold in the app and in the terminal alike |
| Toolkit | Agents, skills, commands, MCP servers, plugins, marketplaces and memory, with secrets kept in the operating system keychain |
| Usage and cost | Token and cost figures per session and project, plan limits, and tips grounded in the recorded usage |
| Daily work | Integrated terminal, local voice input, Rust Mode, a command palette, notifications and signed automatic updates |

## Plugins

CuciCode ships two Claude Code plugins in the marketplace at the repository root:

- **`cucicode-extras`**, for every project and beside a team plugin such as nexttech-toolkit: the guard hooks behind CuciCode's settings, the `rust-dev` and `rust-checks` agents, the `rust` skill, and the ADHD Caveman output style.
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
| CuciCode Native | GPUI through gpui-kit, on the Rust engine (`apps/native`); a separate, experimental app |

## CuciCode Native (experimental)

A second, smaller app drawn with GPUI: projects, sessions, the chat with tool rows, permission and question cards, model and permission mode, context and cost. It runs Claude Code through the Rust engine in the same process, with no Node and no webview, and installs beside the main app. Install it with the setup file from the newest `native-v*` pre-release; it updates itself from later native releases and needs the `claude` CLI on the PATH. See [apps/native/README.md](apps/native/README.md).

## Install

Download the Windows installer from [Releases](https://github.com/EmiCuciu/CuciCode/releases). The app updates itself from signed releases. Sign in once with `claude` in a terminal; CuciCode uses that login and never handles credentials.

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
