# CuciCode architecture

CuciCode is a desktop UI for Claude Code. Claude Code does all the work and owns all configuration (`~/.claude`, `<project>/.claude`); CuciCode only shows and edits it. A project configured in CuciCode behaves the same when opened with `claude` in a terminal.

## Processes

```
┌──────────────────────────────────────────────┐
│ React UI (Vite, Tailwind, Zustand)           │  apps/desktop/src
└───────────────▲──────────────────────────────┘
                │ Tauri commands (UI → Rust) and events (Rust → UI)
┌───────────────┴──────────────────────────────┐
│ Rust core (Tauri 2)                          │  apps/desktop/src-tauri + crates/
│ settings scopes · fs scan/watch · git ·      │
│ keychain · notifications · pty · whisper ·   │
│ sidecar supervisor                           │
└───────────────▲──────────────────────────────┘
                │ stdio, one JSON object per line
┌───────────────┴──────────────────────────────┐
│ Node sidecar                                 │  sidecar/
│ one SDK query() per open chat                │
└───────────────▲──────────────────────────────┘
                │ @anthropic-ai/claude-agent-sdk
┌───────────────┴──────────────────────────────┐
│ Claude Code binary (bundled with the SDK)    │
│ reads ~/.claude and <project>/.claude        │
└──────────────────────────────────────────────┘
```

Why three processes: the Agent SDK is a Node library, so it needs a Node host (the sidecar). Everything that touches the operating system (files, git, keychain, audio) lives in Rust, where Tauri gives it safe, typed access. The UI holds no privileged logic.

## Repository layout

| Path | Contents |
|---|---|
| `packages/protocol` | The message contract between Rust, sidecar and UI: request schemas (zod), timeline event types, response shapes |
| `sidecar` | Node process that hosts the Agent SDK |
| `apps/desktop/src` | React UI |
| `crates/core` | Rust library without a window: projects, settings, git, the toolkit scan, stories, checks, usage, memory, keys |
| `crates/orchestration` | Rust library for the team plugin: `orchestration.json`, its settings, keys, repos and the context a chat or pipeline gets |
| `crates/agent` | Phase 5 trial, not used by the app yet: runs Claude Code sessions from Rust over the `claude` CLI's stream-json protocol (messages, control requests, permission prompts over stdio), the protocol the Node Agent SDK speaks (ADR 41) |
| `apps/native` | CuciCode Native, a separate app on the `gpui` branch: GPUI through gpui-kit draws projects, sessions and the chat, and `crates/agent` runs the chats in the same process (`bridge.rs` owns the engine's Tokio runtime; `timeline.rs` folds its events into rows; `terminal/` draws shells from `crates/terminal` with `alacritty_terminal`, `voice.rs` is the push-to-talk control over `crates/voice`; `pipelines/` runs the team plugin's pipelines on `crates/orchestration` with the plugin bar, run cards in a pane above the chat whose lower edge can be dragged, Pipelines, Tasks and Inbox panels, and gives the chats the pipeline tools). Its own Cargo workspace, outside the root one, so the Tauri app's builds do not compile GPUI (ADR 42, ADR 47) |
| `apps/desktop/src-tauri` | The desktop shell: Tauri commands and events over the crates, plus what needs the window (sidecar supervisor, file watching, and the event wrappers for the terminal and voice crates) |
| `plugin/cucicode-extras` | What CuciCode adds beside any team plugin: the guard hooks behind its settings, the Rust agents and rules, the ADHD Caveman output style (ADR 44) |
| `plugin/cucicode` | CuciCode's own workflow (roles, stage skills, delegation rule) for projects without a team plugin (Phase 3) |
| `docs` | This file and `DECISIONS.md` |

## The sidecar protocol

Newline-delimited JSON over the sidecar's stdin/stdout. Defined once in `packages/protocol`.

Rust → sidecar, a request: `{"id": "7", "method": "chat.send", "params": {...}}`

Sidecar → Rust, one of:

| `type` | Meaning |
|---|---|
| `ready` | Sent once at start, with protocol and SDK versions |
| `response` | Answer to a request: `{id, ok, result}` or `{id, ok: false, error}` |
| `event` | A timeline event for one chat: `{chatId, event}` |
| `log` | Diagnostic output; never shown in the timeline |

Methods:

| Method | Purpose |
|---|---|
| `chat.open` | Start or resume a session (`cwd`, `resume`, `model`, `effort`, `permissionMode`) |
| `chat.send` | Send a user message with optional attachments |
| `chat.interrupt` | Stop the current turn |
| `chat.setModel`, `chat.setPermissionMode` | Change a running session |
| `chat.info` | Models, slash commands, subscription type, context usage with the `/context` breakdown (categories, MCP servers, skills, agents, memory files), MCP server states |
| `chat.toggleMcpServer` | Turn one MCP server on or off for that chat only |
| `chat.close` | End the session |
| `permission.respond` | Answer a permission request (`allow` / `deny`, optionally remember) |
| `sessions.list`, `.messages`, `.rename`, `.delete`, `.fork` | Session management through the SDK's session functions; the list leaves out sessions pipeline stages ran in |
| `orchestration.catalog`, `orchestration.script` | The team plugin's pipelines, and running one of its scripts; called only by the Rust core |
| `pipeline.list`, `.start`, `.answer`, `.stop`, `.dismiss`, `.resume` | Plugin pipeline runs; the core adds the plugin context (keys, settings, repos) to each call |
| `pipeline.proposalRespond` | Start or decline a pipeline the chat agent proposed through `run_pipeline` |

Every request is validated against its schema before it runs; an invalid request gets an error response and never reaches the SDK.

## Sidecar internals

| File | Responsibility |
|---|---|
| `main.ts` | Starts up, announces `ready`, feeds stdin lines to the dispatcher |
| `dispatcher.ts` | Validates requests and routes them to handlers |
| `chat.ts` | `ChatSession`: one SDK `query()` in streaming-input mode, fed by a queue |
| `normalize.ts` | Pure function from an SDK message to zero or more timeline events |
| `permissions.ts` | `PermissionBroker`: turns the SDK's `canUseTool` callback into a request event and waits for the UI's answer |
| `sessions.ts` | Wrappers over the SDK's session functions |
| `env.ts` | Builds the environment for Claude Code; removes credential overrides |

### The Rust engine

With Settings → CuciCode app → Agent engine set to Rust (beta), `agent_engine.rs` in the shell sends `chat.*`, `permission.respond` and `sessions.*` to `crates/agent` instead of the sidecar; a chat stays with the engine it was opened in, and the sidecar starts only for pipelines (ADR 45).

| Module | Responsibility |
|---|---|
| `engine.rs` | The sidecar's chat, permission and session methods, same parameters and results |
| `chat.rs` | One `claude` process with the SDK's flags and environment, `initialize`, the reader that turns its output into events |
| `normalize.rs` | Port of `normalize.ts`: a stream-json message to timeline events |
| `permissions.rs` | `can_use_tool` requests to `permission_request` events and back |
| `control.rs` | Control requests (model, mode, interrupt, context, MCP, rewind, settings) and `ChatInfo` |
| `sessions.rs` | List, read, rename, delete and fork the transcripts in `~/.claude/projects`, as the SDK does |
| `events.rs` | The timeline types, serialised like `packages/protocol` |
| `tools.rs` | In-process tool servers (`ChatToolServer`): declared to the CLI as SDK MCP servers (`sdkMcpServers` in `initialize`, `--mcp-config` type `sdk`) and answered as JSON-RPC to `mcp_message` control requests, like the Agent SDK's `createSdkMcpServer`; `Engine::with_tools` attaches one per chat |
| `acp.rs` | The Agent Client Protocol as `opencode acp` speaks it: JSON-RPC lines, prompt blocks, permission options, and `AcpTimeline`, which folds `session/update` notifications into the same timeline events a Claude Code chat produces |
| `opencode.rs` | `OpenCodeChat`: one `opencode acp` process per OpenCode chat, its session (new or loaded), turns, permission prompts, hooks, output style and `chat.info` |
| `claude_compat.rs` | The project's Claude Code setup translated for OpenCode: memory files with their `@` imports, plugin agents, commands, skill folders, MCP servers, hooks and output styles |
| `claude_hooks.rs` | Claude Code command hooks run for OpenCode chats: matchers, the JSON payload on stdin, exit codes and JSON decisions, tool names mapped to Claude Code's |
| `opencode_sessions.rs` | Stored OpenCode sessions (`ses_…`) read with `opencode session list/export/delete` for the sessions list |
| `opencode_stage.rs` | A pipeline stage run in OpenCode, for projects whose provider is OpenCode |
| `mcp_http.rs` | A loopback HTTP MCP endpoint for a chat's tool server, so OpenCode reaches the pipeline tools |

### OpenCode chats

A `chat.open` with `provider: "opencode"` runs the chat in OpenCode instead of Claude Code (ADR 52). OpenCode's free models are served only to OpenCode itself, so the engine starts `opencode acp` (from `CUCICODE_OPENCODE` or the PATH) and speaks the Agent Client Protocol with it over stdio. Both apps route these chats to the Rust engine, whatever the Agent engine setting. When an NVIDIA NIM API key is stored (`NVIDIA_API_KEY`, in the chat's environment or the OS keychain, set in either app's settings), the configuration adds an `nvidia` provider on NIM's OpenAI-compatible endpoint (`https://integrate.api.nvidia.com/v1`, key read by OpenCode through `{env:NVIDIA_API_KEY}`) with the models in `opencode::NIM_MODELS`, so they appear in the chat's model picker as NVIDIA NIM.

- Configuration goes in `OPENCODE_CONFIG_CONTENT`: every tool asks (`permissions`), so the chat's permission mode and the hooks are applied by CuciCode (reads always run, Accept edits lets edits run, Bypass lets everything run, Plan switches OpenCode to its read-only `plan` mode). `instructions` loads `.claude/rules/*.md`, `~/.claude/rules/*.md` and an instruction file CuciCode writes to a temporary folder.
- The instruction file holds what Claude Code would load (`claude_compat`): `~/.claude/CLAUDE.md`, every `CLAUDE.md` and `.claude/CLAUDE.md` from the repository root down, `CLAUDE.local.md`, with `@` imports inlined (an imported `AGENTS.md` that OpenCode reads itself is left out), and the persistent memory index; then the team plugin's chat context, the output style and what SessionStart hooks added. `OPENCODE_DISABLE_CLAUDE_CODE_PROMPT` stops OpenCode reading `CLAUDE.md` a second time.
- Enabled plugins come along: their agents become OpenCode agents (`plugin/name`, usable as subagents, with edit, shell and web access denied when the agent's `tools` leave them out), their commands become OpenCode commands, their `skills` folders are added to OpenCode's, and the MCP servers of every scope are passed in `session/new` (plugin servers as `plugin-server`). OpenCode reads `.claude/skills` itself.
- Claude Code command hooks run around the OpenCode turn (`claude_hooks`), with Claude Code's tool names and input: SessionStart before the session opens, UserPromptSubmit before each message (it can block the message or add context), PreToolUse inside each permission prompt (allow, deny or ask), PostToolUse when a tool finishes, and Stop after the turn. ACP cannot add text in the middle of a turn, so PostToolUse feedback, a refused tool's reason and a Stop block go back to the model as one message after the turn, three rounds at most. Hooks that block, fail or print something show as hook rows. "Remember" on a permission card is kept by CuciCode, never sent to OpenCode as "always", so every later call still passes the hooks.
- The output style is the one Claude Code uses (`outputStyle` in the settings) and is written into the instruction file. Changing it saves `outputStyle` in `.claude/settings.local.json`, the file Claude Code writes, and opens the chat again on the same session.
- The Anthropic credential variables are removed from its environment, so a paid Anthropic key never applies; the stored keys and the team plugin's variables pass through as for Claude Code.
- `chat.info` lists the models of the session's `model` option, which without an OpenCode login are the free ones. Text and thinking stream as `stream_delta` and settle into `assistant_text` and `thinking`; tool calls show once they run and end with `tool_result`; a plan becomes a `TodoWrite` call; each turn ends with `result` (cost from `usage_update`) and `session_state` idle.
- Subagents: CuciCode asks for OpenCode's child session updates (`opencode/child-session-updates` in `initialize`), so what a subagent does arrives as `opencode/session/child_update` instead of mixed into the chat. The engine nests it under the `subagent` call that started it and reports `subagent` events (started, progress, finished) as Claude Code chats do. OpenCode gives no token count for a subagent. PostToolUse hooks run for its tools too.
- The sessions list merges the project's OpenCode sessions (`opencode session list`, then `export` for the title and first prompt of each new or changed one; empty prewarmed sessions are left out) with Claude Code's, newest first, with `provider: "opencode"`. Opening one shows its exported history and resumes it in OpenCode; deleting runs `opencode session delete`; OpenCode sessions cannot be renamed or forked. In the desktop app an `ses_…` id always goes to the Rust engine, and the Node sidecar's list gets the OpenCode sessions added.
- Switching a chat between Claude and OpenCode keeps the transcript: the app builds a digest of the conversation (prompts, answers, tools with short results, the newest 24 000 characters) and sends it as `handoff` in `chat.open`; the engine gives it to the new model with the first message, for both providers.
- Pipelines: the pipeline tools reach OpenCode chats through `mcp_http`, and a project whose provider is OpenCode runs its pipeline stages in OpenCode (`opencode_stage`: the agent as an OpenCode agent, or its instructions in the prompt when OpenCode does not list it; every tool call runs without a permission card once the plugin's PreToolUse hooks let it through, except edits in read-only stages, which are refused; the result read from a closing JSON block). CuciCode Native always runs pipelines in `crates/orchestration`. The desktop app sends every `pipeline.*` request to the same Rust engine (`rust_pipelines.rs`), whatever the project's provider (ADR 55). Chats of the Rust engine get its pipeline tools in-process; a chat the Node sidecar runs gets them through an `mcp_http` endpoint the shell opens for it (`pipelineToolsUrl` in `chat.open`), and the run outcomes and the run's brief the engine keeps for that chat reach the sidecar with each message (`pipelineContext` in `chat.send`). An OpenCode stage gets the NVIDIA NIM key from the keychain, as an OpenCode chat does, and keeps any `provider/model` name (`opencode/…`, `nvidia/…`); only a Claude model name, which has no provider, falls back to the session's default.
- `${VAR}` in MCP server definitions is filled from the chat's environment first, so a team plugin's keys (such as `KANEO_API_KEY` or `LINEAR_API_KEY`) reach its MCP servers, then from the process environment.
- Not available in OpenCode chats: effort (ACP offers no effort setting for the free models), rewind and MCP toggles.
- The project remembers the provider and the OpenCode model in its personal settings (`.claude/cucicode/settings.local.json`, section `chatProvider`).

### The Rust pipeline engine

`crates/orchestration` also ports the sidecar's pipeline engine (ADR 50). Both apps run every pipeline on it (ADR 55); the Node engine is kept only for the parity snapshot.

| Module | Responsibility |
|---|---|
| `definition.rs`, `template.rs`, `naming.rs` | Pipeline YAML parsing and validation, `{{path}}` templates, branch and chat names, results from script output or agent text |
| `engine.rs`, `stages.rs` | The run state machine: stages, items per component, gates, confirms, forms, retry, skip, stop, resume, fix rounds, per-repo branch queue, throttled activity |
| `executors.rs`, `real_executors.rs` | The `Executors` trait (scripts, agents, git) with the real implementation and a fake in the tests |
| `scripts.rs`, `repos.rs` | Plugin scripts as processes (Python, Node, Git Bash, process-tree kill) and git for branches and diffs |
| `run_store.rs`, `state.rs` | Run files compatible with the sidecar's, and the stage sessions list |
| `orchestrator.rs` | One engine per project, proposals, and `handle(method, params)` for the `pipeline.*` and `orchestration.*` methods |
| `pipeline_tools.rs` | `PipelineTools`: `run_pipeline`, `pipeline_status` and `resume_pipeline` as a `ChatToolServer` over the orchestrator, and `ChatContexts`, the pipeline outcomes that reach a chat with its next message, together with the brief of the chat's latest run when it changed |

Agent stages run through `crates/agent::stage` (`--permission-mode auto`, `--agent`, `--json-schema`, `--resume`).

`crates/orchestration/tests/fixtures/parity` holds a scenario and the run views the Node engine produced for it (`snapshot.json`); the `parity_snapshot` test runs the same scenario in Rust and compares the JSON. After changing the Node engine's views, regenerate the snapshot with `node --experimental-transform-types crates/orchestration/tests/fixtures/parity/generate.mjs`.

### How a chat turn flows

0. When a project is opened (Settings → CuciCode app → Sessions, on by default), the UI calls `chat.open` at once, so Claude Code spends its start-up time, mostly plugins and MCP servers, before the user sends anything: measured, the first token comes after about 2 s instead of 8 s. A prewarmed session nobody wrote to is closed when another project is opened. `chat.open` requests for the same chat share one call.
1. The UI calls `chat.send`. The sidecar emits a `user_message` event and pushes the message onto the session's input queue.
2. The SDK consumes the queue and streams messages back. `normalize.ts` converts each one into typed timeline events (`assistant_text`, `tool_call`, `hook`, `subagent`, ...).
3. If Claude Code needs approval for a tool, the SDK calls `canUseTool`. The broker emits `permission_request` and holds a promise open until `permission.respond` arrives.
4. The turn ends with a `result` event carrying per-model token usage.

### Timeline events

Every event has `id`, `ts`, `category` and `parentToolUseId`. The category drives the filter chips; `parentToolUseId` is set for anything that happened inside a subagent, which is how nested threads are built. A subagent's thread opens by itself while it runs, and clicking it in the Inspector scrolls to it and opens it; CuciCode Native keeps those steps on the subagent's row and opens it when the subagent starts. `subagent` events carry `taskType` from Claude Code: background shell commands (`local_bash`), monitors and workflows are labelled as such in the chat and left out of the Inspector's subagent list. Tool calls are classified by name: `Agent`/`Task` are subagents, `Skill` is a skill invocation, `mcp__server__tool` is an MCP call. SDK message types the normaliser does not know become `raw` events, so nothing is silently dropped when Claude Code adds a new message type.

## Authentication

CuciCode never handles credentials. The SDK launches its bundled, unmodified Claude Code binary, which reads the login stored by `claude` in `~/.claude`. The sidecar removes `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` and `CLAUDE_CODE_OAUTH_TOKEN` from the environment it passes on, because any of them would take precedence over the subscription login.

## Settings

Claude Code settings are read from and written to Claude Code's own files; CuciCode keeps no copy. Scopes, highest precedence first: managed, command line, project local, project, user. CuciCode's own settings (UI layout, timeline filters, pipeline options) live in `cucicode/settings.json` inside each `.claude` directory, with the same scope convention. Claude Code ignores that folder (verified, see ADR 4).

## Status

| Part | State |
|---|---|
| Protocol package | Done |
| Sidecar | Done, unit-tested, smoke-tested against the real SDK |
| UI | Phase 1: shell, projects sidebar, chat with typed timeline and filter chips, permission prompts, sessions, context meter. Phase 2: Toolkit screen, settings editor, slash-command menu. Phase 3: pipeline panel, worker sessions, diff, Inbox, workflow settings. Phase 4: Usage, Concepts and Explain, Activity, terminal pane, new-project wizard, style picker. Logic is unit-tested; screens were checked by launching the app |
| Rust core | Sidecar supervisor, settings resolver and editor, project registry, Toolkit scanner and editor, file watcher, Claude CLI wrapper, keychain secrets, worktrees and checks, git hosts, usage reader, activity log, pseudo-terminals, project scaffolding. Unit-tested |
| Voice input | Push-to-talk recording and local transcription. Compiles; audio conversion is unit-tested; not yet tried with a microphone |

## Toolkit

The Toolkit answers "what can Claude Code load here, where does each thing live, and which one wins".

| File | Responsibility |
|---|---|
| `toolkit/mod.rs` | `scan(project)`: walks every scope and returns items, installed plugins and marketplaces |
| `toolkit/files.rs` | Markdown items: agents, skills, commands, output styles, rules, `CLAUDE.md` files |
| `toolkit/embedded.rs` | Items that live inside JSON: hooks (settings, plugin `hooks.json`) and MCP servers (`~/.claude.json`, `.mcp.json`, `managed-mcp.json`). Values of env vars and headers are never returned, only their names |
| `toolkit/frontmatter.rs` | Splits a markdown file into YAML frontmatter and body |
| `toolkit/conflicts.rs` | Marks same-named items and says which one Claude Code uses (ADR 13) |
| `toolkit/validate.rs` | Checks frontmatter against the documented fields of each kind |
| `toolkit/edit.rs` | Read, write, create, delete, copy and move, restricted to Claude Code folders |
| `toolkit/plugins.rs` | Reads `installed_plugins.json` and `known_marketplaces.json` |
| `toolkit/watch.rs` | Watches item folders and settings files and tells the UI to rescan |
| `claude_cli.rs` | Runs the `claude` command for MCP servers, plugins and marketplaces (ADR 12) |
| `secrets.rs` | OS keychain storage for values referenced as `${NAME}` (ADR 14) |

Scopes scanned: managed, user (`~/.claude`), project (`.claude`), local (`settings.local.json`, `CLAUDE.local.md`, local MCP servers) and enabled plugins.

In the UI (`features/toolkit`), pure logic is kept apart from components and unit-tested: `templates.ts` (wizard output), `mcp.ts` (server entry and secret references), `hooks.ts` (adding and removing a hook in a settings value), `toolkitStore.ts` (filters). The slash-command menu (`features/chat/slashCommands.ts`) uses Claude Code's own command list once a session runs and the Toolkit scan before that; `/model`, `/agents`, `/mcp`, `/hooks` and `/plugin` open the matching CuciCode screen. Each chat keeps the message you have not sent yet, pasted text included, in memory (`features/chat/unsentLogic.ts`) while you are on another chat or screen.

## Agentic workflow

```
 main thread session                         one session per story, in its worktree
 ┌──────────────────────────────┐            ┌────────────────────────────────────────┐
 │ brainstorm → plan → stories  │  approve   │ build → checks → review → merge         │
 │ /cucicode:plan, :stories     │ ─────────► │ /cucicode:build   (CuciCode runs checks)│
 │ writes Plans/, Stories/      │            │ /cucicode:fix on failure, up to N rounds│
 └──────────────────────────────┘            │ /cucicode:review  → RESULT: approved    │
                                             └────────────────────────────────────────┘
```

**The plugins** (installable through the marketplace manifest at the repository root, ADR 44):

`plugin/cucicode-extras`, for every project and beside a team plugin such as nexttech-toolkit:

| Part | Contents |
|---|---|
| `agents/` | `rust-dev` (Sonnet) implements a Rust change, from a task, a ticket's component or a CuciCode story; `rust-checks` (Haiku) runs clippy and the tests and returns a summary; `gh-planner`, `gh-developer` and `gh-reviewer` (Sonnet) are the personal GitHub workflow's planner, developer and reviewer |
| `orchestration.json`, `pipelines/`, `scripts/github/` | The personal GitHub workflow (ADR 54), a team plugin for personal projects that drives only the projects that turned it on in Settings → Personal projects. Pipelines: Ship issue, Fix a bug, Ship, Onboard repo. Commands: Run tests, Review now, Review a PR, Fix PR comments, Open PR. GitHub Issues are the tickets (Tasks panel and issue picker); an issue gets you as assignee and a started label when work starts and an in-review label once its pull request is open, and the pull request says `Closes #N`. Scripts are Node over `git` and the `gh` CLI and its login, so there are no keys; a missing `gh` exits 3. Each pipeline first writes `.claude/repo.json` when a repo has none (one component with its stack, the default branch as base and protected, branch names `feature/<issue>-<slug>` and `chore/<slug>`). Tests run `TEST_COMMAND` or the stack's usual command. Merging stays manual on GitHub |
| `skills/` | `rust`: the Rust rules, followed by `rust-dev` and by the workflow's workers and reviewers on Rust files. `fix-comments`: when you ask to fix a PR's comments ("rezolvă comentariile"), merge the base branch in, reread the ticket, read the open comments, fix, verify, commit, push, reply under each and resolve the fixed ones; GitHub through `gh`, Bitbucket Cloud through its REST API with `BITBUCKET_EMAIL` and `BITBUCKET_API_TOKEN`. Comments outside a GitHub review thread get a reply but cannot be resolved |
| `output-styles/` | `adhd-caveman.md` (ADHD Caveman): the answer or next step first, at most five numbered points, no filler. It shapes only chat replies; commits, PRs, tracker comments, docs, translated strings, code and structured output stay in plain prose (ADR 43) |
| `hooks/` | `protect-paths.mjs`: a `PreToolUse` hook that blocks edits to paths listed under `git.protectedPaths` in `.claude/cucicode/settings.json`. `guard-branch.mjs`: a `PreToolUse` hook that refuses edits on a protected branch (`git.protectedBranches`, off with `git.branchGuard: "off"`) or in a folder without git; `guard-bash.mjs` also refuses commit, merge and push there, except the initial commit. `start-turn.mjs` (`UserPromptSubmit`) and `count-tools.mjs` (`PreToolUse`, every tool): when `budget.toolCallsPerTurn` is above 0, count the main session's tool calls per turn in one file per session under the system temp folder (one byte appended per call, so parallel calls do not race) and, past the limit, answer `ask` or refuse (`budget.overToolLimit`); calls carrying an `agent_id` (subagents) are not counted. |

`plugin/cucicode`, the workflow for projects without a team plugin (beside one, its agents and delegation rule compete with the team's):

| Part | Contents |
|---|---|
| `agents/` | `planner` (Opus, high effort), `story-writer`, `explorer` (Haiku, read-only), `worker`, and reviewers for logic, security, UI and code rules |
| `skills/` | One per stage: `brainstorm`, `plan`, `stories`, `build`, `fix`, `review`, `onboard` (map, baseline, scope, audit, backlog for existing projects) |
| `hooks/` | `inject-delegation.mjs`: a `SessionStart` hook that adds `rules/delegation.md` to the main session's context: answer questions directly, make tiny changes directly, delegate the rest to `worker` agents |

**In the app:**

| File | Responsibility |
|---|---|
| `features/workflow/pipeline.ts` | The engine: a pure `step(run, event, config)` returning the next run and effects (ADR 17) |
| `features/workflow/workflowStore.ts` | The driver: performs effects, listens to session events, saves the run, builds the Inbox |
| `features/workflow/config.ts` | Typed workflow settings with defaults, layered default → project → local |
| `git_ops.rs` | Story worktrees, diff against the merge base, commit, merge (aborted on conflict), push, checkpoints and reset |
| `git_host.rs` | Reads host, owner and repository from `origin`; opens pull requests on GitHub and Bitbucket (ADR 24) |
| `checks.rs` | The project's check commands (configured, otherwise detected from build files, with Rust Mode's cargo checks) and running them, stopping at the first failure |
| `rust_mode.rs` | Whether Rust Mode is on for a project (`rust.mode`, a root `Cargo.toml`) and the cargo checks it uses, stricter in strict mode (ADR 39) |
| `stories.rs` | Story files behind the `StoriesTarget` trait; the folder target is the only implementation so far |
| `settings/cucicode.rs` | `.claude/cucicode/settings.json` (shared), `settings.local.json` (personal), `pipeline.local.json` (run state) |

A story moves through `queued → building → checks → (fixing) → review → awaiting approval → merging → merged`. After each worker turn CuciCode commits the worktree and runs the checks itself (ADR 19). Finishing a story merges its branch, moves its file to the archive folder, commits that, and removes the worktree.

An existing project is onboarded with a second stage list in the same engine: map, baseline, scope, audit, backlog (ADR 25).

Rewind exists in two forms (ADR 23): file rewind on a chat message through Claude Code's checkpointing, and resetting a story to one of its commits.

Checkpoints (after plan, after stories, after checks, after review) are per project; anything waiting, any failed story and any permission request appears in the **Inbox** in the top bar.

The chat's mode toggle maps to the planner role: **Brainstorm** and **Plan** switch to the planner's model and effort, and Plan also uses Claude Code's `plan` permission mode.

## Team plugin (orchestration)

A plugin that ships `orchestration.json` drives the workflow of the projects that enable it (ADR 31). `nexttech-toolkit` is the reference: 12 commands, 5 pipelines (`ship-ticket`, `bugfix`, `ship`, `review-pr`, `onboarding`), 6 project settings and 3 keys.

```
 Rust core                         sidecar                               UI
 ┌───────────────────────────┐     ┌─────────────────────────────────┐   ┌──────────────────────────┐
 │ orchestration/            │     │ orchestration/                  │   │ features/orchestration/  │
 │ locate the plugin         │ ──► │ pipelineDef: parse the stages   │   │ PluginBar: commands,     │
 │ manifest: orchestration.  │     │ engine: run them, save state    │──►│   onboarding offer       │
 │   json → commands, keys,  │     │ executors: scripts, SDK stage   │   │ PipelineActivity: live   │
 │   settings                │     │   sessions, git branches        │   │   run blocks, proposals  │
 │ pipeline YAML → JSON      │     │ pipelineTool: run_pipeline for  │   │ CommandForm: args,       │
 │ env: keys + settings +    │     │   the chat agent                │   │   inputs, pickers        │
 │   ORCH_REPOS (+ shim)     │     │                                 │   │ TeamPluginSettings       │
 └───────────────────────────┘     └─────────────────────────────────┘   └──────────────────────────┘
```

| What | Where it lives |
|---|---|
| Which plugin | `orchestration.pluginPath` in `~/.claude/cucicode/settings.json` (Settings → Team plugin → local folder) when set; otherwise, for a project with `personalWorkflow: true` in `.claude/cucicode/settings.local.json` (Settings → Personal projects), `cucicode-extras`; otherwise the first enabled, installed plugin with `orchestration.json` other than `cucicode-extras` |
| Keys (`secrets`) | OS keychain, same for every project; `derived` values (e.g. `ATLASSIAN_MCP_AUTH`) are worked out in Rust |
| Project settings | `.claude/cucicode/settings.local.json` under `orchestration`; each reaches sessions and scripts as its `env` variable, and those marked `context` are appended to the chat's system prompt and to each stage's task |
| Repos | The project folder if it is a git repo, otherwise the repos up to two levels inside it; passed as `ORCH_REPOS` |
| Runs | `~/.claude/cucicode/runs/project-<hash>.json` (newest 30), with summaries and files for scripts next to it |
| Mockups | `.claude/cucicode/settings.local.json` under `mockups` (`location`, `import`): a folder inside one of the repos or a Bitbucket folder link, and any folder or such a link. Linked folders are CuciCode's own checkouts in `~/.claude/cucicode/mockup-repos/<hash>` (one per link and kind). The mockups location reaches sessions and scripts as `ORCH_MOCKUPS_DIR` |

Every pipeline starts with an **Update base** stage (`sync-base`), which the orchestrator adds to each pipeline it loads (`definition::with_sync_base`), team and personal alike, without changing the plugin (ADR 55). For each repo of the run it fetches `origin` (`--prune`, at most 90 s), then fast-forwards the base branch: the branch stage's `from` (such as the start form's target branch), else the repo's `branches.base` from `.claude/repo.json`, else origin's default branch (`origin/HEAD`). A repo that is on the base branch with no uncommitted changes to tracked files is pulled (`git merge --ff-only origin/<base>`); otherwise only the local branch moves (`git fetch origin <base>:<base>`), so the working tree is never touched. No remote, a failed fetch, uncommitted changes or a base with commits origin does not have become a line of the stage's report, one per repo; the stage never fails the run. It takes the same per-repo turn as branch switches, so two runs never move one repo at the same time.

A run's agent stages use the model set for its pipeline in Settings (`pipelineModels` in `~/.claude/cucicode/settings.json`: provider `claude` or `opencode`, and a model), or the one picked in the start form for that run (`model` in `pipeline.start` and `pipeline.proposalRespond`); the run keeps it (`model` in the run file) for retries and resumes. A model set this way applies to every agent stage, reviewers included, over the YAML's `model:` and the agent's own; a provider set without a model keeps each stage's model on that provider. With no setting, a stage runs as before: its own model on the project's chat provider. The run's status text for the chat names the model.

Command kinds: `pipeline` opens the start form and runs on the engine; `skill` and `agent` send a message to the chat; `script` runs the plugin script directly (`py -3` / `node` / Git Bash) with `ARG_*` variables and shows its output (on Windows the Microsoft Store's python stub counts as no Python, so the next launcher is tried). Stopping a run ends its agent sessions and its scripts together with every process a script started. A run creates its branch only in a repo with no uncommitted changes besides onboarding's `.claude/repo.json` and `.claude/rules/`; otherwise the stage stops and lists the files. Commands with a `confirm` text, arguments or several repos open a form first.

A run started from a button, the Tasks list or onboarding gets its own chat (`<projectId>::run:<id>`), shown as a tab over the conversation while it runs or is open; a run the chat agent proposed stays in that chat. In a run's chat, `pipeline_status` and `resume_pipeline` see only that run. A script argument `{{summary}}` gets the pull request description, written in plain code: the ticket and the plan's title, the ticket's link when an input holds one (the tracker URL a picked ticket fills into the requirement), and the first sentence of each stage's report, at most five points. A message typed in a run's chat carries the run's state (stages, notes, waits) and the reports of its finished stages, sent again only when they changed since the last message, so the chat can answer about what the run's agents did, and it tells the chat to read the run's ticket from the project's tracker when an answer depends on what the ticket asks for; the stages themselves stay separate sessions. The Inspector's drawer lists the tracker's tasks (Tasks), the project's run history (Pipelines) and sessions; chips under the plugin bar show each repo's branch, uncommitted changes and the run using it. A run shows as a live block in its chat: each stage with its status, items per component, notes and report, and what it waits for (approve a gate, confirm, fill a form, resume, retry, skip or stop a failure; resuming retries the stage with instructions to continue, so each agent goes on in its saved session instead of starting over). A confirm whose rule has an `again` text asks that second question in the same card (Yes, I'm sure / Cancel) before the stage runs, as the team plugin's merge stages do. Review comments sent for posting show as posted, refused, or already on the PR: the posting script skipped a finding the PR already had, and the card names who said it and links their comment. A running stage also shows what each of its agents is doing now ("Read src/a.ts", "Bash: mvn test") and how many steps they have taken, updated at most once a second and cleared when the stage ends; the Pipelines list shows the same line under a running run (ADR 49). A gate's report has Expand, which opens it whole in a large view, and Export (.md), which saves it through a save dialog as `<ticket or pipeline>-<stage>.md`. Stages run in Claude Code's `auto` permission mode, as in a terminal; what its classifier can't decide still asks on a permission card in the run's chat, and read-only stages have no edit tools (ADR 48). Switching a repo to a run's branch goes one at a time per repo, across runs. Waiting runs and pending proposals also appear in the Inbox. A repo without `.claude/repo.json` gets an "Onboard" button that runs the plugin's onboarding pipeline on that repo only. When a project uses a team plugin, the Inspector hides CuciCode's own story pipeline panels.

`cucicode_orchestration::mockups` is the project's mockups, ported from the Orchestrator: single HTML files listed in sections (the mockups location, each repo's `.mockups/`, the import location; one folder named twice is listed once, as the location), each with its title, file, time and undo count. Before a mockup is replaced its old version goes to `<folder>/.history/<name>/<UTC time as 2026-12-18T09-30-05-123Z>-<NNN>.html`, the last three kept, as the plugin's mockup tools do; Undo puts the newest back, never in the import location. Import folds a page or a folder (its `index.html`) into one file, local CSS, images and fonts inlined (`mockups::fold`), into the mockups location, else a repo's `.mockups/`, which goes into `.git/info/exclude` (a location's `.history/` only). `mockups::remote` keeps the linked folders: cloned with the user's git login (https, then ssh through `ssh.bitbucket.org`), one git operation at a time per checkout; Update resets the import location to the remote and only fast-forwards the mockups location, and Publish commits that folder and pushes it to the link's branch, replaying it on top when the branch moved, or leaves the changes unpublished and returns why. Pull and Attach run the `mockups.pull` and `mockups.attach` scripts of `orchestration.json` with the plugin's environment.

## Ticket graph

In CuciCode Native, the Ticket graph sidebar entry shows the selected project's tickets from its tracker as a graph. `cucicode_core::tracker` reads them: from Kaneo when the project's plugin settings set `TRACKER=kaneo` with `KANEO_API_URL`, `KANEO_API_KEY` and `KANEO_WORKSPACE` (the values and keychain key the team plugin already stores, read through `cucicode_orchestration::ticket_graph`; the plugin itself is not changed), otherwise from the GitHub issues of the project's first GitHub repo through `gh api graphql` (`parent`, `subIssues`, `blockedBy`). Kaneo's relations come from `/api/task-relation/project/{id}`, its stages from the board's columns (the final column, or one named like Implemented, Done, Closed or Merged, is done; an In progress or Doing column is started). Every ticket is read, finished ones included, with its labels and assignees (Kaneo's `assigneeName`, GitHub's assignee logins). Assignee names are shortened once over the whole project by `cucicode_core::tracker::short_names`: the first name when no other assignee has it, the first name and the last name's initial (“Tudor I”) when several share it, the full name when the initial is shared too; a login stays as it is. The Filter menu picks the states and labels shown: the states are the board's own (Kaneo's columns in order, Planned when tasks are planned; GitHub's Open and Closed), so a column with no ticket read can still be picked, then any other state a ticket has; at first every unfinished state is ticked, so finished tickets appear only once ticked; a label choice keeps tickets carrying any chosen label. The choice is remembered per tracker project while the app runs. `cucicode_core::tracker::filtered` keeps the matching tickets and the links between them and lays them out again, so hidden tickets leave no gaps. The Write Stories preview still shows only the open tickets and the finished ones linked to them (`open_part`). A ticket is ready when it is open and nothing unfinished blocks it. Layout is in the core: each ticket's layer is the longest chain of blocking or parent tickets before it, and rows are ordered by the average row of their neighbours to cut crossings. Tickets with no link at all are packed in a grid after the linked ones, as tall as the linked part or at least square, so a project of mostly unlinked tickets does not become one long column. A mouse wheel zooms around the pointer, a touchpad scrolls the graph in both directions (pinch or Ctrl with the scroll zooms), and dragging with the wheel held, or with the left button while Pan is on, moves the graph; Fit shows the whole graph, which is also how it opens. Every line carries its meaning, read along the arrow: “blocks” (red) from the blocker to what it holds up, “contains” from a parent to its sub-task, “related” (yellow, dashed) between related tickets; the labels hide when zoomed far out. A ticket is red when a ticket that is not done blocks it, green when it is open and can start now, blue when it is done, yellow when it is in progress and only related to others, and grey when it is in progress otherwise; the legend above the graph says the same. Each box shows the ticket's id, its state and who it is assigned to (“In progress · Tudor I, Ana” or “Todo · Unassigned”; a new draft story shows only its state), its title and its labels as chips that wrap, every box growing to the tallest. Lines that share a side of a box each get their own point on it, ordered by where their other end sits, and a line that skips columns runs through the free band between two rows instead of behind the boxes it passes. Pointing at a box highlights its links and the tickets at their other ends and dims the rest, with the labels read from that ticket's side: “blocks” or “blocked by”, “contains” or “part of”, “related”. A ticket box opens the ticket in the browser. A Kaneo workspace with several projects offers one button per project; the first, or `KANEO_PROJECT` when set, is shown first. A Find box beside Filter searches the tickets shown as you type: the ticket whose id is the text (ignoring case), then ids starting with it in natural order (NEX-7 before NEX-70), then tickets of someone whose full name, first name, last name or short name contains it, then titles containing it (`cucicode_core::tracker::search`). The camera moves so the first match is in the middle, keeping the zoom unless the cards would be too small to read, and that ticket is highlighted as if pointed at until the text is cleared or another box is pointed at. Beside the box stands “n of m”, or “No ticket” when nothing matches and the camera stays; Enter goes to the next match, Shift+Enter to the previous one and Escape clears it.

## Write Stories

The Write Stories screen holds one Markdown document per project. Its tabs are saved, a moment after each change, by `cucicode_core::tracker::saved_drafts` to `~/.claude/cucicode/story-drafts/<encoded project path>.json`, outside the repository and shared by both apps, and come back when the project is opened again; a publish without errors clears the file, so only unpublished work is kept. Each story is a `## <id> <title>` section, shown in a tab of its own; the editor, problems and preview follow the open tab, while the graph, publishing and the chat's tools work on the whole document. New stories use temporary ids (`S1`, `S2`); existing tickets keep their tracker id (`NEX-12`, `#12`). Header lines right under the heading, ended by a blank line, set `labels:`, `blocks:`, `blocked by:`, `parent:` and `related:`; the rest is the body. `cucicode_core::tracker::draft` parses the document, reports problems (bad or duplicate ids, missing titles, unknown references, links to itself, blocking or parent cycles are blocking; an empty body or an id the tracker does not know is a warning) and builds a preview graph on top of the tracker's graph, with the drafted stories marked `draft` and drawn dashed.

`cucicode_core::tracker::publish` writes the document to the tracker: new stories are created in dependency order, existing ones are updated (title, body, missing labels), then every declared link that is not there yet is added, and each `S` id in the document is replaced with the real ticket id. Kaneo is written through its REST API with the keys the team plugin already stores, new stories going to the column its `KANEO_STATUS_STORIES` setting names (by name or slug), else the one called Backlog, else the board's first column; GitHub through `gh issue create`/`edit` and the `addBlockedBy`/`addSubIssue` GraphQL mutations (GitHub has no “related” link, which is reported as a note). A failure stops publishing and keeps what was already created in the document. Load tickets renders existing tickets, with their links and descriptions, as sections; the picker offers the project's tickets from the tracker graph, filtered by the text after the last comma and without the ones already open.

The chat under the editor is opened with `storyWriter: true`. `cucicode_orchestration::story_tools` then serves it an MCP server, `cucicode_stories`, with `read_draft` (the current document) and `write_draft` (replaces the document on screen and returns its problems), and gives the first message a brief on the format and the team's story style. The app keeps the document the tools read in step with the editor. The chat is opened with `--settings {"outputStyle":"default"}` and `CAVEMAN_DEFAULT_MODE=off`, so stories are never written in a terse output style, whatever the user chose elsewhere. A story session is recognised by the brief at the start of its first message: it is left out of the Projects session list, and the story chat resumes the most recent one.

## Usage

Two sources, labelled differently on screen (ADR 26):

| Figure | Source | Label |
|---|---|---|
| 5-hour and weekly percentage, reset time | `cachedUsageUtilization` in `~/.claude.json`, which Claude Code fetches from Anthropic | reported, with the time it was fetched |
| "Runs out at …" | utilisation divided by the time since the window opened, extended at the same pace | estimate |
| Tokens per model, role, agent, project, session | assistant messages in `~/.claude/projects/**.jsonl`, each message counted once (`usage.rs`) | counted |
| OpenCode sessions, prompts, steps, tokens and cost per model | `opencode stats --models --cost --json` over the last days (`opencode_usage.rs`; variants of one model are added together) | OpenCode |

Story worktrees have their own transcript folder (`<project>--claude-worktrees-<story>`), which is how worker usage is attributed to its project and to the Worker role. Budget guardrails (max turns per worker task, warning threshold, optional worker downgrade near the limit) are in `.claude/cucicode/settings.json` under `budget`.

## Code Rules

Guidance rules are bullet points in `.claude/rules/cucicode-code-rules.md`, a native Claude Code rules file loaded in every session and read by the code-rules reviewer. Enforcement is `plugin/cucicode-extras/hooks/code-rules.mjs`, a `PreToolUse` hook on file-changing tools that blocks secrets in source, values from `.env` files copied into code, and writing a `.env` file git would not ignore. Each check can be turned off under `codeRules.enforce` (ADR 27).

## Learn mode

`features/learn/concepts.ts` holds the Concepts page, written once from the documentation. `explain.ts` turns a timeline event into a short explanation using only that event's fields and links it to a concept; no model is called (ADR 28).

## Activity and notifications

`activity.rs` appends entries to `~/.claude/cucicode/activity.local.jsonl` and trims it to the last 2000. The UI records finished and failed turns, permission requests, pipeline log lines and checkpoints. Entries that need the user raise an OS notification when the window is not focused.

## Terminal pane

`crates/terminal` runs the user's shell in a pseudo-terminal (`portable-pty`, ConPTY on Windows) and delivers its output and exit through a callback; the Tauri shell turns the callback into the `pty://output` and `pty://exit` events that `xterm.js` reads (ADR 51). Slash commands that Claude Code reports as terminal-only (`terminal_slash_commands` in its init message) open the pane running `claude '/command'` (ADR 29).

## New-project wizard

`scaffold.rs` creates the folder, starter files for an empty, Node, Python or Rust project, `.gitignore`, a starter `CLAUDE.md`, `Stories/` and `Plans/`, the Concise output style, Code Rules and pipeline settings, then runs `git init` with a first commit. The wizard then creates a remote repository if asked, installs plugins and opens the project. A summary is shown before anything is created, and each step reports its own result (ADR 30).

## Settings editor

`settings/claude.rs` lists the settings file of each scope (`scope_files`) and sets or removes one key in one of them (`set_value`). The screen (`features/settings`) is generated from the published schema (ADR 15): for each setting it shows the effective value, the value in each scope, and an editor that writes to the scope the user chooses.

Settings → About (`features/about`) describes the app, its capabilities and its stack from `about.json`, and shows the running version from Tauri, and lists the models CuciCode can use (Claude, OpenCode's free models, NVIDIA NIM through OpenCode) from `MODEL_GROUPS` in `modelsLogic.ts`.

Settings → CuciCode app (`features/settings/AppSettingsView.tsx`) also holds Defaults, Pipeline models, Fonts and Model providers. Defaults has one Model list with Claude, the free OpenCode models (`opencodeModels` in the user settings, written by `crates/agent` each time an OpenCode session lists its models) and NVIDIA NIM (`features/defaults/modelPickLogic.ts`, `cucicode_agent::model_catalog` in Native). A Claude model is saved as Claude Code's `model` user setting; an OpenCode or NIM one as `chatDefault` in CuciCode's user settings, which starts a new chat in OpenCode when its project has no `chatProvider` yet. Pipeline models lists the active project's pipelines (and any other with a stored model), each with the same list, saved under `pipelineModels`. Font and Code font are each a list of common fonts (System default, Cascadia Code, JetBrains Mono, Nerd Fonts and others) or a custom family name, stored under `appearance` in the user settings file. `App.tsx` turns them into CSS font-family strings with `fontLogic.ts` (names with spaces quoted, the fallback stack appended) and sets them as `--cc-font-ui` and `--cc-font-code` on the document root; `index.css` routes Tailwind's `--font-sans` and `--font-mono` through those variables, with the old stacks as fallback. Fonts are not bundled, so a font that is not installed falls back. Model providers stores the NVIDIA NIM API key in the OS keychain as `NVIDIA_API_KEY`, through the same `SecretRow` the team plugin settings use.

Chat code blocks have their own background and syntax colors per theme (One Dark-like in dark, GitHub Light-like in light), kept as `--cc-code-*` variables in `index.css`. Dialogs (the command and pipeline form, the report view, the command palette) close on Cancel, Escape (`features/layout/useEscapeKey.ts`) or a click on the backdrop outside them.

## Voice input

`crates/voice` records from the default microphone (`cpal`) while the button or Ctrl+Space is held, converts the audio to mono 16 kHz (`audio.rs`) and transcribes it with whisper.cpp (`whisper-rs`). The transcript is placed in the message box for editing; nothing is sent automatically. The Whisper base model (about 148 MB, multilingual) is downloaded from Hugging Face on first use into the app data directory. Download progress goes to a callback, which the Tauri shell sends as the `voice://download` event. No audio leaves the machine.

## Rust core internals

The Rust code is one Cargo workspace (`Cargo.toml` at the repository root, one `target/` and `Cargo.lock`). `crates/core`, `crates/orchestration`, `crates/terminal` and `crates/voice` do not depend on Tauri, so a second front end (the native UI of phase 7) or a command-line tool can use them; `apps/desktop/src-tauri` is the glue. Lints are set once in `[workspace.lints]` (ADR 37). Paths below are relative to the crate that holds them: `lib.rs`, `sidecar.rs` and `toolkit_watch.rs` are in `src-tauri`, `orchestration`, `terminal` and `voice` are their own crates, everything else is in `crates/core`.

| File | Responsibility |
|---|---|
| `lib.rs` | Registers the Tauri commands; each one is a thin wrapper that runs file and git work off the UI thread |
| `sidecar.rs` | Starts the Node sidecar on first use, matches responses to requests by id, forwards events to the UI, restarts it if it exits |
| `settings/claude.rs` | Reads Claude Code's settings files at every scope and computes each effective value with its source (ADR 10) |
| `settings/cucicode.rs` | Reads and writes CuciCode's own files under `.claude/cucicode/`, preserving keys it does not know and refusing files from a newer version |
| `projects.rs` | Project registry (stored in `~/.claude/cucicode/settings.json`) and git status through the `git` command (ADR 9) |
| `paths.rs` | Claude Code's directories and its project-path encoding |
| `jsonfile.rs` | Tolerant JSON reading and atomic writing |

## UI internals

| Path | Responsibility |
|---|---|
| `bridge/bindings.ts` | Generated by tauri-specta from the Rust commands and types; never edited by hand. `apps/desktop/src-tauri/tests/bindings.rs` fails when it is out of date (`UPDATE_BINDINGS=1 cargo test -p cucicode --test bindings` rewrites it) |
| `bridge/tauri.ts` | The UI's API over `bindings.ts` and the sidecar event stream, so TypeScript checks every command name, argument and result against Rust. Rust uses enums and maps for fixed sets and objects, so results arrive typed; only free-form JSON (settings files, pipeline state, script and sidecar results) goes through `narrowed` |
| `state/timeline.ts` | Pure reducer from timeline events to what the chat shows (streaming draft, merged hook and subagent rows, tool results keyed by call, collapsed repeats, nesting by `parentToolUseId`) |
| `state/store.ts` | Zustand store: projects, one chat per project, sessions, per-project filter preference |
| `state/layout.ts` | Zoom (applied with the webview's own zoom; Ctrl +/-/0), the Projects and Inspector widths and visibility, and folded Inspector sections; kept in `localStorage` like the theme |
| `state/nav.ts` | The rail section, the Settings tab and the Usage tab, so any part of the app (the command palette included) can open them |
| `features/palette` | Ctrl+K (Cmd+K on macOS): one searchable list of the active project's team plugin commands, the rail sections, the Settings tabs, the projects and the view actions (theme, panels, zoom); plugin commands go through the same path as the plugin bar, so ones with arguments or a confirmation still open their form |
| `features/*` | Components grouped by screen area: `layout`, `projects`, `chat`, `inspector`, `settings` |

A session is opened lazily: viewing an old session only loads its history; the Claude Code process starts (with `resume`) on the first message sent.

## Commands the Rust core provides

| Command | Purpose |
|---|---|
| `sidecar_request(method, params)` | Forward a request to the sidecar and return its response |
| event `sidecar://event` | `{chatId, event}` for every timeline event |
| `projects_list`, `projects_add(path)`, `projects_remove(id)` | Project registry with git branch, clean/dirty, remote host |
| `claude_settings_resolve(projectPath)` | Effective Claude Code settings, each with winning scope and file path |
| `cucicode_project_ui_get/set(projectPath)` | Per-project UI preferences in `.claude/cucicode/settings.local.json` |
| `claude_settings_files`, `claude_settings_set` | Settings file per scope; set or remove one key in a scope |
| `toolkit_scan`, `toolkit_watch`, `toolkit_read/write/create/delete/copy`, `toolkit_validate` | Toolkit listing, change notifications and item editing |
| `mcp_health`, `mcp_add`, `mcp_remove` | MCP servers through the `claude` command |
| `plugin_action`, `marketplace_add/update/remove` | Plugins and marketplaces through the `claude` command |
| `secrets_names`, `secrets_set`, `secrets_delete` | Keychain secrets; values are write-only from the UI |
| `orchestration_view`, `orchestration_set_value`, `orchestration_set_folder` | The project's team plugin (commands, settings, key names, repos, pipelines), its settings and the local-folder override |
| `orchestration_personal`, `orchestration_set_personal` | Whether the project uses the personal GitHub workflow of `cucicode-extras`, and turning it on or off (Settings → Personal projects) |
| `memory_overview`, `memory_write`, `memory_create`, `memory_delete` | Settings → Memory: Claude Code's auto memory for the project (`~/.claude/projects/<encoded path>/memory`), the CLAUDE.md files and rules, with estimated tokens per session; writes only to listed files, creates and deletes only memory files (keeping `MEMORY.md` in step) |
| `project_files` | The project's files for the chat's `@` picker: `git ls-files` (tracked and untracked, not ignored) in each repo, a plain walk elsewhere, at most 20 000 |
| `orchestration_set_repo`, `orchestration_add_repo`, `orchestration_repo_status` | Which repos of a parent folder the project uses; each repo's branch and uncommitted changes |
| `orchestration_export_report(fileName, text)` | Saves a stage's report as Markdown where the user picks in a save dialog the core opens; false when cancelled |
| `orchestration_json_script`, `orchestration_run_command` | A plugin script that answers with JSON (setting options, pickers); a plugin script command |
| `voice_status`, `voice_download_model`, `voice_start`, `voice_stop` | Push-to-talk; `voice_stop` returns the transcript; event `voice://download` reports model download progress |

## Running it

Prerequisites: Node 22 or newer, Rust (stable, MSVC toolchain on Windows), Visual Studio Build Tools with "Desktop development with C++", CMake, and a logged-in `claude` CLI.

```
npm install
npm run dev        # builds the sidecar, starts Vite and the desktop shell
npm test           # sidecar and UI unit tests
npm run typecheck
cargo test --workspace
```
