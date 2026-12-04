# CuciCode

A desktop UI for Claude Code that makes an agentic workflow visible and controllable. Read `docs/ARCHITECTURE.md` before changing how parts talk to each other, and `docs/DECISIONS.md` before reversing a choice recorded there.

## Layout

| Path | What |
|---|---|
| `apps/desktop/src-tauri` | Rust core (Tauri 2): projects, settings, git, toolkit, orchestration, voice, terminal |
| `apps/desktop/src` | UI: React, TypeScript, Vite, Tailwind, Zustand; `features/<area>` per screen area |
| `sidecar` | Node process on the Claude Agent SDK that runs chats and pipelines |
| `packages/protocol` | zod schemas shared by the UI and the sidecar |
| `plugin/cucicode` | The Claude Code plugin CuciCode ships: agents, skills, hooks, rules |

## Commands

| Check | Run from the repository root |
|---|---|
| Types | `npm run typecheck` |
| UI and sidecar tests | `npm test` (also runs the plugin hook tests) |
| Rust lints | `cargo clippy --all-targets -- -D warnings` in `apps/desktop/src-tauri` |
| Rust tests | `cargo test` in `apps/desktop/src-tauri` |
| Run the app | `npm run dev` |

## Rules

- The project rules in `.claude/rules/` apply to every change.
- Never commit to `main`: one branch per change, merged after review.
- Rust: no `unsafe`, no `unwrap`/`expect`/`panic!`/`println!` outside tests (enforced by `[lints]` in `Cargo.toml`); errors are `AppError` (`thiserror`); diagnostics go through `log`.
- UI: pure logic lives in `*Logic.ts` files with a `*.test.ts` beside them; components stay thin.
- Every user-visible change updates the doc that describes it.
