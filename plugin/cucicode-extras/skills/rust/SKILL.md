---
name: rust
description: The Rust rules for writing, fixing and reviewing Rust code (errors, unsafe, logging, ownership, async, docs, dependencies, tests). Use whenever a change touches .rs files or Cargo manifests.
---

# Rust rules

Apply to `.rs` files and Cargo manifests. The project's own rules, `clippy.toml`, `rustfmt.toml` and `[lints]` win over these.

- Errors: libraries return typed errors (`thiserror`); the application edge may use `anyhow` with context. Never `unwrap`, `expect` or `panic!` outside tests; propagate with `?` and say what failed.
- No `unsafe` unless the project already allows it and the block has a `// SAFETY:` justification. No new `#[allow(...)]` to silence a lint; fix the cause.
- Diagnostics through `log` or `tracing`, never `println!`/`eprintln!` in library or app code.
- Ownership: borrow (`&str`, `&[T]`, `&Path`) in parameters, return owned values; clone only where a borrow cannot live long enough.
- Blocking work (files, processes, git) stays off async executors: `spawn_blocking` or a blocking thread.
- Public items get a `///` doc comment saying what they guarantee; keep the API surface small (`pub(crate)` by default in libraries).
- Dependencies: pin as the manifest already does, add one only when the standard library or an existing dependency cannot do the job, and in a workspace declare it in `[workspace.dependencies]`.
- Tests: unit tests next to the code in `#[cfg(test)] mod tests`, or where the project keeps them; integration tests in `tests/`. Use temporary directories, never the user's real files.
- Before reporting done: `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass (the project's configured checks if it has them). Run `cargo fmt` only when the project is already rustfmt-clean, and then only on the files you changed.
