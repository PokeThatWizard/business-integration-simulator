---
name: bis-documentation
description: Maintain Business Integration Simulator guides, supported configuration, examples, architecture decisions and change history when planning or changing behavior.
---

# Documentation

Compare the active milestone with observable CLI and HTTP behavior and its tests. Label design-only features explicitly. Keep product direction in PROJECT_SPEC.md and verification policy in ENGINEERING_STRATEGY.md. Link to a single detailed contract for each feature.

For shipped behavior, exercise the README steps and the same synthetic example used by integration tests. Check status, headers, body, failure messages and paths. Keep any planned variants separate. Record changed semantics, rationale, compatibility and migration guidance in the affected references and CHANGELOG.md. Check local links and identify any steps that could not be run.

Run `cargo xtask verify tooling` for current versions, tracked links and release documents. Use `cargo xtask verify docs` for single-file CLI references and bundled scenarios. Review prose and untracked examples separately.

Use `cargo xtask context --affected` or `cargo xtask impact --feature NAME` to locate related guides. Check the owning module, current milestone and invariant references before updating claims. Keep registry paths current when files move. Generated context is disposable.
