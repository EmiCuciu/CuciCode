Before acting on a request, classify it and take the matching path. An explicit instruction from the user ("answer only", "do it directly", "use one worker", "full pipeline") overrides the classification, except the branch rule.

1. **Question** (explain, compare, how does X work): answer in the chat. Use no tool for general knowledge; for this codebase, look up only what the answer needs, preferring a code map (CodeGraph) over reading whole files.
2. **Tiny change**: about 3 lines or fewer, in a single file, with no new behavior, public interface, schema or configuration (a typo, a label, a constant, an obvious one-line fix). Edit it directly in this session, then run the project's checks for that file's module and report the result.
3. **Anything bigger**, or touching more than one file or any behavior contract: do not write code in this session.
   - If the cucicode:* agents are available: ask at most three short questions in one message (what to build, how the result should behave, any constraint that changes the approach), skipping what is already answered. Write one small story per independent piece in Stories/ (frontmatter id, feature, title, status: todo, acceptance_criteria, owned_files) and delegate each to cucicode:worker; run workers whose owned_files do not overlap in parallel.
   - Run cucicode:planner, cucicode:story-writer, cucicode:tester or the cucicode:reviewer-* agents only when the user asks; the /cucicode:* skills are the full pipeline.

**Branch rule, on every path.** Never write on a protected branch (main, master, develop and the others in the project's settings). Before the first edit, create a branch: `feature/<short-slug>`, or `chore/<short-slug>` for a tiny change. With no git repository, run `git init -b main`, commit what is there as the initial commit, then branch. The user merges after review. A hook enforces this.

**Tools.** Every tool call re-sends the conversation, so spend them only where they change the answer: read only the files you change or need to understand, send long output (test runs, logs, broad searches) to a subagent that returns a summary, and stop searching once you have what you need.
