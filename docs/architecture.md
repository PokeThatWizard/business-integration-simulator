# Architecture decisions

## Embedded AMQP

The [registry](../src/transforms.rs) resolves each approved schema 5 alias to an immutable built-in or [compiled script](../src/script.rs) when loading a scenario. Each call sees one value and returns a checked value or an error. The evaluator owns the budget and the existing action transaction owns effects. Instance clones share immutable bindings. Recovery rebinds the pinned definition under current operator approvals. See the [built-in design](v1.3-design.md) and [runtime comparison](v1.4-design.md). The script compiler checks both branches and emits only a closed subset of evaluator operations. A call has a fresh set of scalar variables and no state handle.

[Schema 5](business-rules.md) uses a [pure evaluator](../src/expression.rs) with trigger-specific inputs and a budget shared by the attempted predicates and the selected program. The [fixed-point decimal type](../src/decimal.rs) checks range and exactness without floating point. Searches traverse the staged instance's ordered records. Events compute updates from a single snapshot, prepare receipts and webhook data from the resulting record and commit only after successful rendering. Read-only assertions see a redacted interaction. See [the design decisions](v1.2-design.md#decisions-before-implementation).

[Schema 4](messaging.md) extends the instance transaction. The [queue model](../src/messaging.rs) owns bounded topology, ordering, credit, copy identity, retry and settlement. Immutable payloads are shared by fanout copies, with every copy charged against capacity. One transition reserves all required destinations. A full destination prevents every related write and publication.

[The adapter](../src/amqp.rs) uses amq-protocol 10.9.0 with default features disabled for frame encoding and decoding. The [two-client experiment](../experiments/amqp/README.md) justified using this codec for both directions. Session authentication, frame and body bounds, channel tags, timers and socket effects remain outside the decision model. A generation-bound ticket gates each mutation. Network writes follow the instance commit.

Admission and handler execution use successive checkpoints. A failed handler checkpoint preserves the admitted input for later processing. Only persistent copies on durable queues enter SQLite. Recovery requeues unsettled copies within their remaining attempt budget. Live connections and subscriptions always start empty.

## One package with a pure selector

The [CLI](../src/main.rs) reads one bounded local file, validates it and only then binds the configured IPv4 listener (loopback by default). The [HTTP adapter](../src/http.rs) shares an immutable scenario through `Arc`. Each request gets fresh input data. The [engine](../src/engine.rs) selects by method and path, then applies conditions without performing I/O. Tests exercise the same selector as the HTTP adapter.

The observable contract covers the winning rule or fallback, response status and configured content. Socket timing, HTTP-generated fields and log interleaving are outside it. A bounded linear scan keeps ordering visible. Reconsider indexing only with measured workloads.

## Validate once

[Configuration loading](../src/config.rs) uses serde-saphyr with explicit budgets and duplicate rejection. Resolving YAML scalars before typed deserialization prevents accidental coercion. An explicit shape check prevents positional sequences from becoming structs. Serde rejects unknown fields, and serde_path_to_error preserves the field path. The validator checks cross-field constraints and prepares static JSON response bytes before serving.

Every rule has exactly one final response. Schema 1 compiles to a static reply. Schemas 2 and 3 validate the order of [actions](../src/actions.rs), declared collections and variable bindings before serving. Rules remain independent of I/O.

## Deterministic precedence

Use a stable descending sort by priority, including negative values and both signed integer extremes. Ties keep declaration order. Warnings use the original order for reporting. A rule is shadowed when an earlier winner requires a subset of its exact conditions. Compatible equal priorities can also overlap without one shadowing the other. The first matching rule wins even when there is a warning.

## Controlled effects

Axum supplies HTTP/1 serving with a two-worker Tokio runtime. A single fallback handler keeps method decisions in the engine. The adapter limits body reads before selection and handles transport errors. The service is intended for local synthetic data. Shared deployments require further limits and access controls.

The example's trade and receipt fields are opaque JSON. The HTTP adapter routes schema 1 directly. Schemas 2 and 3 enable management requests and strip an instance prefix from simulation requests. Existing static configurations can continue to define their own admin-like paths.

## Instance and transaction boundaries

The [registry](../src/instances.rs) maps monotonically increasing IDs to independently locked instances. The registry lock protects membership and ID allocation, including the initial checkpoint. A request obtains a handle and generation before asynchronous body reads. Each instance serializes generation checks, synchronous actions and history append. Reset increments the generation. Deletion invalidates outstanding handles before removing membership. There is no global transaction for listing instances.

A write stages a copy of the bounded record index. Unmodified JSON payloads share immutable bytes. Reads in the same execution see earlier staged writes. The final JSON must render successfully before the new index and ID sequence replace the old state. This trades bounded index copying for simple rollback. History stores the matched rule or failure and sequence even when actions fail. The adapter supplies a timestamp for diagnostics. Ordering uses the instance sequence alone.

The [v0.2 invariants](v0.2-design.md) cover reset and deletion during input. These guarantees also apply to workflow controls.

## Workflow execution

[Schema 3](configuration.md#schema-3) moves final rule selection under the instance lock because two concurrent requests must observe distinct counts and consistent stored data. Route lookup and input normalization stay outside. The count measures attempts. A staged copy of the bounded [workflow state](../src/workflow.rs) includes the pending queue and insertion counter. A rule commits its records, IDs and schedules together. Event definitions are immutable and shared.

Use a sorted map keyed by deadline and insertion number. A single queue per instance makes reset and tie ordering explicit. Scheduled patches run synchronously in deadline order. Each patch commits independently. The [clock adapter](../src/instances.rs) supplies elapsed milliseconds from a virtual advance or monotonic timer. Real mode has one wakeable timer per instance. Virtual mode has no background timer.

The [webhook adapter](../src/webhook.rs) reuses Hyper HTTP/1 and Tokio. The fixed local address avoids DNS and redirects. A bounded FIFO separates delivery from event execution. Workers hold weak handles between operations. Reset or deletion aborts the workers. Every wake and delivery result rechecks the generation under the instance lock. A request that reached a receiver cannot be recalled. The [v0.3 acceptance plan](v0.3-design.md) covers those boundaries, including delayed controls and injected delivery failures.

## OpenAPI contract boundary

The [importer](../src/openapi.rs) and managed runtime compile the same restricted set of operations and [request schemas](../src/schema.rs). They reuse the existing budgeted YAML reader and JSON types. Explicitly rejecting unsupported request keywords keeps the strict mode predictable. Local references have expansion and depth budgets. Generated output passes through the production loader before the CLI creates a new file. The contract snapshot remains separate from editable behavior.

The HTTP adapter normalizes inputs once, checks an immutable contract outside the instance lock and passes the findings through the original generation ticket. Warnings share the selected rule's history entry. Strict rejection reaches the same history path without executing the rule or consuming its counter. A reset during body input invalidates both the request and its findings. See the [v0.4 design](v0.4-design.md).

## Docker delivery

The [multi-stage Dockerfile](../Dockerfile) builds the same executable with the locked dependencies and digest-pinned Rust and Debian images. The final image runs as UID and GID 10001 with a read-only root filesystem in the documented commands. The [build context](../.dockerignore) includes the Rust source, manifests, license and bundled reporting YAML. The build runs the OpenAPI importer and copies the generated JSON and synthetic contract into the runtime image. Local scenarios stay on the host.

Docker's entrypoint supplies `--bind 0.0.0.0` so port forwarding reaches the listener. The [example commands](../README.md#docker) publish on host loopback. Other containers on the same network may also reach the service. An optional read-only file mount replaces the default input at `/etc/bis/scenario.yaml`. Startup validation, route selection and error handling are shared with the standalone binary.

## Dashboard boundary

The [opt-in router](../src/http.rs) embeds three assets. A [plain browser client](../src/app.js) calls the same management API as automation. Commands run serially and never retry automatically. Explicit refresh avoids background polling and leaves selection under the tester's control.

The [snapshot](management-api.md#dashboard-inspection) captures immutable handles to bounded records, cloned history, permitted event names and a summary while holding one instance lock. JSON serialization and transport run after the lock is released. This costs a bounded copy of the index and history per request and prevents combining two generations. Rendering data as text and restricting asset origins keeps submitted markup inert. See the [design and checks](v0.5-design.md).

## Scenario authoring

The [designer](designer.md) edits the uncompiled definition in a browser tab. Selecting a built-in template reads one of ten embedded files. No server-side file access, persistence or runtime replacement is needed. A second process can run the export without touching existing instances. Dashboard opt-in keeps all designer routes outside schema 1 and headless dispatch.

The [document adapter](../src/designer.rs) checks the source tree against the normalized export and loads the download through the production validator. The HTTP adapter runs validation in a blocking task with two permits per server. The worker owns its permit through completion, including client disconnects. The [browser](../src/designer.js) keeps number tokens and edited JSON fragments intact for that check. The model preserves declaration order even when execution would sort rules by priority. The [acceptance plan](v0.6-design.md) describes the trade-offs.

## Catalog ownership and durability

The [catalog](../src/catalog.rs) keeps the latest definition for each name. A save compares the expected revision while holding the catalog lock. Launch takes an immutable reference. An admitted request carries that definition and generation through the body read. Reset reads the pinned seed. Replacing a catalog entry cannot change an active request's route, validation policy or event definitions. Storing a copy of the definition with each persistent instance avoids a revision archive and reference-count cleanup on deletion.

The [SQLite adapter](../src/storage.rs) owns one exclusively locked connection and a versioned schema. It serializes commits across instances. Each saved instance includes its bounded records as JSON strings, workflow queue and counters, generation and retained entries. The startup identity uses the exact input text and contract settings. Recovery revalidates definitions and checks state bounds before workers resume. See the [recovery contract](workspace.md#storage-and-recovery).

The [instance boundary](../src/instances.rs) keeps a rollback copy in persistent mode. A request, event, reset, prune or clock change updates the snapshot before acknowledging success. Reserved channel slots release outbound notifications only after commit. A failed checkpoint restores the previous data, generation, sequence and history. Creation and catalog saves commit their allocator changes in the same transaction. SQLite never calls back into runtime locks. Synchronous disk latency and snapshot copying can delay other requests. The [acceptance plan](v0.7-design.md) targets a bounded local workspace.

## Route precedence, response effects and assertions

The loader rejects equal-specificity overlaps per method. A stable sort by number of variables puts literals first while retaining original indexes for workflow counters. Both the [engine](../src/engine.rs) and [contract adapter](../src/openapi.rs) use whole segments. Contract binding uses position so that imported trailing variables still work with the earlier `{id}` spelling.

The HTTP adapter reserves bounded delay capacity before rule selection. The engine returns a reply description. Advisory response checks run on expanded bytes inside the existing commit boundary, adding diagnostics to the same entry. Delivery happens after storage succeeds and the lock is released. An error-producing HTTP body simulates an incomplete transfer. Delay uses real elapsed time. The committed observation survives client cancellation.

The [verifier](../src/verification.rs) checks the sequence span against the number of retained entries before excluding internal activity. With unique increasing sequences, equality proves that no entry in the requested suffix is missing. This prevents a duplicate submission disappearing behind eviction and producing a false pass. Checking a plan does not advance clocks or consume attempts. See the [v0.8 design](v0.8-design.md).

## Shared access and callbacks

[Access policy](../src/access.rs) is immutable for a process. Authentication, rate admission and role checks precede body reads. The [HTTP adapter](../src/http.rs) removes the reserved header before rule matching. Readers can inspect retained data. All simulated routes require owner or admin privileges since polling can consume counters or commit effects. Recheck grants after a slow management body. Quota admission and ID allocation use the registry lock. Access changes persist under the instance lock and roll back on storage failure. Startup fingerprints separate shared and local databases. Neither credentials nor the destination policy enter SQLite.

[Named callbacks](shared.md#https-webhooks) use Hyper over Tokio Rustls, with a literal socket address and separate server name. The ring provider supports conventional TLS 1.2 and 1.3 without a CMake dependency on Windows. Rustls marks this provider deprecated because it lacks post-quantum support. For v1.0 retain the locked provider for the established Windows and Linux builds. Reassess the build dependencies and migration to a provider with post-quantum support on the next TLS upgrade. The TLS test uses a temporary rcgen identity and a local receiver. Each attempt occupies the existing worker. Backoff sleeps outside locks. Generation checks and worker cancellation protect later runs. [Design and acceptance checks](v0.9-design.md) cover the operating limits.

## Stable operations

[Offline validation](../src/http.rs) shares startup checks and skips SQLite, binding and worker startup. [Offline copies](../src/maintenance.rs) use a read-only SQLite transaction, the [SQLite backup API](https://www.sqlite.org/backup.html), integrity checks and ordinary workspace recovery on a temporary sibling file. A no-clobber publish step protects existing files. Both maintenance commands use this path so backup and restore enforce identical invariants.

The runtime records the submission sequence on scheduled jobs. Older checkpoints may lack that field. In that case the event starts a new diagnostic chain. Buffer redacted observations until the per-instance commit succeeds. On persistence failure discard them with reserved callbacks and restore manual redelivery state. A bounded writer keeps stderr I/O outside the commit lock. Aggregate metrics read queue depths without driving time or recording simulated attempts.

The listener drains admitted requests for up to eight seconds after Ctrl+C or Unix SIGTERM. This is a deadline for HTTP work, not a guarantee of external delivery. [Operational limits](operations.md) and [compatibility checks](v1.0-design.md) apply across both platforms.

## Portable snapshots

The [file boundary](../src/project_files.rs) limits named resources, verifies canonical bytes and never extracts archives. The [project loader](../src/project.rs) checks pins and prepares one normalized scenario. Only the operator can turn the validated snapshot into a workspace. [Replay](../src/replay.rs) dispatches through the normal HTTP handler without binding a socket. Catalog recovery verifies both the resource lock and the stored scenario projection before applying current approvals. See the [v1.5 decisions](v1.5-design.md).
