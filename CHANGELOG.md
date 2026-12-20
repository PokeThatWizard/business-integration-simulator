# Changelog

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
