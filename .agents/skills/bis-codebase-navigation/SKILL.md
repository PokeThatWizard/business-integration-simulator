---
name: bis-codebase-navigation
description: Locate BIS feature owners, affected invariants, callers and tests for implementation planning, architecture questions or debugging. Use when a change crosses modules or its entry point is unclear.
---

# Codebase navigation

Use [bounded context](../../../docs/engineering.md#context-and-impact) after onboarding. Start with `cargo xtask context --feature NAME` or `cargo xtask context --affected`. Review the listed guide and governing sections. For design work use `cargo xtask context --milestone` and distinguish proposals from released behavior.

Check `cargo xtask graph status` before following graph hints. Query concrete symbols, for example `cargo xtask graph query "dispatch decide"`. Use `--no-refresh` for read-only work. If the index is missing, stale or incomplete, use the registry paths and targeted symbol searches. Never include client material in a refresh.

Confirm the call site, ownership boundary, failure path and relevant test in source. Widen context when evidence conflicts or truncation hides a decision. A graph edge is a lead. It cannot establish behavior or make a check optional.
