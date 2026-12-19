---
name: bis-release-review
description: Assess a Business Integration Simulator release candidate against its milestone, regression suite, versioned docs and Git revision before tagging or publication.
---

# Release review

Map each acceptance criterion in PROJECT_SPEC.md to evidence at the candidate revision. Use ENGINEERING_STRATEGY.md and docs/contributing.md for the checks. Record the commit, toolchain, lockfile, fixtures, applicable earlier regressions and actual results. Re-run the documented example from a clean checkout.

Check version consistency, migration guidance, known limitations, changelog and release notes. Flag missing evidence, unexpected files or changed expectations. Report ready or blocked with precise reasons. Review alone never authorizes a tag, push or publication.
