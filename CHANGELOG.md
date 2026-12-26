# Changelog

## Unreleased

- Added [ENG-01.2](docs/engineering.md#context-and-impact) with a feature and invariant index, compact context, Git impact analysis, affected verification and optional Graphify navigation. Updated developer guidance and regression checks.

- Added [ENG-01.1 developer verification](docs/engineering.md) with local environment checks, focused and complete profiles, compact reports, failed-suite retries and documentation checks. No change to the BIS executable.

## [1.5.0](docs/releases/v1.5.0.md) — 2026-12-25

- Added [portable projects](docs/projects.md) with a manifest, SHA-256 lock, deterministic archives and independent operator approval.
- Added `init`, `lock`, `validate`, `inspect`, `package`, `test` and `run` with a built-in reporting example and [cross-platform checks](examples/portable.py).
- Added designer import and export and complete project snapshots for catalog revisions and SQLite recovery.

## [1.4.0](docs/releases/v1.4.0.md) — 2026-12-25

- Fixed a shared dashboard startup race that could disable the simulator key field before sign-in.
- Added [typed scripts](docs/scripting.md) as schema 5 transformations with explicit file registration, source pins, exact decimals and bounded execution.
- Added `--check-script` and `--fixtures` for standalone checks. The designer shows approved contracts and suggests portable script filenames when exporting.
- Added [two fee schedules](examples/fees.py), [a reporting scenario](examples/reporting-fees.yaml), HTTP and AMQP parity checks, rollback, SQLite restart and Docker coverage.

## [1.3.0](docs/releases/v1.3.0.md) — 2026-12-25

- Added [versioned transformations](docs/transformations.md) to schema 5. Discover bundled contracts with `--list-transforms` and grant exact approvals with `--allow-transform`.
- Added designer discovery, alias editing and export commands. Validate pinned versions on save, startup and recovery. Existing launch commands keep all transformations disabled.
- Added [HTTP and AMQP reference parsing](examples/reporting-references.yaml), a [runnable comparison](examples/transforms.py), rollback and recovery tests and Docker configuration at `/etc/bis/references.yaml`.
- Updated the [product roadmap](docs/roadmap.md) to prioritize built-in transformations, sandboxed scripts and portable projects before additional protocols and WebAssembly plugins. Distributed deployment remains conditional. v2.0 is a long-term compatibility proposal.

## [1.2.0](docs/releases/v1.2.0.md) — 2026-12-25

- Added [schema 5 business rules](docs/business-rules.md) for comparisons, conditional JSON, exact decimal strings, transformations, instance time and bounded searches. Existing schemas retain their behavior.
- Added a [reporting scenario](examples/reporting-rules.yaml), [runnable check](examples/business_rules.py), designer template, read-only HTTP verification expressions and derived loopback webhook data.
- Added HTTP and AMQP parity checks, failure and retry regressions, recovery and budget boundaries. The Linux image bundles the scenario at `/etc/bis/rules.yaml`.

## [1.1.0](docs/releases/v1.1.0.md) — 2026-12-25

- Added [schema 4 and an optional local AMQP 0-9-1 broker](docs/messaging.md). Share workflows across HTTP, incoming JSON messages and outgoing receipts. Inspect delivery attempts, inject faults and check queue state in the dashboard or API.
- Added deterministic direct and fanout routing, competing consumers, per-copy settlement, retry limits and SQLite recovery of persistent messages on durable queues. Added a designer template and a [runnable client](examples/messaging.py). Existing HTTP startup stays unchanged.

- Recorded the [v1.2 business rule scope](docs/v1.2-design.md#agreed-scope) and [v1.1 design considerations](docs/v1.1-design.md#preparing-for-v12). Structured YAML expressions, decimal arithmetic and bounded searches are planned. Custom scripting is deferred.
- Added the [v1.1 native AMQP experiment](experiments/amqp/README.md). Pika and RabbitMQ.Client matched a pinned RabbitMQ trace for publisher confirms, redelivery, requeue, settlement and a declaration conflict. Repeated the same client traces against the release executable.
- Moved the active [AI roadmap](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/docs/roadmap.md) to BIS Agent Skills. The [original studies](docs/ai-roadmap.md#historical-studies-in-bis) and Rust Engineer tooling remain in BIS.
- Added the [Meadow Print authoring trial](https://github.com/PokeThatWizard/business-integration-simulator/blob/a27507ccefbb1be6238b02218857a92119a60997/experiments/ai-01-1/README.md), its reusable proofing simulation and independent checks. Six requirements passed and one retry policy remains open.
- Adopted [reproducibility requirements for agent-authored scenarios](ENGINEERING_STRATEGY.md#agent-authored-scenarios) and prioritized [autonomous setup from business requirements and OpenAPI](docs/ai-01-1.md) on the independent AI roadmap.
- Documented the independent [AI-01 feasibility study](docs/ai-01.md) and added a [direct HTTP experiment](https://github.com/PokeThatWizard/business-integration-simulator/blob/a27507ccefbb1be6238b02218857a92119a60997/scripts/ai01_baseline.py) for reporting, retry diagnosis, retained evidence and access checks. Simulator behavior is unchanged.

## [1.0.0](docs/releases/v1.0.0.md) — 2026-12-24

- Defined [1.x compatibility and migration](docs/compatibility.md). Replayed a v0.9 SQLite checkpoint. Existing configuration schemas remain supported.
- Added offline validation, verified no-overwrite database backup and restore, and bounded graceful shutdown.
- Added opt-in JSON logs, aggregate Prometheus metrics, a [deployment checklist](docs/operations.md) and a [first reporting run](docs/getting-started.md) in both downloadable archives.
- Added reproducible [performance budgets](docs/performance.md) and automated release checks with explicit publication approval. Public artifacts must match the reviewed main revision.

## [0.9.0](docs/releases/v0.9.0.md) — 2026-12-24

- Added [shared workspaces](docs/shared.md) with generated simulator keys, four roles, owner controls, reader grants, usage, audit history, rate and concurrency limits, expiring instances and a Compose deployment.
- Added a synthetic authentication template for Basic, API-key, bearer, expiry, refresh and denied operations. Simulator credentials stay separate.
- Added named HTTPS receivers, pinned connections, configurable payloads and receiver credentials, bounded retries and manual redelivery. Local mode and loopback webhooks retain their existing defaults.

## [0.8.0](docs/releases/v0.8.0.md) — 2026-12-23

- Added up to eight named path captures on managed routes. The most specific route wins regardless of declaration order. Formerly rejected literal overlaps can now load. Ambiguous ties still fail.
- Added bounded response delays, disconnects, malformed JSON and a reusable [receipt retry example](examples/resilience.yaml) in the designer and Docker image.
- Added opt-in advisory OpenAPI response checks and `--update-openapi` for refreshing a snapshot without regenerating rules.
- Added [ordered HTTP assertions](docs/verification.md), dashboard plan downloads and explicit incomplete-history errors. Existing definitions and workspaces need no migration.

## [0.7.0](docs/releases/v0.7.0.md) — 2026-12-23

- Added [local workspaces](docs/workspace.md) with optional SQLite recovery for records, counters, pending events, history and catalog revisions. Docker supports a named volume.
- Added dashboard scenario selection, designer save, launch, duplicate and delete operations and an opt-in headless catalog. Each instance pins its own revision.
- Added count and age limits, history filtering, clearing and redacted JSON and CSV downloads. Existing schemas need no migration. In-memory runs and the 256-entry default remain available. Catalog callbacks require explicit opt-in.

## [0.6.0](docs/releases/v0.6.0.md) — 2026-12-22

- Added a [visual designer](docs/designer.md) for all three schemas, including ordered actions, condition and fallback controls, an event diagram, manual triggers and loopback webhooks.
- Added six reusable templates and stateless document validation and OpenAPI import on dashboard-enabled servers. Exports reload as compact JSON. Invalid imports leave the current draft intact.
- Added packaged browser replay and Docker coverage. No schema or CLI migration. Use a fresh process for exports. Comments and formatting are not preserved.

## [0.5.0](docs/releases/v0.5.0.md) — 2026-12-22

- Added an opt-in [management dashboard](README.md#try-the-dashboard) for instance lifecycle, inspection, virtual time, manual events and contract warnings.
- Added a consistent [snapshot](docs/management-api.md#dashboard-inspection) with full stored values and retained history. Use only with trusted synthetic data. Existing headless behavior and schemas need no migration.
- Added Windows and Linux x86-64 binary packaging, browser checks and a manually published Linux amd64 GHCR image. Docker still defaults to the static example.

## [0.4.0](docs/releases/v0.4.0.md) — 2026-12-21

- Added [OpenAPI import](docs/openapi.md) for a subset of 3.0 and 3.1. Create a new schema 2 scenario with example responses, an embedded source snapshot and independently editable rules.
- Added optional request checks for managed scenarios. Warnings include locations and codes in history. Strict mode returns 422 before counting the attempt or executing rule actions.
- Added a [synthetic contract](examples/reporting.openapi.yaml) and Docker coverage for generated responses and the existing timed workflow under strict validation.
- No migration is needed for existing scenarios. Use `--openapi` for a process-local contract override. File size, local references and supported request constraints are bounded. Response enforcement and full specification linting are outside this release.

## [0.3.0](docs/releases/v0.3.0.md) — 2026-12-20

- Added [schema 3](docs/configuration.md#schema-3) with per-instance clocks, deterministic event scheduling, record guards, route counters and collection reads. Failed submissions roll back queued events, writes and IDs.
- Added [controls](docs/management-api.md#workflow-controls) to advance virtual time or apply named updates manually. Reset clears pending work. History records event outcomes and optional local webhook results.
- Bundled the [timed reporting workflow](examples/reporting-workflow.yaml) for Rust and Docker. Regression checks cover independent receipt outcomes, generated schedules, reset races, clock overflow and rejected webhooks.
- Schemas 1 and 2 and the Docker default remain compatible. For workflows select schema 3 and add `workflow` alongside `initial_data`. State is volatile. HTTP webhooks are loopback-only, with one attempt per notification.

## [0.2.0](docs/releases/v0.2.0.md) — 2026-12-20

- Added [isolated instances](docs/management-api.md), lifecycle operations and bounded, generation-aware request history.
- Added [schema 2](docs/configuration.md#schema-2) with seed collections, deterministic IDs, record writes and reads, a final path variable and JSON templates. Failed actions roll back both records and ID allocation.
- Added the [stateful reporting example](examples/reporting-stateful.yaml) for Rust and Docker, with regression cases for concurrency, reset, deletion, resource limits and isolation.
- Existing schema 1 files retain their direct URLs. For managed mode, select schema 2, declare `initial_data`, create an instance and use its returned base path. State is in memory. The API has no authentication and polling does not schedule transitions.

## [0.1.0](docs/releases/v0.1.0.md) — 2026-12-19

- Added `bis`, a local HTTP simulator with one validated YAML scenario, deterministic rule ordering, static JSON or empty responses and per-route fallbacks.
- Included a [Linux Docker image](README.md#docker) in v0.1 with the bundled reporting example, read-only scenario overrides and an automated container regression test. The new `--bind` option defaults to `127.0.0.1` for standalone runs.
- Added matching by method, literal path, headers, query fields and complete JSON bodies. Rules use an ordered `actions` list containing one `respond` action.
- Added the [reporting example](examples/reporting.yaml), CLI and HTTP regression tests, CI checks and Rust Engineer workflows.
- Rejected positional YAML arrays where the schema requires mappings. The first design draft's direct rule-level `respond` was never released. Move that response under `actions: [{ respond: ... }]` if experimenting with a draft fixture.

See [release notes](docs/releases/v0.1.0.md) for limitations.
