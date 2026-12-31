# Decisions

Short architecture decision records. Newest last.

## 1. Use the author's subscription login, never touch credentials (2026-11-16)

**Context.** The Agent SDK drives the Claude Code binary, which already holds the author's login. Anthropic's terms forbid third-party developers from offering claude.ai login to their users or handling their credentials; a personal, undistributed app is not addressed explicitly.

**Decision.** Use the existing login, under three conditions: CuciCode never reads or stores `.credentials.json` or any token; it runs only the unmodified binary bundled with the SDK; it is not distributed to others with subscription auth.

**Consequence.** The sidecar strips credential environment variables so the login is used. Sharing the app with teammates needs API keys or a confirmation from Anthropic first.

## 2. One `query()` in streaming-input mode per chat (2026-11-16)

**Context.** The SDK's experimental session API (`createSession`/`send`/`stream`) was removed. `query()` accepts either a single prompt or an async stream of user messages; only the stream form supports interrupting, changing model and changing permission mode on a live session.

**Decision.** Each open chat owns one `query()` fed by an in-memory queue. Sessions are resumed by explicit session ID, never by "most recent in this directory".

**Consequence.** Several chats can run at once, each as its own Claude Code process.

## 3. "Queue" and "Interrupt and send" instead of "steer" (2026-11-16)

**Context.** The documented SDK processes user messages one after another; there is no documented way to inject an instruction into a turn that is already running.

**Decision.** While an agent is running, the UI offers Queue (processed after the current turn) and Interrupt and send.

**Open point.** The SDK's types include an undocumented `priority: 'now' | 'next' | 'later'` field on user messages. The protocol already carries it; whether `now` gives true mid-turn steering is to be tested.

## 4. CuciCode's own settings live in `.claude/cucicode/` (2026-11-16)

**Context.** The docs list the paths Claude Code reads inside `.claude` but do not say what happens to unknown folders.

**Decision.** Keep `cucicode/settings.json` and `cucicode/settings.local.json` inside `.claude` at user and project scope.

**Evidence.** Tested with Claude Code 2.1.325: a project with `.claude/cucicode/settings.json` containing a bogus `model` and a `permissions` block ran normally, printed no warnings, did not apply the values and left both files byte-identical.

## 5. Normalise SDK messages in the sidecar (2026-11-16)

**Context.** The SDK emits about forty message types, some of them large and versioned with Claude Code.

**Decision.** The sidecar converts them to a small set of typed timeline events defined in `packages/protocol`. Rust forwards events without interpreting them. Unknown message types become `raw` events rather than being dropped.

**Consequence.** An SDK upgrade touches one file (`normalize.ts`) and its tests. The UI never depends on SDK types.

## 6. Session history through the SDK, not by parsing transcripts (2026-11-16)

**Context.** Transcript files under `~/.claude/projects` are documented as an internal format that may change.

**Decision.** List, read, rename, fork and delete sessions with the SDK's functions (`listSessions`, `getSessionMessages`, `renameSession`, `forkSession`, `deleteSession`). Full-text search, which the SDK does not offer, will read the files behind a single adapter.

## 7. Windows first (2026-11-16)

**Context.** The spec said macOS first; the author's machine is Windows 11.

**Decision.** Develop and test on Windows. Avoid Windows-only APIs without a fallback so macOS and Linux stay possible.

## 8. npm workspaces, exact versions (2026-11-16)

**Decision.** One repository with npm workspaces (`packages/*`, `sidecar`, `apps/*`). `.npmrc` sets `save-exact=true`; Rust crates are pinned with `=` requirements.

## 9. Git through the `git` command line, not libgit2 (2026-11-16)

**Context.** The Rust core needs branch, clean/dirty and remote for each project now, and worktrees, diffs and merges later. The `git2` crate (libgit2) has limited worktree support and can behave differently from the user's own git (credentials, config, hooks).

**Decision.** Run the installed `git` and parse its machine-readable output (`status --porcelain=v2 --branch`).

**Consequence.** CuciCode behaves exactly like git in the user's terminal and needs no native build step for git. The parsing functions are pure and unit-tested.

## 10. How effective settings are computed (2026-11-16)

**Context.** The UI must show each setting's effective value and the scope and file it comes from. The docs state that scalars are overridden by the higher scope and that lists such as `permissions.allow` are combined across scopes; they do not say how nested objects or hooks combine.

**Decision.** `settings/claude.rs` resolves in this order: managed, project local, project, user. A scalar takes the highest scope that defines it. Lists are combined, highest first, without duplicates. Objects are resolved one level deep, so `permissions.allow` and `env.NAME` are separate rows. Within the managed tier the first source present wins: machine policy (Windows registry HKLM), then `managed-settings.json` with its drop-in directory, then user policy (HKCU).

**Limits.** Server-managed settings delivered by claude.ai are not read, and command-line `--settings` does not apply to a UI. The one-level object rule is an assumption to confirm by experiment before Phase 2 makes settings editable.

## 11. The sidecar runs from the repository in development (2026-11-16)

**Decision.** The Rust core starts `node sidecar/dist/sidecar.mjs`, located relative to the source tree (overridable with `CUCICODE_SIDECAR` and `CUCICODE_NODE`). The sidecar starts on the first request and is restarted on the next request if it exits.

**Consequence.** Installer packaging (bundling Node and the SDK next to the executable) is not done; bundling is switched off in `tauri.conf.json` until then.

## 12. The Toolkit reads files itself but changes shared state through Claude Code (2026-11-16)

**Context.** The Toolkit must list everything Claude Code can load and let the user change it. Some of it is plain files CuciCode can own (agents, skills, commands, output styles, rules, settings files). Some lives in files Claude Code rewrites all the time or manages with its own logic: MCP servers in `~/.claude.json`, installed plugins, marketplaces.

**Decision.** Scanning is done in Rust by reading files directly (`toolkit/`), which is fast and works with no session running. Markdown items and settings keys are written directly, at the scope the user picks. MCP servers, plugins and marketplaces are changed only by running the `claude` command (`claude mcp add-json`, `claude plugin install`, `claude plugin marketplace add`, ...), wrapped in `claude_cli.rs`.

**Consequence.** CuciCode never corrupts `~/.claude.json` and automatically follows Claude Code's own rules for plugins. The cost is that those actions are slower and their errors are the CLI's text. Plugin and managed items are read-only; "Duplicate" copies one into a scope the user owns.

## 13. Precedence rules are encoded once, with their source stated (2026-11-16)

**Decision.** `toolkit/conflicts.rs` holds the order in which same-named items win: agents and output styles (managed, project, user, plugin), skills (managed, user, project), MCP servers (local, project, user, plugin), and "a skill beats a command of the same name". Each conflict shown in the UI carries the rule as a sentence.

**Limit.** The order for two commands with the same name is not documented; CuciCode assumes it follows skills and says so in the UI.

## 14. Secrets go to the OS keychain and are referenced as `${NAME}` (2026-11-16)

**Context.** `.mcp.json` is usually committed, so tokens must not be written into it. Claude Code expands `${VAR}` in MCP configuration from its environment.

**Decision.** In the add-server form, a value marked secret is stored in the OS keychain (`secrets.rs`, service `cucicode`) and the configuration gets `${NAME}` instead. Only the list of secret names is kept in `~/.claude/cucicode/settings.json`. When CuciCode starts a session, the Rust core adds the secrets to that session's environment; the values never pass through the UI.

**Consequence.** The committed file is safe. The trade-off against "identical in a terminal": a terminal `claude` needs the same variables set by the user, and the form says so.

## 15. Settings forms come from a vendored copy of the published schema (2026-11-16)

**Decision.** `apps/desktop/src/assets/claude-code-settings.schema.json` is a copy of `https://json.schemastore.org/claude-code-settings.json` (142 keys). The settings screen builds its list, descriptions and input types from it; keys found in files but missing from the schema are still shown and editable as JSON.

**Consequence.** No network access at run time and no hand-written form per setting. The copy must be refreshed when Claude Code adds settings. Writing a setting replaces one top-level key in one scope's file and leaves the rest of the file, including key order, untouched.

## 16. Pipeline stages are plugin skills; CuciCode only sequences them (2026-11-16)

**Context.** The pipeline (brainstorm, plan, stories, build, review) could be coded inside the app, or expressed in Claude Code's own terms.

**Decision.** Each stage is a skill in the CuciCode plugin (`/cucicode:plan`, `/cucicode:stories`, `/cucicode:build`, `/cucicode:fix`, `/cucicode:review`, `/cucicode:onboard`) and each role is a normal subagent file. Stages hand off through files (`Plans/`, `Stories/`), never through conversation history. The app sends the stage's slash command and waits at checkpoints.

**Consequence.** The whole workflow runs from a plain `claude` terminal with the plugin installed. Sessions can be cleared between stages, which keeps context small.

## 17. The pipeline engine is a pure function, separate from the driver (2026-11-16)

**Decision.** `features/workflow/pipeline.ts` exports `step(run, event, config)`, which returns the next run and a list of effects (`send_main`, `start_worker`, `run_checks`, `merge`, ...). It performs nothing. `workflowStore.ts` is the driver: it performs the effects (sessions, worktrees, checks, merge) and feeds results back as events.

**Consequence.** Every rule is unit-tested without running an agent: approval gates, the parallel limit, dependency order, the fix-round limit, "no review before checks pass". The run is saved to `.claude/cucicode/pipeline.local.json` after each step.

## 18. CuciCode creates the story worktrees and runs one session per story (2026-11-16)

**Context.** The spec was first amended to use Claude Code's `isolation: worktree` for the worker subagent. That hides the worktree's path and branch from the app, which then cannot run checks in it, show its diff or merge it.

**Decision.** CuciCode creates `.claude/worktrees/<story-id>` on branch `story/<story-id>` (the same folder Claude Code uses for its own worktrees) and starts a separate session there for each story. The worker agent file keeps `isolation: worktree` for terminal use.

**Consequence.** Each worker has its own timeline, stories run in parallel up to a limit, and diff, merge and discard are plain git on a known branch. Plan and story files are committed before building, because a worktree only contains what is committed. On Windows the worker's process is ended before its folder is removed, since a running process locks its working directory.

## 19. The app verifies; it does not trust an agent's report (2026-11-16)

**Decision.** After every worker turn CuciCode commits the worktree itself, then runs the project's check commands itself (`checks.rs`) and reads the exit codes. Reviewers start only when all checks pass. Failing output goes back to the worker, up to a configurable number of rounds; after that the story stops and appears in the Inbox.

**Consequence.** Review is never spent on code that does not build, and a worker cannot pass by claiming success. Check commands are auto-detected from the project's build files and can be overridden per project.

## 20. Workers get narrow permissions, not a bypass (2026-11-16)

**Context.** A worker must edit files, run the checks and commit without stopping for every prompt. Running it with all permissions bypassed would remove the protection the user relies on.

**Decision.** Worker sessions use `acceptEdits` plus session-only allow rules for exactly the project's check commands and basic git (`status`, `diff`, `log`, `show`, `add`, `commit`). Anything else still raises a permission request, which appears in the Inbox. Protected paths are enforced by a plugin hook that runs regardless of permission mode.

**Evidence.** Verified with real runs: without the rules the worker was denied `npm test` and `git commit`; with them it tested and committed, and compound shell commands outside the rules were still denied.

Pipeline stages of a team plugin no longer follow this: they run in `auto` mode (ADR 48). CuciCode's own story workers still do.

## 21. A turn ended by the usage limit is not a finished turn (2026-11-16)

**Context.** When the subscription window runs out, Claude Code ends the turn with a `success` result whose text is "You've hit your 5-hour limit". Treated as success, the pipeline would run checks and review on work that was never done.

**Decision.** The driver watches for the `rate_limit` event with status `rejected` (and, as a fallback, the limit message itself) and reports that turn as stopped. A main-thread stage waits with a "Run it again" action; a story is marked failed with the reason and can be retried.

## 22. A subagent role's model is changed in the agent's own file (2026-11-16)

**Context.** The routing table lets the user set model and effort per role. For the main thread and workers CuciCode starts the session and can pass those values. Subagent roles (planner, story writer, explorer, reviewers) are started by Claude Code, which reads the model from the agent file.

**Decision.** For subagent roles the table edits the `model` and `effort` lines of the agent file (`features/toolkit/frontmatterEdit.ts`). If the role uses a read-only agent, such as CuciCode's own, the agent is first copied into the project's `.claude/agents` and the role is pointed at the copy. The same copy step is the "create a new one from CuciCode's template" choice.

**Consequence.** There is no CuciCode-only model override: the terminal sees exactly what the table shows. The cost is that changing a model on a plugin agent creates a project file.

## 23. Two kinds of rewind (2026-11-16)

**Decision.** In a chat, "rewind files to here" on a user message uses Claude Code's file checkpointing (`enableFileCheckpointing`, `Query.rewindFiles`) with a dry-run preview first. In the pipeline, every worker turn is a git commit on the story branch, and "rewind to here" resets the branch to one of them (`git_ops::story_reset`).

**Limits.** File checkpointing restores files changed by Claude's edit tools only, not by shell commands or subagents, and does not rewind the conversation. The story reset accepts only commits between the story's branch point and its head.

**Evidence.** `sidecar/scripts/rewind-smoke.ts` runs a real session that creates a file, previews the rewind, applies it and checks the file is gone.

## 24. Pull requests through the host's API, with a token the agents never see (2026-11-16)

**Decision.** With push mode "pull request", approving a story pushes its branch with the user's normal git credentials and opens a pull request through the GitHub or Bitbucket REST API (`git_host.rs`) instead of merging locally. The API token is stored in the OS keychain under a `CUCICODE_` name. Secrets with that prefix are excluded from the environment given to sessions.

**Limits.** Stories that depend on a story sent as a pull request start from the base branch without its changes until it is merged on the host. "Require CI before merge" is left to the host's branch protection, because CuciCode does not merge pull requests. The API calls are unit-tested for request shape and response parsing but have not been run against a live host.

## 25. Onboarding an existing project uses the same engine (2026-11-16)

**Decision.** Map, baseline, scope, audit and backlog are a second stage list in the same state machine (`kind: 'onboard'`). Each stage sends `/cucicode:onboard <stage>` to the main thread, writes one file under `Plans/onboarding/`, and always waits for approval, because each stage's output is what the next one trusts.

## 26. Usage figures come from Claude Code's own cache and from transcripts (2026-11-17)

**Context.** The spec asked for the 5-hour window and weekly limit, labelled as estimates if no exact figure is available. The SDK only reports limits when their state changes (`rate_limit_event`), and there is no documented usage API.

**Finding.** Claude Code stores the last utilisation it fetched from Anthropic in `~/.claude.json` (`cachedUsageUtilization`: percentage and reset time for the 5-hour and 7-day windows, plus the fetch time). This is an undocumented internal field.

**Decision.** Show those percentages as "reported" with the time they were fetched, mark a window as stale once its reset time has passed, and label the run-out projection an estimate. Token breakdowns are counted from transcripts, reading each assistant message's `usage` once (a message can appear on several lines). Both readers are isolated in `usage.rs`, so a format change touches one file.

**Consequence.** No CuciCode-side accounting is needed, and the numbers match what Claude Code itself shows. If Claude Code stops caching the figures, the meters show "no data" and the token tables still work.

## 27. Code Rules guidance is a project rules file, not plugin content (2026-11-17)

**Context.** The spec said Code Rules are stored in the CuciCode plugin. Claude Code does not load instruction files from plugins, and installed plugins are read-only copies.

**Decision.** Guidance rules live in `.claude/rules/cucicode-code-rules.md`, created and edited from Settings → Workflow. Enforcement stays in the plugin as hooks, because hooks are code that must run in every session, including the terminal.

**Consequence.** The rules are loaded natively, can be committed for the team, and the code-rules reviewer reads them with the rest of `.claude/rules/`. The hook tests run real files through the same script Claude Code runs.

## 28. "Explain" is built from the event, not asked of a model (2026-11-17)

**Decision.** Each explanation is assembled from the event's own fields (which tool, which hook and its exit code, token counts before and after compaction) plus a link to a Concepts page written from the documentation.

**Consequence.** Explain is instant, always the same for the same event, costs no usage, and cannot invent behaviour. It cannot answer follow-up questions; for that, ask in the chat.

## 29. The terminal pane is a real shell, used for terminal-only commands (2026-11-17)

**Decision.** `portable-pty` runs the user's shell; `xterm.js` renders it. The commands that need it are taken from Claude Code's own `terminal_slash_commands` list rather than a hardcoded one, and open as `claude '/command'`, a new terminal session that does not resume the chat's session (two processes writing one session would diverge).

**Finding.** On Windows, ConPTY asks the terminal for the cursor position (`ESC[6n`) at start-up and waits for the answer before producing any output. xterm.js answers it automatically; the test that runs a real command through ConPTY answers it explicitly.

## 30. The new-project wizard reports each step and never rolls back (2026-11-17)

**Decision.** Local steps run in one Rust call that returns a result per step; remote creation, plugin installation and opening the project follow as separate calls. A failed step is shown with its error and the earlier steps are kept.

**Consequence.** A half-created project is visible and fixable rather than silently deleted, which matters once a remote repository exists. The starter templates are minimal and each passes its own test command (verified for Node in a test). Remote creation through the GitHub and Bitbucket APIs is tested for request shape only, not against a live host.

## 30. Usage limits are fetched live; `/usage` opens the Usage screen (2026-11-17)

**Context.** Decision 26 relied on `cachedUsageUtilization`, which only changes when Claude Code itself fetches, for example when `/usage` runs in the terminal.

**Decision.** `usage.rs` asks Anthropic's OAuth usage endpoint for the 5-hour and weekly figures, using the login token Claude Code stores in `.credentials.json`, and falls back to the cached figures when the token is missing, expired or the request fails. The endpoint and beta header can be overridden with `CUCICODE_USAGE_URL` and `CUCICODE_USAGE_BETA`. The Usage screen and top bar re-read every minute. `/usage` in the composer opens the Usage screen instead of asking Claude Code.

**Consequence.** The endpoint is undocumented and may change; the fallback keeps the screen working. CuciCode never refreshes the token, so an expired login shows cached figures until Claude Code runs once.

## 31. The team plugin drives the workflow; CuciCode's own pipeline is the fallback (2026-11-24)

**Context.** The team ships `nexttech-toolkit`: agents, skills, rules, hooks and MCP servers for Claude Code, plus `orchestration.json` and `pipelines/*.yaml`, which Claude Code ignores and an app is expected to run (its contract is `docs/plugin-contract.md` in the orchestration-tool repository). The author now works with that plugin.

**Decision.** CuciCode runs whatever enabled, installed plugin ships `orchestration.json` (or a local plugin folder chosen in Settings → Team plugin, for working on the plugin). Behaviour comes from the plugin, not app code: its commands become buttons over the chat, its pipelines run on an engine ported from the orchestration tool into the sidecar (`sidecar/src/orchestration`), its keys and settings become environment variables of every session and script CuciCode starts. Projects whose plugins declare no `orchestration.json` keep CuciCode's own story pipeline (ADR 16–19). The Rust core finds the plugin, reads `orchestration.json`, converts the pipeline YAML to JSON (yaml-rust2, already a dependency) and builds the environment, so keys go from the keychain to the sidecar without passing through the UI. The UI cannot call `orchestration.*` sidecar methods directly; `pipeline.*` calls get the context added by the core.

**Consequence.** One definition of the team's process serves the terminal (`/nexttech-toolkit:ship-ticket`) and CuciCode. Pipeline stages are short SDK sessions run as the plugin's agents with `settingSources: ['project', 'local']` and the plugin passed explicitly, so a stage loads neither the user's MCP servers nor their other plugins. Tool approvals from stages show as permission cards in the chat that started the run. When a run ends, its outcome is prepended to the chat's next message instead of starting a model turn. The chat agent can propose a pipeline through an in-process `run_pipeline` tool; starting one always waits for the user.

## 32. A `python3` shim for the sessions CuciCode starts on Windows (2026-11-24)

**Context.** The plugin's guard hooks run as `python3 script.py`. On Windows `python3` is often only the Microsoft Store placeholder, which fails with a non-blocking error, so the hooks that keep agents off `.env` files and protected branches would silently do nothing.

**Decision.** When `python3` does not run but the `py` launcher does, CuciCode writes `python3` (for Git Bash) and `python3.cmd` (for cmd) forwarding to `py -3` into `~/.claude/cucicode/bin` and puts that folder first on the PATH of the sessions and scripts it starts. Plugin `.py` scripts that CuciCode runs itself use `py -3` directly.

**Consequence.** The plugin's hooks work in CuciCode without changing the plugin or the user's system PATH. A terminal `claude` session on the same machine still needs a working `python3`.

## 33. Each pipeline run gets its own chat (2026-12-04)

**Context.** Runs started from the plugin bar showed in the project's main chat, so several runs and the user's own conversation interleaved, and asking about one run meant the agent saw all of them.

**Decision.** A run started from a button, the Tasks list or onboarding gets a chat of its own, `<projectId>::run:<uuid>`, opened as a tab over the conversation. A run the chat agent proposed through `run_pipeline` stays in the chat that proposed it. The chat tools `pipeline_status` and `resume_pipeline` answer only about runs whose chat is the asking chat. Pipeline stage sessions are saved (so a failed stage can be resumed) and their ids are kept in `stage-sessions.json` next to the runs, so the project's session list leaves them out.

**Consequence.** Each run reads as one conversation with its own context, and the main chat stays the user's. Run chats are not part of CuciCode's own story pipeline: its chat-event handler ignores them.

## 34. Requests are routed by a rule; the branch rule is a hook (2026-12-04)

**Context.** Every request went the same way: small questions and one-line fixes paid for worker agents, and nothing stopped an agent from writing on `main`.

**Decision.** The session-start rule (`rules/delegation.md`) routes each request: a question is answered in the chat (no tools for general knowledge), a tiny change (about 3 lines, one file, no new behavior, interface, schema or config) is made directly and checked, anything bigger goes to workers or a pipeline. The user can force a path. Classifying with a model on every prompt was rejected: it would add a model call to every message, while the rule costs a few hundred tokens once per session. The branch rule is not left to the model: a `PreToolUse` hook refuses edits on protected branches and in folders without git, and the shell guard refuses commit, merge and push there (the initial commit of a new repository is allowed). In a parent folder of repositories, the branch of the repository holding the file decides.

**Consequence.** Questions and tiny fixes cost one turn. "Never on main" holds in the app and in the terminal, for every agent that loads the plugin. CuciCode's own git operations (merging approved stories) run in the Rust core and are not affected.

## 35. A short, pinned list of add-ons, off until turned on (2026-12-04)

**Context.** Third-party plugins promise lower token use (ponytail, caveman, i-have-adhd), but each one adds hooks and context to every session, and installing one runs someone else's code.

**Decision.** Settings → Add-ons offers only add-ons that were read and judged worth their cost (ROADMAP, phase 4), from `features/addons/catalog.json`. Each is installed only after the user confirms, from its marketplace pinned to the reviewed commit (`owner/repo#sha`), at user scope, and then turned off. Switches apply to this project (local scope) or all projects (user scope). Turning on one answer style (caveman or i-have-adhd) turns the other off. Profiles (Economic, Normal) switch several at once and never install. napkin and claude-mem were rejected: always-on context that grows, hooks on every tool call, a second paid model and telemetry on by default.

**Consequence.** Nothing third-party runs unless the user installs and turns it on. A newer upstream version needs a new review and a new commit in the catalog.

## 36. An optional per-turn tool call limit, enforced by a hook (2026-12-04)

**Context.** Every tool call re-sends the conversation, so a simple request that wanders through many searches costs far more than its answer is worth (TODO 5). The routing rule already tells the model to use no tools for general knowledge and few for code questions, but a rule is only advice.

**Decision.** `budget.toolCallsPerTurn` in `.claude/cucicode/settings.json` (0, the default, means off) caps the main session's tool calls in one turn. A `UserPromptSubmit` hook resets the count and a `PreToolUse` hook counts; subagent calls are not counted, because delegating long work to them is what the rule asks for. Past the limit the hook either asks the user before each extra call (`ask`, the default) or refuses it (`block`) with a reason that tells Claude to answer with what it has. The count lives in the system temp folder, not the project. A model classifying each prompt's expected tool use was rejected for the same reason as in 34.

**Consequence.** The limit is opt-in and applies to every Claude Code session that loads the plugin, in the app and in the terminal. A real task that needs more calls either gets the user's approval per call or is split into a delegated task.


## 37. Strict Rust lints and log instead of prints (2026-12-04)

**Context.** Phase 5 moves more of the app into Rust. ArtCraft, a large Rust app on Tauri, keeps its core reliable with lints that are denied rather than allowed, and with structured logging.

**Decision.** `Cargo.toml` forbids `unsafe` code and denies `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `dbg!`, `println!` and `eprintln!` outside tests (`clippy.toml` allows them in tests). Diagnostics go through `log`, written by `tauri-plugin-log` to the console and the app's log folder. `AGENTS.md` holds the repository guide for every coding agent; `CLAUDE.md` only imports it. Moving the Rust tests to `tests/it/main.rs` waits for the crate split, because integration tests reach only public items.

**Consequence.** A panic path or a stray print fails `cargo clippy -D warnings`. Users can attach the log file to a bug report.

## 38. The Rust core is a Cargo workspace of crates (2026-12-04)

**Context.** All Rust code lived in the Tauri app crate, so nothing could use it without a window: not a native UI (phase 7), not a command-line tool, not tests that skip Tauri. Phoenix and OpenIDEA keep the core in crates and the shell thin.

**Decision.** A workspace at the repository root with `crates/core` (everything that does not need Tauri) and `crates/orchestration` (the team plugin, which depends on core). `apps/desktop/src-tauri` keeps the commands and what needs the window: the sidecar supervisor, the terminal, voice and the file watcher that emits events. Dependency versions and lints are declared once in the workspace. The roadmap's other crates (`protocol`, `agent`, `trackers`) are added when there is Rust code for them: the protocol types still live in TypeScript, the agent still runs in the Node sidecar and the trackers are plugin scripts.

**Consequence.** `cargo test --workspace` and `cargo clippy --workspace` run from the root, and the build output moves to `target/` at the root. The crates' public items are the API between them, so a change there is a change for every caller.

## 39. Rust Mode (2026-12-04)

**Context.** CuciCode's pipeline treated a Rust project like any other: `cargo test` as the only check and no Rust guidance for workers, so clippy findings and `unwrap`s reached review.

**Decision.** Settings → Workflow → Rust Mode (`rust.mode`: `auto`, `on`, `off`; `auto` is on when a `Cargo.toml` sits at the project root). The core resolves it (`crates/core/src/rust_mode.rs`). When it is on and no check commands are configured, the detected `cargo test` becomes `cargo clippy --workspace --all-targets -- -D warnings` then `cargo test --workspace`. Strict (GOD) mode (`rust.strict`) adds `cargo fmt --check` and pedantic clippy lints and stops the pipeline at every checkpoint. Formatting is not part of the normal mode: most existing code bases are not rustfmt-clean, and passing the check would mean reformatting files a story never touched. The plugin gains `rules/rust.md` (followed by workers, the build and fix skills and the code-rules reviewer), `cucicode:rust-dev` for Rust stories outside the app and `cucicode:rust-checks` on Haiku, which returns a summary instead of cargo output. The planner already runs on Opus, so strict mode does not change models. The GPUI skill from gpui-component is not bundled: it is third-party and belongs in Settings → Add-ons after a review. A separate `ship-rust` pipeline was not added: with Rust Mode on, the feature pipeline is that pipeline.

**Consequence.** Rust projects get clippy-clean, tested stories without any setup. Configured check commands still win, so a project that wants something else says so once.

## 40. The IPC types are generated from Rust (2026-12-04)

**Context.** Every Tauri command was called with a hand-written `invoke('name', { ... })` and a hand-written result type, so a renamed command, a reordered argument or a changed field compiled and failed at run time.

**Decision.** Commands carry `#[specta::specta]` and the types they exchange derive `specta::Type`; tauri-specta registers them and writes `apps/desktop/src/bridge/bindings.ts`. The file is committed and checked by an integration test instead of being written on every debug start, so a build never changes the tree. `bridge/tauri.ts` keeps its API for the rest of the UI and calls the generated functions. Results the UI types more precisely than Rust go through one helper, `narrowed`, so each gap is visible; replacing those Rust `String`s with enums removes them one by one. tauri-specta and specta are release candidates, pinned with `=` as their authors ask. Serde phases are off so each type has one name; the two fields Rust skips when empty are marked optional. On Windows the test binaries get the common-controls manifest from `build.rs`, which the dialog code needs to load.

**Consequence.** Changing a command's signature without updating its callers fails `npm run typecheck`, and forgetting to regenerate the bindings fails `cargo test`. Upgrading tauri-specta is a deliberate change of two pinned versions.

## 41. Claude Code sessions without Node: the trial works (2026-12-04)

**Context.** The roadmap's phase 5 asks whether Rust can run sessions itself, so the app would no longer need a Node sidecar, and to try it before deciding.

**Finding.** The Agent SDK does not call an API of its own: it starts the `claude` CLI with `--input-format stream-json --output-format stream-json --verbose` and exchanges one JSON object per line. User messages go in as `{type:"user"}`, the session comes out as `system`, `assistant`, `user`, `result` and `stream_event` messages, and everything else is a `control_request` with a `control_response`: the host sends `initialize`, `interrupt`, `set_model`, `set_permission_mode`, `mcp_status`, `mcp_toggle`, `rewind_files` and the others; the CLI sends `can_use_tool` when started with `--permission-prompt-tool stdio`, and waits for `{behavior: "allow" | "deny"}`. `crates/agent` speaks this protocol. Against the installed CLI (2.1.336) on Haiku it ran a turn to its result and received the permission prompt for a Bash call, whose refusal Claude read and reported.

**Decision.** Keep the Node sidecar for now and grow `crates/agent` behind a setting ("Agent engine: Node SDK / Rust, beta") until it covers what the sidecar uses: hook callbacks registered in `initialize`, context usage, MCP status and switches, output styles, rewinds, session listing, and the TypeScript pipeline engine, which would be ported to Rust last. The fake CLI in `crates/agent/tests/fixtures` keeps the protocol tested without tokens; the two `real_cli` tests are ignored by default because they spend usage.

**Consequence.** Dropping Node is feasible without a private API: the protocol is the CLI's own and the SDK is a client of it. Each SDK release can add control messages, so the Rust client follows the CLI version CuciCode is tested with.

## 42. A native GPUI chat: the Windows trial works, Tauri stays (2026-12-04)

**Context.** The roadmap's phase 7 asks whether the UI could be drawn natively with GPUI, Zed's framework, instead of a webview, and names the risks: GPUI taken straight from the Zed repository and Windows as its least tested platform. It asks for a Windows trial first: a 5,000-message chat with Markdown, input with diacritics, file dialogs and a terminal.

**Finding.** The repository risk is gone: gpui-kit 0.12 (with gpui-component and the `gpui-pre` snapshot of Zed's GPUI) is published on crates.io, so `apps/native` depends on one pinned crate and needs no Git dependency or patch. On Windows 11 it compiles from scratch in about four minutes and opens a window with 5,000 messages in a virtual list (`MessageScroller`) rendered as Markdown (`TextView`), lists and code blocks included, following the newest message. Its headless tests draw the 5,000-message frame in well under the two-second budget, type `Bună, ăâîșț ĂÂÎȘȚ` through the same input path the system uses, send it with Enter and check that the box clears and the list grows; an empty box sends nothing. The Attach file button opens the native Windows file dialog. A terminal (`alacritty_terminal`, as in Zed) was not tried: the app's terminal already works in xterm.js, and the trial's question was whether GPUI can carry the chat. A real system IME (Pinyin, the Romanian keyboard's dead keys) needs a manual check; the tests model text input, not an input method.

**Decision.** Tauri stays the UI. `apps/native` stays a trial in its own Cargo workspace, outside the root one, so `cargo test --workspace` and the release build do not compile GPUI. A native front end would be built over `crates/core` and `crates/orchestration`, screen by screen behind a "Native UI (beta)" setting, only once `crates/agent` can run sessions without the Node sidecar (ADR 41); before that, a native window would still need Node and would duplicate every screen for no gain.

**Consequence.** Moving off the webview is no longer blocked by GPUI's availability or by Windows. What remains is the cost of rewriting the screens, which waits for the Rust session engine.

## 43. Answer styles stop at the chat; ADHD Caveman ships as an output style (2026-12-04)

**Context.** The Add-ons screen offers caveman and i-have-adhd as answer styles and ponytail for smaller changes, in projects that also run the nexttech-toolkit plugin. Reading the three plugins showed that in CuciCode caveman never started (it turns itself off in Agent SDK sessions unless `CAVEMAN_DEFAULT_MODE` is set), i-have-adhd "on" only made `/i-have-adhd` available (its always-on mode needs a flag file nobody writes), and caveman and ponytail inject into every subagent, including the team's agents whose text becomes commit messages, PR descriptions, tracker comments and structured pipeline results. Pipeline stages are full SDK sessions that load project and local settings, so an add-on switched on for one project reached them too. ponytail's rules also contradict project rules (tests for trivial changes, `shortcut:` comments), and turning both answer styles on gives contradictory endings (one next step against no closing line).

**Decision.**
- Chats get `CAVEMAN_DEFAULT_MODE=caveman`, so a caveman the user turned on applies. Pipeline stages get `off`.
- Both get `CAVEMAN_SUBAGENT_MATCHER` and `PONYTAIL_SUBAGENT_MATCHER` set to `^(?!nexttech-toolkit:|cucicode:)`, so team agents keep their own voice. A value in the user's environment wins.
- Add-on switches default to all projects (user scope), which pipeline stages do not load.
- The catalog's advice says what each add-on really does and where it overlaps the team's reviewer and commit flow.
- The combined style is not a third plugin: `ADHD Caveman` is an output style in the CuciCode plugin. Output styles shape only the main chat, never subagents, and its text names what stays in plain prose.

**Consequence.** Answer styles change what the user reads, not what the team's agents write. Upstream changes to the add-ons' variable names would silently undo the boundary, so each new pinned version is checked for them.

## 44. CuciCode's plugin splits: extras beside the team plugin, the workflow only without one (2026-12-04)

**Context.** The team plugin (nexttech-toolkit) has better agents and skills than CuciCode's workflow and is meant to run in every project, personal ones included. The single `cucicode` plugin mixed two things: a workflow (roles, stage skills, a rule telling the main session to delegate to CuciCode workers) that competes with the team's agents, and things nexttech does not have: the hooks behind CuciCode's settings (protected paths, Code Rules enforcement, tool budget), the Rust agents and rules, and the ADHD Caveman output style. Turning the plugin off to avoid the competition also silently turned those settings off.

**Decision.** Two plugins in the same marketplace. `cucicode-extras` holds every guard hook, `rust-dev` and `rust-checks`, the Rust rules as the `rust` skill (so any agent can load them by name), and the output style; it has no delegation rule and no workflow agents, so it runs beside nexttech-toolkit. `rust-dev` no longer needs a CuciCode story or a worktree: it takes a task, a ticket's component or a story. `cucicode` keeps the workflow and the delegation rule, for projects without a team plugin, and relies on `cucicode-extras` for its guards. Settings → Workflow installs each separately and says which to use; a new project gets `cucicode-extras` for Code Rules or the pipeline, and `cucicode` only for the pipeline. Branch protection stays in `cucicode-extras` (it reads CuciCode's own settings and can be turned off with `git.branchGuard`); beside nexttech-toolkit both refuse the same thing.

**Consequence.** With nexttech-toolkit everywhere, a project enables `cucicode-extras` and never loads a second set of roles. An existing `cucicode` install loses its hooks until `cucicode-extras` is installed.

## 45. Chats run in Rust behind a setting; Node stays for pipelines (2026-12-04)

**Context.** CuciCode felt slow and the Node sidecar was the suspect. Measured on this repository (roadmap, "Măsurat"): the Agent SDK and the `claude` CLI started directly take the same 4–8 s to answer a first message; ~5 s of that is Claude Code loading plugins and MCP servers, and a session started 10 s before the message answers in ~2 s. Node itself costs ~70 MB and a process, not seconds.

**Decision.** Two changes. First, the UI opens a project's session when the project is selected (prewarm; Settings → CuciCode app → Sessions), which removes most of the wait for both engines. Second, `crates/agent` became an engine that answers the sidecar's `chat.*`, `permission.respond` and `sessions.*` methods with the same parameters, results and timeline events: it starts the same `claude` binary the SDK bundles with the SDK's flags and environment, sends the SDK's `initialize`, turns stream-json messages into events (`normalize`, ported from `normalize.ts`), answers `can_use_tool` through its permission broker, maps the SDK's control requests (`control`) and reads and writes the session transcripts itself (`sessions`). The Tauri shell routes those methods to it when Settings → CuciCode app → Agent engine is Rust (beta); a chat stays with the engine it was opened in. The Node sidecar is started on first use as before, so with the Rust engine it starts only for pipelines. A chat in Rust has no `run_pipeline` tool (an SDK in-process MCP server) and does not receive the pipeline context the orchestrator adds to messages; pipelines start from their buttons. Stage sessions of pipelines are not hidden from the Rust session list.

**Consequence.** Node is no longer needed to chat, which is also what the native GPUI client builds on. Porting the pipeline engine to `crates/orchestration` is what removes Node completely. The engine follows the CLI's protocol, so a Claude Code release that changes a control message needs the matching change here; the `real_cli` tests check it against the installed CLI.

## 46. A run refuses to branch over someone else's uncommitted work (2026-12-04)

**Context.** In the NextTech orchestrator, which CuciCode's pipeline engine follows, a ticket's PR shipped a colleague's unfinished feature: the run's new branch carried their uncommitted files along, and the implementer's commit took them. The same history showed two gaps on Windows:

- Stopping a run ended `bash.exe` or `py.exe`, but not the build, Docker or test processes they had started.
- Without the `py` launcher, the Microsoft Store's `python3` stub exits 9009. That read as a failing script and started a fix round.

**Decision.**

- Before creating a run's branch, `ensureBranch` stops and lists the uncommitted files it found, except onboarding's `.claude/repo.json` and `.claude/rules/`. Switching to a branch the run already made works as before.
- When a run is stopped or a script reaches its time limit, the script ends with its whole process tree (`taskkill /T` on Windows).
- On Windows, exit code 9009 counts as a missing interpreter, the same as a launcher that isn't on the PATH.

**Consequence.** Anyone with work in progress commits, stashes or discards it before a run can start in that repo. No process a script started outlives a stopped run.

## 47. CuciCode Native ships as a separate experimental app from the `gpui` branch (2026-12-04)

**Context.** ADR 42 kept GPUI as a trial screen. The `claude` CLI's cold start, not Node, makes a first answer slow (ADR 45). Even so, the user wanted to see how smooth a client feels with no webview and no Node, installed beside the Tauri app rather than replacing it.

**Decision.** `apps/native` becomes CuciCode Native, a client focused on daily chat work, not a copy of the Tauri app:
- **Screens:** projects and sessions with prewarm; a virtualized transcript with collapsible tool and subagent rows; inline permission and `AskUserQuestion` cards; model and permission mode pickers; context and cost.
- **Engine:** it runs `crates/agent` in its own process on a Tokio runtime owned by `bridge.rs`, and reads the project list through `crates/core`.
- **Releases:** it lives on the `gpui` branch. Tags `native-v*` build it on Windows (`release-native.yml`) and publish a pre-release, so the Tauri updater, which follows the latest release, never picks it up.

**Consequence.** Two apps share the Rust crates. Changes to `crates/agent` reach the native app when `gpui` takes in `tauri`. Pipelines now run in CuciCode Native too, on the same Rust engine in `crates/orchestration` with no Node (plugin bar, run cards in the chat, Pipelines, Tasks and Inbox panels); settings and add-ons exist only in the Tauri app. The terminal and voice are in both: CuciCode Native draws the terminal with `alacritty_terminal` over `crates/terminal` and records through `crates/voice` (ADR 51), keeping its model in the Tauri app's folder.

## 48. Pipeline stages run in auto mode, like the terminal; supersedes ADR 20 for them (2026-12-04)

**Context.** Team-plugin stages ran in `acceptEdits` (implementers) or `default` (read-only stages). Every command a stage's agent ran that no allow rule covered, such as creating a file with a heredoc or running a build script, raised a permission card, while the same plugin in a terminal ran it without asking: the terminal starts in Claude Code's `auto` mode, and stages load only project and local settings, so they never got it. The NextTech orchestrator, which CuciCode's engine follows, made the same change for the same reason.

**Decision.** Every pipeline stage runs with `permissionMode: 'auto'` (`STAGE_PERMISSION_MODE` in `executors.ts`), checked in the installed Agent SDK (0.3.325), whose `PermissionMode` includes it: Claude Code's classifier approves or denies each call and asks through `canUseTool` only when it cannot decide. Those requests still reach the permission cards in the run's chat. Read-only stages (product scope, reviewers, the result follow-up) keep no edit tools through `disallowedTools`. The plugin's hooks and `cucicode-extras`' guards run in every mode. Where auto mode is unavailable to the account, Claude Code reports it ("auto mode is unavailable for your plan") and decides the fallback; this was not tested with such an account. CuciCode's own story workers keep ADR 20.

**Consequence.** A stage asks about what a terminal session would ask about, not about every unlisted command. What a stage may do without asking is now Claude Code's classifier's decision rather than a list CuciCode keeps.

## 49. A running stage shows its agents' current step; branch switches queue per repo; reports open whole and export (2026-12-04)

**Context.** Ported from the NextTech orchestrator. An implement stage that ran for 25 minutes showed only "running", so it looked stuck. Two components of one repo, or a run started while a stopped run was still switching branches, could run `ensureBranch` on the same repo at once; the per-run dedupe in `touch()` did not cover the second case. A long plan could only be read in a small scroll box at its approval.

**Decision.**

- The stage executor turns each tool call of a stage's agent into a short line (`stepLine`: "Read src/a.ts", "Bash: mvn test"). The engine keeps, per running stage, the latest line of each agent and the step count, adds them to the stage view (`activity`, `steps`) and sends at most one view per run per second (`ACTIVITY_EMIT_MS`) for them. They are never saved and are cleared when the stage ends. Fix rounds count on the stage running them.
- `ensureBranch` runs through a promise chain per repo in the engine, so switches on one repo go one at a time whichever run asks.
- The plan approval card has Expand, which shows the whole report in a large view, and Export (.md), which saves it as `<ticket or pipeline>-<stage>.md`. The core opens the save dialog and writes the file (`orchestration_export_report`), so the UI cannot write anywhere by itself.
- Since 2026-12-31 a stage view carries the whole report (up to 200,000 characters), no longer its first 3,000, and script and review reports are not cut per repo or reviewer. An opened stage report has Expand and Export (.md) too. Later stages that use `{{<stage>.report}}` get the whole text.

**Consequence.** Live activity costs a view update per second per busy run. A stuck switch on a repo holds back the next one until git returns.

## 50. The pipeline engine is ported to Rust beside the Node one; Native uses it first (2026-12-05)

**Context.** ADR 45 left pipelines on the Node sidecar, so every client needed Node and the Agent SDK for them. CuciCode Native (ADR 47) has no sidecar.

**Decision.** `crates/orchestration` holds a port of the sidecar's pipeline engine with the same pipeline YAML, the same `pipeline.*` and `orchestration.*` methods with the same parameters and results, the same `RunView` and `StageView` JSON and the same run store files, so a run started by one engine can be listed and resumed by the other. Agent stages run through `crates/agent::stage`, a one-shot `claude` session in `auto` permission mode with an output JSON schema. The Tauri app keeps using the Node engine in this change; switching it is a separate step. The tools a chat uses to propose and resume pipelines (`run_pipeline`, `pipeline_status`, `resume_pipeline`) are served in-process: `crates/agent` defines `ChatToolServer` and answers the CLI's `mcp_message` requests as the Agent SDK does for SDK MCP servers, and `crates/orchestration` implements it as `PipelineTools` over the orchestrator, with the same descriptions and schemas as `pipelineTool.ts`. A host attaches it with `Engine::with_tools(PipelineTools::provider(..))`; Tauri does not yet, so its Rust-engine chats still have no pipeline tools.

**Consequence.** Two engines have to stay in step until Tauri switches; the tests in `crates/orchestration/tests` port the sidecar's engine, parity and orchestrator tests and run on fake executors. The real `claude` stage path is checked against fakes only.

## 51. Terminal and voice backends are shared crates; the shell only wraps them (2026-12-04)

**Context.** The pseudo-terminal manager and the voice recorder lived in `apps/desktop/src-tauri` and emitted Tauri events, so the GPUI app in `apps/native` could not use them without depending on Tauri.

**Decision.** `crates/terminal` (`Terminals`, `TerminalEvent`, `Utf8Chunker`) and `crates/voice` (`Voice`, `VoiceStatus`, `DownloadProgress`, `to_mono_16k`) hold the code unchanged in behavior. Output, exit and download progress go to callbacks the caller passes in; neither crate knows Tauri. Both report errors as core's `AppError` and read the shell environment through core's `system_env`. The Tauri commands are thin wrappers that turn callbacks into the same `pty://output`, `pty://exit` and `voice://download` events as before, so the UI and the generated bindings do not change. Model path (`ggml-base.bin` in the app data `models` folder), download URL and limits are the same constants as before.

**Consequence.** Both crates depend on `cucicode-core` for its error type and environment lookup. A front end other than Tauri passes its own callback and chooses the model folder.

## 52. Free models through OpenCode run OpenCode itself, over ACP, in the Rust engine (2026-12-06)

**Context.** Personal projects, and small tasks on work projects, should not spend the Claude subscription, yet they should keep CuciCode and the project's rules. OpenCode offers free models (Big Pickle and others), but its documentation states that free-tier chat models are only served to OpenCode: any other harness, Claude Code pointed at OpenCode's endpoint through a proxy included, gets HTTP 403.

**Decision.** A chat has a provider, Claude or OpenCode, picked in the composer and remembered per project in the personal settings file. An OpenCode chat runs `opencode acp` and speaks the Agent Client Protocol (`crates/agent::acp`, `opencode`), whose updates become the same timeline events as a Claude Code chat, so both apps show it unchanged; both route it to the Rust engine. CuciCode passes its configuration through `OPENCODE_CONFIG_CONTENT`: every tool asks, so CuciCode applies the permission mode, and the Claude Code rules load as instructions. The model list comes from the session itself rather than from a fixed list, because the free models change often.

**Consequence.** OpenCode must be installed (`npm install -g opencode-ai`). Effort, rewind and MCP toggles do not apply to OpenCode chats. The rest of the Claude Code setup is carried over as ADR 53 describes.

## 53. OpenCode chats get the Claude Code setup translated by CuciCode (2026-12-06)

**Context.** An OpenCode chat (ADR 52) should behave like a Claude Code chat: the same memory files and rules, the same output style, the plugins' agents, commands, skills and MCP servers, the same hooks, the pipelines, its sessions in the sidebar, and the conversation carried over when a chat switches provider.

**Decision.** The Rust engine translates the setup itself instead of asking OpenCode to read Claude Code's files. It composes the memory text the way Claude Code loads it and writes it, with the team context, the output style and the SessionStart context, into one instruction file, and turns OpenCode's own CLAUDE.md reading off. Plugin agents, commands and skill folders go into `OPENCODE_CONFIG_CONTENT`, MCP servers into `session/new`. Hooks run in CuciCode, not as an OpenCode plugin: every tool already asks, so PreToolUse runs inside the permission prompt, and the other events run around the turn; feedback that Claude Code would give in the middle of a turn goes back after it. OpenCode sessions are read with OpenCode's own `session` commands. A provider switch sends a digest of the transcript as `handoff`. In CuciCode Native the pipeline tools reach OpenCode through a loopback HTTP MCP endpoint, and pipeline stages run in OpenCode when the project's provider is OpenCode.

**Consequence.** Hooks behave as in Claude Code except that mid-turn feedback arrives after the turn, at most three times per message. Changing the output style reopens the OpenCode chat on its session. The handoff is a digest, not the other provider's full context: thinking, permission cards and long tool output are left out. The desktop app runs the pipelines of a project whose provider is OpenCode in the Rust engine of ADR 50, and keeps the Node sidecar for the others; a project should not switch provider while a run is going, since each engine keeps its own copy of the runs it loaded.

## 54. Personal projects get a GitHub workflow from cucicode-extras, turned on per project (2026-12-08)

**Context.** Work projects run on the team plugin (Bitbucket pull requests, Kaneo or Linear tickets, keys in the keychain). Personal projects live on GitHub and have none of those keys, so the team pipelines stop at the tracker and pull request steps. The same laptop may have the team plugin installed for every project.

**Decision.** `cucicode-extras` ships a second team plugin manifest: pipelines, commands and settings over `git` and the `gh` CLI, with GitHub Issues as tickets and GitHub pull requests. It drives a project only when the project opted in (`personalWorkflow` in the personal settings file, set from Settings → Personal projects in both apps); then it wins over any team plugin in that project, and otherwise it is never chosen. Its scripts are Node, because Claude Code and the extras hooks already need it, and they use the `gh` login instead of keys. A pipeline writes `.claude/repo.json` itself when a repo has none, so branch names, the base branch and components work without a separate onboarding step. Its agents are prefixed `gh-` and keep their own voice, like the team plugins' agents.

**Consequence.** The engine and the screens stay generic: the Personal projects screen is a switch over the Team plugin screen. Pull requests are never merged by the pipelines. Fix a bug needs an onboarded repo for its component list, which the screen's Onboard button or Ship issue provide.

## 55. Every pipeline runs in Rust, updates its base first, and can pick its own model (2026-12-20)

**Context.** A pipeline's stages used the model the project's chat used: Claude stages kept the plugin's models, OpenCode stages all took the chat's OpenCode model, and an NVIDIA NIM model was dropped for OpenCode's default. A heavy pipeline (ship a ticket) and a light one (review a pull request) could not differ. The Tauri app ran Claude projects' pipelines in Node, which cannot run OpenCode stages. A new branch started from the base as the local checkout had it when the run had no base, and the local base branch was never updated.

**Decision.** A model can be set per pipeline in Settings, app-wide, and per run in the start form; it covers every agent stage, on Claude Code or OpenCode, whatever the project's chats use. The Tauri app sends every `pipeline.*` request to `crates/orchestration`, as Native does, and gives chats of the Node sidecar the same pipeline tools over a loopback MCP endpoint. The orchestrator puts an Update base stage before every pipeline's stages instead of asking plugins to add one, so the team plugin works unchanged; it only fetches and fast-forwards and never fails a run.

**Consequence.** One engine, one run store writer. The Node pipeline engine stays only for the parity snapshot. Runs saved before this change get Update base when they are resumed. The free OpenCode models appear in the settings lists once an OpenCode chat has listed them.
