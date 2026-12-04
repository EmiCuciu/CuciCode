---
description: Implement one story from Stories/ and run the project's checks. Use after stories are approved.
argument-hint: <story id, e.g. S-001>
disable-model-invocation: true
---

Implement story $ARGUMENTS.

Find its file in `Stories/` (the name starts with the id). If you are already working inside a git worktree created for this story, implement it here yourself following the worker instructions below. Otherwise use the `cucicode:worker` agent, which works in its own worktree.

Worker instructions:

1. Read the story and the plan it refers to in `Plans/`. If the story changes Rust code, follow the `cucicode-extras:rust` skill as well.
2. Set `status: in_progress` in the story's frontmatter.
3. Change the files matched by the story's `owned_files`. If the story cannot pass without another file, create it and say so in the report. If a hook or permission blocks a write, follow `cucicode:unblock`: do not retry or bypass it, and end with `RESULT: blocked`.
4. Run the checks named in the plan. Fix what fails without weakening tests.
5. Verify each acceptance criterion.
6. Set `status: review` in the story's frontmatter, then commit everything with a message starting with the story id. If committing is not permitted in this session, leave the changes uncommitted and say so; that is not a failure.

Report what changed, the result of each check with the command used, and how each acceptance criterion was verified. Do not merge anything.
