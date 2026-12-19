# Changelog

## [0.1.0](docs/releases/v0.1.0.md) — 2026-12-19

- Added `bis`, a local HTTP simulator with one validated YAML scenario, deterministic rule ordering, static JSON or empty responses and per-route fallbacks.
- Included a [Linux Docker image](README.md#docker) in v0.1 with the bundled reporting example, read-only scenario overrides and an automated container regression test. The new `--bind` option defaults to `127.0.0.1` for standalone runs.
- Added matching by method, literal path, headers, query fields and complete JSON bodies. Rules use an ordered `actions` list containing one `respond` action.
- Added the [reporting example](examples/reporting.yaml), CLI and HTTP regression tests, CI checks and Rust Engineer workflows.
- Rejected positional YAML arrays where the schema requires mappings. The first design draft's direct rule-level `respond` was never released. Move that response under `actions: [{ respond: ... }]` if experimenting with a draft fixture.

See [release notes](docs/releases/v0.1.0.md) for limitations.
