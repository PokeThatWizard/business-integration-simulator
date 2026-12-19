# Architecture decisions for v0.1

## One package with a pure selector

The [CLI](../src/main.rs) reads one bounded local file, validates it and only then binds the configured IPv4 listener (loopback by default). The [HTTP adapter](../src/http.rs) shares an immutable scenario through `Arc`. Each request gets fresh input data. The [engine](../src/engine.rs) selects by method and literal path, then applies conditions without performing I/O. Tests exercise the same selector as the HTTP adapter.

The observable contract covers the winning rule or fallback, response status and configured content. Socket timing, HTTP-generated fields and log interleaving are outside it. A bounded linear scan keeps ordering visible. Reconsider indexing only with measured workloads.

## Validate once

[Configuration loading](../src/config.rs) uses serde-saphyr with explicit budgets and duplicate rejection. Resolving YAML scalars before typed deserialization prevents accidental coercion. An explicit shape check prevents positional sequences from becoming structs. Serde rejects unknown fields, and serde_path_to_error preserves the field path. The validator checks cross-field constraints and prepares JSON response bytes before serving.

The typed action list accepts exactly one response. This preserves the agreed file shape while avoiding any transaction or execution framework. Adding new actions will require an explicit ordering and failure contract. The rule selector only sees validated conditions and a prepared response.

## Deterministic precedence

Use a stable descending sort by priority, including negative values and both signed integer extremes. Ties keep declaration order. Warnings use the original order for reporting. A rule is shadowed when an earlier winner requires a subset of its exact conditions. Compatible equal priorities can also overlap without one shadowing the other. The first matching rule wins even when there is a warning.

## Controlled effects

Axum supplies HTTP/1 serving with Tokio's current-thread runtime. A single fallback handler keeps method decisions in the engine. The adapter limits body reads before selection and handles transport errors. The service is intended for local synthetic data. Shared deployments require further limits and access controls.

The example's trade and receipt fields are opaque JSON. There is no submission store or clock. Future instance mounting belongs at the adapter boundary. State, scheduling and webhooks remain outside this milestone.

## Docker delivery

The [multi-stage Dockerfile](../Dockerfile) builds the same executable with the locked dependencies and digest-pinned Rust and Debian images. The final image runs as UID and GID 10001 with a read-only root filesystem in the documented commands. The [build context](../.dockerignore) includes the Rust source, manifests, license and bundled reporting YAML. Local scenarios stay on the host.

Docker's entrypoint supplies `--bind 0.0.0.0` so port forwarding reaches the listener. The [example commands](../README.md#docker) publish on host loopback. Other containers on the same network may also reach the service. An optional read-only file mount replaces the default input at `/etc/bis/scenario.yaml`. Startup validation, route selection and error handling are shared with the standalone binary.
