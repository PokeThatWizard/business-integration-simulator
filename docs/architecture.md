# Architecture decisions

## One package with a pure selector

The [CLI](../src/main.rs) reads one bounded local file, validates it and only then binds the configured IPv4 listener (loopback by default). The [HTTP adapter](../src/http.rs) shares an immutable scenario through `Arc`. Each request gets fresh input data. The [engine](../src/engine.rs) selects by method and path, then applies conditions without performing I/O. Tests exercise the same selector as the HTTP adapter.

The observable contract covers the winning rule or fallback, response status and configured content. Socket timing, HTTP-generated fields and log interleaving are outside it. A bounded linear scan keeps ordering visible. Reconsider indexing only with measured workloads.

## Validate once

[Configuration loading](../src/config.rs) uses serde-saphyr with explicit budgets and duplicate rejection. Resolving YAML scalars before typed deserialization prevents accidental coercion. An explicit shape check prevents positional sequences from becoming structs. Serde rejects unknown fields, and serde_path_to_error preserves the field path. The validator checks cross-field constraints and prepares static JSON response bytes before serving.

Every rule has exactly one final response. Schema 1 compiles to a static reply. Schema 2 validates the order of [actions](../src/actions.rs), declared collections and variable bindings before serving. Rules remain independent of I/O.

## Deterministic precedence

Use a stable descending sort by priority, including negative values and both signed integer extremes. Ties keep declaration order. Warnings use the original order for reporting. A rule is shadowed when an earlier winner requires a subset of its exact conditions. Compatible equal priorities can also overlap without one shadowing the other. The first matching rule wins even when there is a warning.

## Controlled effects

Axum supplies HTTP/1 serving with a two-worker Tokio runtime. A single fallback handler keeps method decisions in the engine. The adapter limits body reads before selection and handles transport errors. The service is intended for local synthetic data. Shared deployments require further limits and access controls.

The example's trade and receipt fields are opaque JSON. The HTTP adapter routes schema 1 directly. Only schema 2 enables management requests and strips an instance prefix from simulation requests. Existing static configurations can continue to define their own admin-like paths.

## Instance and transaction boundaries

The [registry](../src/instances.rs) maps monotonically increasing IDs to independently locked instances. The registry lock only protects membership and ID allocation. A request obtains a handle and generation before asynchronous body reads. Each instance serializes generation checks, synchronous actions and history append. Reset increments the generation. Deletion invalidates outstanding handles before removing membership. There is no global transaction for listing instances.

A write stages a copy of the bounded record index. Unmodified JSON payloads share immutable bytes. Reads in the same execution see earlier staged writes. The final JSON must render successfully before the new index and ID sequence replace the old state. This trades bounded index copying for simple rollback. History stores the matched rule or failure and sequence even when actions fail. The adapter supplies a timestamp for diagnostics. Ordering uses the instance sequence alone.

The [v0.2 invariants](v0.2-design.md) cover reset and deletion during input. There is no scheduler or outbound delivery in this release.

## Docker delivery

The [multi-stage Dockerfile](../Dockerfile) builds the same executable with the locked dependencies and digest-pinned Rust and Debian images. The final image runs as UID and GID 10001 with a read-only root filesystem in the documented commands. The [build context](../.dockerignore) includes the Rust source, manifests, license and bundled reporting YAML. Local scenarios stay on the host.

Docker's entrypoint supplies `--bind 0.0.0.0` so port forwarding reaches the listener. The [example commands](../README.md#docker) publish on host loopback. Other containers on the same network may also reach the service. An optional read-only file mount replaces the default input at `/etc/bis/scenario.yaml`. Startup validation, route selection and error handling are shared with the standalone binary.
