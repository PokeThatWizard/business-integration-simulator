---
name: bis-architecture-review
description: Challenge a Business Integration Simulator design, schema, dependency or milestone boundary against the living specification and engineering strategy.
---

# Architecture review

Read PROJECT_SPEC.md and ENGINEERING_STRATEGY.md. Distinguish requirements, proposals and observed behavior. Trace the synthetic submission and polling requests through the design, including a failure and an ambiguous match.

Identify who owns data, what determines ordering, where effects enter, and how malformed or excessive input fails. For each consequential issue, give a concrete counterexample, the smallest viable alternative, its cost and a test. Check library assumptions against primary sources. Record the recommendation and remaining decisions without promoting a proposal to supported behavior.

Use `cargo xtask context --milestone` for current acceptance criteria and `cargo xtask impact --feature NAME` for existing boundaries. Review the [invariant index](../../../engineering/invariants.json) and downstream checks. Trace relevant graph hints through callers in source. Record unmapped ownership or interactions and require explicit regression coverage before narrowing checks.
