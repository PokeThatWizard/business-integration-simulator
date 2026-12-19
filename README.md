# Business Integration Simulator

A Rust project for testing how an integrator handles external services using reproducible, synthetic scenarios.

**Status — v0.1 design under discussion.** This repository contains the specification, engineering strategy and development workflows. There is no executable or released configuration format yet.

The first milestone is a local, stateless HTTP simulator. The [proposed reporting example](docs/v0.1-design.md#reporting-example) shows how a test could exercise a submission, a pending receipt, a rejection and an outage. Polling over time belongs to a later milestone.

- [Product scope and milestones](PROJECT_SPEC.md)
- [Engineering strategy](ENGINEERING_STRATEGY.md)
- [v0.1 design, draft schema and acceptance tests](docs/v0.1-design.md)
- [Contribution, tooling and release workflow](docs/contributing.md)
- [Rust Engineer instructions](AGENTS.md)
- [Changelog](CHANGELOG.md)

Licensed under the [MIT License](LICENSE).
