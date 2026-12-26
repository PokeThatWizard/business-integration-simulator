---
name: bis-rust-implementation
description: Implement, refactor or debug approved Rust behavior in Business Integration Simulator. Use for code and regression work after design discussion.
---

# Rust implementation

Read the active milestone in PROJECT_SPEC.md and the verification sections of ENGINEERING_STRATEGY.md. Check which proposal decisions have been accepted before treating them as contracts.

- State the observable result and failure boundary. For defects, reproduce first and preserve the smallest failing input. Pair a behavior change with the relevant test.
- Keep one decision path for HTTP and fixtures. Convert external data to checked types before use. Keep I/O, clocks and generated values out of the matcher. Use explicit ordering and ordinary errors for user inputs.
- Keep synthetic reporting language in examples and tests. Introduce runtime abstractions only for capabilities in scope.
- Run the focused reproduction and applicable regression checks in docs/contributing.md. Update affected examples, references, decisions and changelog in the same change. Report skipped checks and their reasons.

Use the [local verification runner](../../../docs/engineering.md#daily-use) for quick and focused checks. Inspect the summary first. Open individual failure logs as needed and run full regression before merge.

Use [bounded discovery](../../../docs/engineering.md#context-and-impact) for the affected feature. Inspect the owning functions and invariant sources before editing. Update registry paths, downstream dependencies and test obligations when behavior changes. Preview `cargo xtask impact` and run `cargo xtask verify affected` with the same base. Retain the focused reproduction and full merge gate.
