# Changelog

## Unreleased

- Added `bis`, a loopback HTTP simulator with one validated YAML scenario, deterministic rule ordering, static JSON or empty responses and per-route fallbacks.
- Added matching by method, literal path, headers, query fields and complete JSON bodies. Rules use an ordered `actions` list containing one `respond` action.
- Added the [reporting example](examples/reporting.yaml), CLI and HTTP regression tests, CI checks and Rust Engineer workflows.
- Rejected positional YAML arrays where the schema requires mappings. The first design draft's direct rule-level `respond` was never released. Move that response under `actions: [{ respond: ... }]` if experimenting with a draft fixture.

See [candidate notes](docs/releases/v0.1.0.md) for limitations.
