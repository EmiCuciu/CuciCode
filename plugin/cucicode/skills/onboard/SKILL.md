---
description: Bring an existing project into the CuciCode workflow, one stage at a time (map, baseline, scope, audit, backlog). Use on a codebase that was not started with CuciCode.
argument-hint: "<stage: map | baseline | scope | audit | backlog>"
disable-model-invocation: true
---

Run the onboarding stage: $ARGUMENTS

Each stage writes one file in `Plans/onboarding/` and stops for my approval. Read the files of earlier stages before starting, and stay inside the modules recorded under **Mapped scope** in `map.md`.

- **map** — First list the project's modules without reading their code: top-level folders that hold their own git repository or build file (package.json, pom.xml, build.gradle, Cargo.toml, pyproject.toml, *.csproj, go.mod), or the top-level source folders when there is only one. Then ask me, with AskUserQuestion, whether to explore the whole codebase or only some modules: one option per module (multiSelect) plus "Everything". With a single module, skip the question. Use the `cucicode:explorer` agent on the chosen modules only (one per module, in parallel): purpose, stack, folder structure, entry points, how to run, test and build it. Write `Plans/onboarding/map.md`, starting with a **Mapped scope** line that names the chosen modules, and list the other modules by name only, as not explored.
- **baseline** — Run the test and build commands found in the map. Record exactly what passes and fails today in `Plans/onboarding/baseline.md`. Do not fix anything.
- **scope** — Ask me which parts of the project agents may work on and which are off limits. Write `Plans/onboarding/scope.md`, including suggested protected paths.
- **audit** — Within the agreed scope, list problems worth fixing (failing checks, missing tests, risky code, outdated dependencies), each with `path:line` and evidence. Write `Plans/onboarding/audit.md`. Do not fix anything.
- **backlog** — Turn the audit items I approve into stories using the `cucicode:story-writer` agent.

If the stage name is missing or unknown, list the stages and say which ones already have a file.
