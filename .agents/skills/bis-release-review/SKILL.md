---
name: bis-release-review
description: Assess a Business Integration Simulator release candidate against its milestone, regression suite, versioned docs and Git revision before tagging or publication.
---

# Release review

Map each acceptance criterion in PROJECT_SPEC.md to evidence at the candidate revision. Use ENGINEERING_STRATEGY.md and docs/contributing.md for the checks. Record the commit, toolchain, lockfile, fixtures, applicable earlier regressions and actual results. Re-run the documented example from a clean checkout.

Check version consistency, migration guidance, known limitations, changelog and release notes. Flag missing evidence, unexpected files or changed expectations. Report ready or blocked with precise reasons. Review alone never authorizes a tag, push or publication.

Run `cargo xtask verify release` on the reference host. Check the revision and working tree and require a complete profile. A retry or focused result is partial. Verify hosted binaries, authorization and public artifacts separately.

Start with `cargo xtask context --release` and read the complete distribution procedure. Compare `cargo xtask impact --base main` with the reviewed branch diff. A clean checkout can have an empty local diff. Verify the report profile, dirty flag, revision, retry flag and each outcome. Never infer release readiness from graph coverage or an affected check.
