# Business Integration Simulator — Project Specification

**Planning baseline:** 2026-12-19  
**Status:** [v0.2.0](docs/releases/v0.2.0.md) supports isolated instances, a management API and static compatibility in both standalone and Docker deployments. Later milestones remain planned.

**Project identity:** Independent Rust open-source simulator. ETRM is the initial reference domain, not a dependency of the engine.

The [v0.2 design and acceptance plan](docs/v0.2-design.md) records the agreed scope and the verification cases. The [configuration reference](docs/configuration.md) defines supported matching semantics. The [contribution workflow](docs/contributing.md) describes the repository and release process.

## 1. Purpose

Build a configurable server that simulates external systems so teams can test an integrator's business logic without requiring live third-party credentials or access.

The project has two goals:

- Provide a practical, reusable solution for integration regression testing, exploratory testing and development.
- Build familiarity with Rust through a real open-source project, with focused learning sessions at major technical milestones.

The primary user may be a developer, QA engineer or business analyst. The first interaction model is configuration files and an API; a GUI follows once the configuration and management contracts are understood.

### Success criteria

- An integrator can redirect its external REST calls to a simulated service.
- A user can configure both successful and failing behavior, including behavior that changes over time.
- Independent tests can run concurrently without sharing mutable simulation state.
- A user or automated test can create, inspect, reset and delete an instance through an API.
- A tester can inspect the resulting interactions and understand which configured behavior occurred.
- A realistic regulatory reporting workflow can be reproduced without calling the real external service.

## 2. Scope

| Area | Agreed direction |
|---|---|
| Protocols | REST and outbound webhooks first; message queues and other protocols later. |
| Behavior | Static and dynamic responses; request matching; conditions; state; data manipulation; scheduled and triggered actions. |
| State | Generic, instance-local data and workflow state, with a repeatable initial state. |
| Configuration | Declarative files initially; reusable templates; scripts as an eventual escape hatch. |
| Instances | Multiple concurrent instances; distinct URL prefixes; dynamic lifecycle. |
| Runtime control | Preconfigured behavior and management API controls can both influence an instance. |
| Time | Scheduled events, request-count triggers, manual triggers, state conditions and simulated time. |
| Observability | Record interactions, matched rules, relevant diagnostics and contract violations. |
| API contracts | Optional OpenAPI import; accepting requests with warnings for violations by default; strict mode optional. |
| Deployment | Standalone Rust executable and Docker support; local, CI and shared environments; in-memory storage initially. |
| Version control | Required from v0.1: Git tracks implementation, tests, examples and documentation together; releases are version-tagged. |
| GUI | Management dashboard first; visual configuration editor later. |

### Boundaries

- The simulator provides the external behavior needed by a test. It is not expected to reproduce every feature or business rule of a real third-party application.
- Verification of internal integrator state and business outcomes belongs to the test harness or the tester. The simulator will expose evidence about what it received and did; assertions against those interactions can be added as a testing capability.
- The engine must remain domain-independent; ETRM entities and regulatory reporting rules belong in example configurations.
- Authentication scenarios may be composed from general endpoint, header and state capabilities. Dedicated authentication helpers are deferred.
- Live third-party proxying, proprietary integration templates and a complete general-purpose application runtime are outside the initial scope.

## 3. Reference workflow: regulatory trade reporting

This example is derived from the user's experience of an integrator submitting trades to a reporting integration and polling for technical and validation receipts. It is a synthetic illustration, not the contract of an actual provider or a representation of regulatory requirements.

One trade has two parties. Depending on the client and integration, one report may cover both parties or separate reports may be submitted. Following submission, the external integration processes the report asynchronously. The integrator polls for new receipts until both the technical and validation receipts are accepted. Rejected reports require human correction before any resubmission.

```mermaid
sequenceDiagram
    participant I as Integrator
    participant S as Simulator
    I->>S: Submit report
    S-->>I: Reporting reference
    I->>S: Poll receipts
    S-->>I: Pending or no new receipts
    Note over S: Generate technical receipt
    I->>S: Poll receipts
    S-->>I: Technical accepted
    Note over S: Generate validation receipt
    I->>S: Poll receipts
    S-->>I: Validation accepted
```

Different integrations can use an individual-report status endpoint or a collection of receipts across reports. The engine must support both without assuming the order in which receipts become available.

| Scenario | Expected simulated behavior |
|---|---|
| Happy path | Both receipts become accepted. |
| Technical rejection | Return a rejected technical receipt. |
| Validation rejection | Return a rejected validation receipt. |
| Delayed receipt | Keep one or both pending until a configured trigger. |
| Missing receipt | Keep a receipt unavailable indefinitely. |
| Temporary outage | Return a configured error during polling; subsequently recover. |
| Duplicate receipt | Return a previously delivered receipt again. |
| Multiple reports | Track each report and receipt independently and expose individual or batched retrieval. |
| Human correction | Allow a subsequent submission to be correlated with or distinguished from the earlier submission, as configured. |

This reference example grows with the releases. It must remain usable with invented data and no company credentials, proprietary payloads or external service calls.

## 4. Domain model

| Concept | Meaning |
|---|---|
| Template | A reusable starting configuration. It can be copied into a scenario and customized. Template inheritance is not required initially. |
| Scenario | A definition of endpoints, initial data, rules, events and controls for a simulated behavior. |
| Instance | An isolated running realization of a scenario, addressed by a unique URL prefix. |
| Record | A generic stored value, typically a JSON object with a configured identifier. |
| Workflow | A sequence of related events and state changes, typically correlated to one record or transaction. |
| Interaction | An observed incoming request or outbound action and its result, with diagnostic context. |

A scenario definition can be reused by multiple instances. Within a single instance, multiple independent records and workflows can exist concurrently.

## 5. High-level architecture

```mermaid
flowchart TD
    C["Configuration files"] --> V["Parser and validator"]
    V --> D["Scenario definitions"]
    M["Management API"] --> R["Instance registry"]
    G["Future dashboard"] --> M
    D --> R
    H["Simulation HTTP API"] --> R
    R --> E["Rule and workflow engine"]
    E --> S["Instance state and data"]
    E --> T["Scheduler and clock"]
    E --> W["Webhook delivery"]
    E --> L["Interaction history"]
    T --> E
```

### 5.1 Interfaces

The management and simulation interfaces share a runtime but serve different purposes. All administrative operations used by a future GUI should be available through the management API so that automation can use the same capabilities.

Schema 2 implements the [management API](docs/management-api.md) and instance paths below. The controls operation is planned for v0.3. Schema 1 retains direct routes.

| Interface | Illustrative operation |
|---|---|
| Management | `POST /admin/v1/instances` — create an instance from a scenario definition. |
| Management | `GET /admin/v1/instances` — list instances. |
| Management | `GET /admin/v1/instances/{id}` — inspect an instance. |
| Management | `POST /admin/v1/instances/{id}/reset` — restore initial state. |
| Management | `DELETE /admin/v1/instances/{id}` — delete an instance. |
| Management | `GET /admin/v1/instances/{id}/interactions` — inspect history. |
| Management | `POST /admin/v1/instances/{id}/controls` — planned runtime controls. |
| Simulation | `/instances/{id}/<configured-path>` — dispatch an integration request. |

Administrative routes must be distinct from configured simulation routes. Generated URLs, such as pagination links, need to retain the appropriate instance prefix. An integrator must be able to use its normal configured paths under the custom base URL.

### 5.2 Rule and workflow engine

The central model is event-driven: **trigger → conditions → ordered actions**.

| Element | Examples |
|---|---|
| Trigger | Incoming HTTP request, scheduled event, request count, state change, manual command. |
| Condition | Method, path, headers, query, body, stored data, counters, state. |
| Action | Respond, retrieve or mutate data, generate a value, schedule an event, send a webhook. |

Execution principles:

- Match relevant routes and evaluate rules in descending explicit priority; equal priorities use declaration order (first match wins).
- Provide configurable fallback behavior when no rule matches. By default an unhandled request should fail clearly and be recorded, rather than silently produce a successful response.
- Run an action sequence in a defined order. Record the matched rule and outcome.
- Validate configurations before creation. Invalid syntax, missing references and incompatible actions are errors. Detectable overlaps and conflicts are warnings; arbitrary expressions or scripts may make complete conflict detection impossible.
- Treat user-defined data as generic values, not built-in trade or reporting types.

The engine should expose a small set of typed actions and conditions, with an extension boundary. Complex expressions and scripts should be considered only after representative configurations show where the declarative model falls short.

### 5.3 Isolation, reset and concurrency

Every instance owns its data, counters, runtime settings, scheduled events and history. Common definitions and templates may be shared as immutable input.

Reset restores the original configured data, counters and controls. Pending events and webhook actions from the previous run must be canceled or prevented from mutating reset state. Deletion releases the instance's resources and prevents further dispatch.

In v0.2, reset increments the instance generation and preserves the latest 256 interactions across generations. Deletion drops the data and history. The [stateful runtime](docs/architecture.md#instance-and-transaction-boundaries) serializes commits per instance. Late requests cannot cross reset or deletion. History export and shared deployments remain open.

Within an instance the commit lock defines execution order. Each request's writes and ID allocation commit together after successful response preparation. Requests in different instances do not share mutation locks. Future event ordering must preserve these guarantees.

### 5.4 Time and failures

Provide a clock abstraction so the engine can depend on simulated or real time without reworking workflow logic. Eventually users can:

- Schedule events at delays or timestamps.
- Trigger events after a specified number of requests.
- Release events manually using the management API.
- React to state conditions.
- Advance virtual time to run scheduled events without waiting in real time.

Virtual time controls the simulator, not the integrator's own polling interval. The test environment must configure or otherwise control that separately if necessary.

Failure behaviors include HTTP errors, delayed responses, absent receipts, duplicates, malformed payloads where intentionally configured, and temporary outages. Transport-level failures and advanced scheduling semantics should be introduced incrementally.

### 5.5 Storage and observability

Start with in-memory storage and explicit state reset. Use a storage boundary to avoid coupling the rule engine to a specific persistence backend. Persistent storage is optional and deferred.

History should include a correlation identifier, timestamp, instance and reset generation, request metadata, selected rule, response or action result, and applicable warnings. Outbound webhooks are also recorded. Payload inclusion, redaction and bounded retention are required design considerations before shared deployment; defaults and retention limits remain to be decided.

### 5.6 Contract import and validation

OpenAPI import should scaffold endpoints, methods, schemas, parameters and available examples. It should not pretend to infer business workflows that documentation does not describe.

Keep imported contracts distinct from custom behavior definitions so updating a specification does not silently replace configured rules. The default contract-violation policy is **warn and continue configured behavior**, not automatic rejection. Optional strict mode can enforce the contract when desired. Warnings must be visible in the history.

### 5.7 Deployment and extensions

v0.2 supports a standalone executable and a Linux container image for local and CI use. Both execute the same validated scenario. The Docker image includes static and stateful synthetic scenarios and accepts a read-only configuration mount. An external database is not needed initially. The simulator targets local development, disposable CI runs and eventually shared environments.

For shared deployment, management access, instance authorization, resource limits and log retention require explicit decisions. Configured mock authentication is different from protecting the management API itself.

Protocol adapters and custom script execution, if introduced, connect to the common event/action engine and its instance boundaries. The core will not depend on proprietary ETRM interfaces.

## 6. Configuration design (draft)

YAML is the initial authoring format. See the [schema 1 and 2 reference](docs/configuration.md) for implemented behavior. The configuration is a versioned declarative document interpreted by the engine, with a typed structure rather than unrestricted program execution. A Rust implementation can later expose a schema for tooling and editors.

Proposed design conventions:

- `schema_version` identifies the configuration format independently of the server version.
- A scenario defines route patterns, ordered rules, responses, initial collections and named events.
- Matching supports literals and structured expressions over request and state context.
- Response and data templates may refer to request values, path variables and generated values.
- Actions have typed parameters; conditions and actions are validated before use.
- Runtime controls modify instance behavior through named, configured mechanisms rather than editing the source definition by default.
- Configuration files become the source of truth for the eventual visual editor.

The following YAML is **illustrative design only**. Keys, syntax and references are not yet a supported public contract.

```yaml
schema_version: 1
name: regulatory-reporting-happy-path

initial_data:
  reports: {}

routes:
  - method: POST
    path: /reports
    rules:
      - name: submit-report
        priority: 10
        actions:
          - generate_id:
              as: report_id
          - store:
              collection: reports
              key: "${vars.report_id}"
              value:
                trade: "${request.body}"
                technical: PENDING
                validation: PENDING
          - schedule:
              event: technical-accepted
              after: 5s
              context: { report_id: "${vars.report_id}" }
          - schedule:
              event: validation-accepted
              after: 15s
              context: { report_id: "${vars.report_id}" }
          - respond:
              status: 201
              body: { reference: "${vars.report_id}" }

  - method: GET
    path: /reports/{id}
    rules:
      - name: get-report
        when:
          record_exists: { collection: reports, key: "${request.path.id}" }
        actions:
          - retrieve:
              collection: reports
              key: "${request.path.id}"
              as: report
          - respond:
              status: 200
              body: "${vars.report}"
    fallback:
      status: 404

events:
  technical-accepted:
    actions:
      - update:
          collection: reports
          key: "${event.context.report_id}"
          set: { technical: ACCEPTED }
  validation-accepted:
    actions:
      - update:
          collection: reports
          key: "${event.context.report_id}"
          set: { validation: ACCEPTED }
```

This example demonstrates a configuration shape across several planned releases; v0.2 implements a subset with schema 2 and a response field named `json`. It deliberately omits real API field names, authentication, contractual validation, batched receipt retrieval and failure cases.

Decisions to make during configuration design: expression semantics, path matching syntax, scalar type coercion, variable scopes, action failure and transaction behavior, schema migration, template composition, and the scripting extension contract.

## 7. Incremental release plan

Versions below are proposed milestones, not promises of release dates. Each has a usable increment, documented limitations and testable acceptance criteria. The architecture accounts for later features without implementing them prematurely.

| Version | Deliverable | Acceptance criteria |
|---|---|---|
| v0.1 | Standalone and Docker delivery of a stateless REST engine with validated YAML, method, path, header, query and JSON body matching, priority, fallback and static responses. | Multiple routes and rules use an ordered `actions` list with exactly one `respond` action. Matching and precedence are predictable. Invalid configuration fails with useful diagnostics. Unmatched calls produce the documented fallback. The reporting example runs locally with `bis` and Docker. The non-root image accepts a mounted scenario and rejects an invalid file before serving. |
| v0.2 | Stateful runtime and management API: isolated instances, data, dynamic responses, lifecycle, history. | Two instances of the same scenario use different URL prefixes and independent state. Create/reset/delete works through the API. Stored records can be retrieved; reset restores initial values; interactions identify the matched rule. |
| v0.3 | Workflow engine: schedules, webhooks, counters, state conditions, manual controls, clock abstraction and virtual-time control. | The synthetic reporting example demonstrates accepted, rejected and pending receipts independently across multiple reports; batched or individual polling is possible; configured webhooks and runtime controls work; advancing virtual time releases scheduled events; a reset cannot execute an earlier generation's pending actions. |
| v0.4 | OpenAPI import and validation. | An OpenAPI specification produces a documented, editable scaffold; custom behaviors can be added; validation violations generate history warnings without blocking by default; optional strict validation is demonstrated. |
| v0.5 | Management dashboard. | A tester can create, inspect, reset and delete instances, inspect history/state and operate supported controls using the management API. The headless API remains usable. |
| v0.6 | Visual configuration and workflow authoring. | Supported file-based configurations can be loaded, edited, validated and exported without losing supported behavior; reusable templates can seed new scenarios. Unsupported fields are surfaced rather than silently deleted. |
| Later | Optional persistence, messaging adapters, extensible scripting, dedicated authentication helpers and additional protocols. | Scope each capability against concrete integration cases before adding it. |

The Cargo package is `business-integration-simulator` and the executable is `bis`. The first release includes a [Docker build and run workflow](README.md#docker). The first end-to-end stateful reference scenario is targeted for v0.3. We can revise milestones as implementation reveals dependencies. A stable v1.0 release should be defined once the core configuration and management contracts mature.

### Release gate

For every version:

1. Implement only its agreed scope and address relevant regressions.
2. Verify it with meaningful automated tests, the applicable existing regression suite, and a runnable example. Check the invariants and reproducibility requirements in [ENGINEERING_STRATEGY.md](ENGINEERING_STRATEGY.md).
3. Update all affected documentation and configuration/API references.
4. Document changes in a changelog, including known limitations and incompatible changes with migration guidance.
5. Review the result against the version's acceptance criteria.
6. Prepare the version and release notes, and tag the verified Git revision (for example, `v0.1.0`). Arrange publication separately.

## 8. Documentation and learning

Documentation is part of every version's deliverable. Keep it alongside the source code so a version's documentation matches that version's implementation.

Proposed documentation structure as the project grows:

| Path | Purpose |
|---|---|
| `README.md` | Project purpose, supported features, quick start and links. |
| `PROJECT_SPEC.md` | Living product and architecture direction; this planning baseline. |
| `ENGINEERING_STRATEGY.md` | Rust-adapted engineering principles, implementation workflow, deterministic testing, invariants and regression discipline. |
| `docs/getting-started.md` | Installation, deployment and first simulation. |
| `docs/configuration.md` | Supported configuration syntax, semantics and examples. |
| `docs/management-api.md` | Supported management API operations and errors. |
| `docs/architecture.md` | Runtime components, boundaries and important design decisions. |
| `docs/contributing.md` | Build/test workflow and contribution guidance. |
| `examples/` | Runnable configurations, including the evolving reporting scenario. |
| `CHANGELOG.md` | Version history, compatibility changes and migration notes. |

Documentation must distinguish implemented behavior from planned capabilities. Example configurations should be validated and exercised alongside the code. Revise existing documentation when behavior changes; use source-control versions and releases to preserve prior documentation.

### Version control

Git is mandatory from v0.1. Track source, dependency manifests and lockfile, configuration examples, tests, documentation and release notes together. Use a simple branch workflow, focused commits with meaningful messages, and a stable main branch. Tag each verified release using a version such as `v0.1.0`, so its code, tests and documentation can be retrieved at the same revision. Exclude generated artifacts, local configuration and secrets according to the [contribution workflow](docs/contributing.md).

The owner established the [GitHub repository](https://github.com/PokeThatWizard/business-integration-simulator) with an [MIT license](LICENSE). Publication automation remains open.

Learning sessions occur at meaningful milestones, not for every change. Topics may include Rust's type system and error handling during configuration parsing, async HTTP and shared state during the runtime, concurrency and ownership during instance isolation, and scheduling/clock abstractions during workflows. The assistant handles routine implementation and explains significant design choices.

### Engineering philosophy and verification

Adopt a Rust-adapted engineering philosophy inspired by TigerBeetle's TigerStyle and deterministic simulation testing. Prioritize correctness, predictable behavior, simplicity, appropriate performance and developer experience. Define invariants and observable contracts before implementing substantial features; keep state and side effects explicit; use Rust's types, ownership and recoverable error handling to make correct behavior easier to maintain.

Design the engine for reproducible testing by controlling relevant sources of nondeterminism, including time, generated values, event ordering and external effects. Introduce property-based testing and deterministic simulation progressively as the engine develops. Preserve reproducible failures as regression cases, and verify earlier supported behavior at every release.

The companion [ENGINEERING_STRATEGY.md](ENGINEERING_STRATEGY.md) documents the principles, concrete examples, testing layers, staged implementation and contribution workflow. It is intentionally reusable by developers of other stateful Rust applications. Treat it as a living development standard, not a claim that the full strategy is implemented already.

### Development tooling: Graphify

The user prefers [Graphify](https://github.com/Graphify-Labs/graphify) for codebase understanding and development with Codex. Its role is developer tooling: map Rust source and project documentation into a queryable knowledge graph to help trace dependencies, navigate unfamiliar code and explain architectural relationships. It is not a dependency of the simulator's runtime.

- Set up the local Graphify CLI and Codex integration when the initial repository and Rust source exist.
- Refresh the graph at significant changes and release milestones, alongside documentation revisions.
- Use graph queries as navigation aids, verifying inferred relationships against source code and versioned documentation.
- Avoid indexing credentials or proprietary client material. Code parsing is local; documentation analysis may use a configured model backend.

The [local Graphify workflow](docs/contributing.md#graphify-for-local-navigation) uses code-only extraction and disposable ignored graphs. The simulator must remain buildable and usable without Graphify.

### Codex development approach: one agent, multiple skills

The primary [Rust Engineer](AGENTS.md) is responsible for implementation, project context, design decisions and development progress. Repository skills provide repeatable workflows for this role.

| Skill | Responsibility |
|---|---|
| Rust implementation | Write, test and refactor idiomatic Rust code within the agreed version scope. This is the default working mode. |
| Rust Mentor | Teach using the project's actual code, explain Rust concepts and trade-offs, challenge understanding and offer focused exercises. Activate on request or at agreed learning milestones. |
| Architecture review | Challenge designs, evaluate alternatives and verify alignment with the project specification. |
| Documentation | Keep user guides, examples, API and configuration references aligned with implemented behavior. |
| Release review | Review code quality, tests, documentation, changelog, known limitations and the version's acceptance criteria. |

Use the primary agent for routine work and invoke the relevant skills as needed. Introduce additional agents only when independent review, genuinely parallel tasks or isolated context provide a concrete benefit. Agent and skill configuration is development tooling, not part of the simulator's runtime.

The [development tooling review](docs/contributing.md#development-tools) covers Context7, Superpowers, rust-analyzer and Rustlings. The initial Cargo project includes automated formatting, Clippy and test checks.

## 9. Decisions still open

These are implementation decisions, not blockers to the product direction. They should be resolved in the relevant milestone:

- Distribution channels and release automation.
- Future schema evolution, expression language and dynamic path patterns.
- Whether to extend the single startup definition to a scenario catalog.
- Scheduler ordering and interactions with the instance commit order.
- Interaction log retention, redaction, export and administrative access for shared deployments.
- OpenAPI versions and import/validation coverage.
- GUI technology and visual editor scope.
- Extension protocol, scripting runtime and optional persistence.

## 10. Next step

Use the [v0.2 acceptance cases](docs/v0.2-design.md#release-evidence) as the regression baseline for v0.3. Define event ordering, reset cancellation and virtual clock behavior before implementing scheduled actions.
