---
description: Explore a feature idea before planning it. Lays out approaches and trade-offs and asks the questions only you can answer. Use at the start of a new feature or project.
argument-hint: <the idea, in your own words>
disable-model-invocation: true
---

Brainstorm this with me: $ARGUMENTS

Use the `cucicode:planner` agent in brainstorm mode. It reads the relevant code, proposes two or three different approaches with trade-offs, recommends one, and lists the questions I need to answer.

Do not write a plan file and do not write code yet. The only files you may change are mockups, so we can discuss on them: a self-contained HTML file in the folder named by `ORCH_MOCKUPS_DIR` when it is set, otherwise in the working repo's `.mockups/`. Show me the approaches and the questions, then wait for my answers. When we agree, tell me to run `/cucicode:plan`.
