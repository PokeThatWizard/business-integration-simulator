---
name: bis-regression-analysis
description: Assess BIS change impact, select regression checks, reproduce failed suites or maintain test coverage mappings. Use for code reviews and verification decisions. Publication requires a separate release review.
---

# Regression analysis

Follow the [impact contract](../../../docs/engineering.md#context-and-impact). For a hypothetical change use `cargo xtask impact --file PATH` or `--feature NAME`. For actual edits preview `cargo xtask impact`, including `--base main` for committed branch work. Confirm the paths against Git. Review both direct and downstream obligations, including cross-protocol behavior, rollback, access and persisted revisions.

Run `cargo xtask verify affected` with the same base when execution is in scope. If impact is uncertain, broaden to regression. Keep the feature and invariant definitions, guides and independently runnable tests aligned. Add a negative mapping case for a newly identified gap.

Use `cargo xtask report` first. Read the failed log and reproduce the smallest failing case. After a fix use `cargo xtask verify failed` then repeat the original profile. A focused or retry pass cannot replace full regression or release evidence.
