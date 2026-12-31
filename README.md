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
| Native trial | GPUI, evaluated for a future native interface (`apps/native`); not used by the app |

## Install

Download the Windows installer, or on Linux (x64) the `.deb`, from [Releases](https://github.com/EmiCuciu/CuciCode/releases). On any Linux distribution (Debian, Ubuntu, Arch and others), one script installs, upgrades and uninstalls it; [docs/INSTALL-LINUX.md](docs/INSTALL-LINUX.md) gives the commands and explains why upgrades go through it. There is no AppImage, because AppImage packaging cannot read the bundled `claude` binary. On macOS (Apple silicon), open the `.dmg` and drag CuciCode into Applications. The app is not notarized by Apple, so macOS reports it as damaged or from an unidentified developer; clear the download flag once with `xattr -cr /Applications/CuciCode.app`, then open it. Opened from the Finder, it adopts the PATH of your login shell, so `git`, `gh` and `node` from Homebrew or `~/.local/bin` are found. The Windows and macOS apps update themselves from signed releases; on Linux, run the install command again. Sign in once with `claude` in a terminal; CuciCode uses that login and never handles credentials.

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
