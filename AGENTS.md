# CuciCode

A desktop UI for Claude Code that makes an agentic workflow visible and controllable. Read `docs/ARCHITECTURE.md` before changing how parts talk to each other, and `docs/DECISIONS.md` before reversing a choice recorded there.

## Layout

| Path | What |
|---|---|
| `crates/core` | Rust core without a window: projects, settings, git, toolkit, stories, checks, usage |
| `crates/orchestration` | Rust: the team plugin's manifest, settings, keys and chat context, and the pipeline engine (ADR 50) |
| `crates/terminal` | Rust: the user's shell in a pseudo-terminal (spawn, write, resize, kill), output through a callback |
| `crates/voice` | Rust: push-to-talk recording, Whisper model download and storage, local transcription, progress through a callback |
| `crates/agent` | Rust engine for chats and stored sessions over the `claude` CLI's stream-json protocol; used when Agent engine is Rust (beta) |
| `apps/native` | CuciCode Native: a GPUI client on `crates/agent` and `crates/core`, without Node or a webview; its own Cargo workspace, released from the `gpui` branch as `native-v*` pre-releases |
| `apps/desktop/src-tauri` | Tauri shell: commands and events over the crates, sidecar supervisor, event wrappers for terminal and voice |
| `apps/desktop/src` | UI: React, TypeScript, Vite, Tailwind, Zustand; `features/<area>` per screen area |
| `sidecar` | Node process on the Claude Agent SDK that runs chats and pipelines |
| `packages/protocol` | zod schemas shared by the UI and the sidecar |
| `plugin/cucicode-extras` | The plugin for every project, beside any team plugin: guard hooks, Rust agents and skill, the ADHD Caveman output style |
| `plugin/cucicode` | The workflow plugin for projects without a team plugin: roles, stage skills, the delegation rule |

## Commands

| Check | Run from the repository root |
|---|---|
| Types | `npm run typecheck` |
| UI and sidecar tests | `npm test` (also runs the plugin hook tests) |
| Rust lints and format | `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all -- --check` (settings in `rustfmt.toml`) |
| Rust tests | `cargo test --workspace` (after changing a command or a type it returns: `UPDATE_BINDINGS=1 cargo test -p cucicode --test bindings`) |
| Run the app | `npm run dev` |
| CuciCode Native | `cargo test` and `cargo clippy --all-targets -- -D warnings` from `apps/native` (only after changing it) |

## Rules

- The project rules in `.claude/rules/` apply to every change.
- Never commit to `main`: one branch per change, merged after review.
- Rust: tests live in each crate's `tests/` folder (unit tests in `tests/unit/`, linked with `#[path]` so they keep private access); no `unsafe`, no `unwrap`/`expect`/`panic!`/`println!` outside tests (enforced by `[workspace.lints]` in the root `Cargo.toml`); errors are `AppError` (`thiserror`); diagnostics go through `log`.
- UI: pure logic lives in `*Logic.ts` files with a `*.test.ts` beside them; components stay thin.
- Every user-visible change updates the doc that describes it.
