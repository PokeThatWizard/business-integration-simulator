# Business Integration Simulator — Project Specification

**Planning baseline:** 2026-12-19  
**Status:** [v1.5.0](docs/releases/v1.5.0.md) adds [portable projects and offline replay](docs/projects.md). [v1.4.0](docs/releases/v1.4.0.md) adds [sandboxed scripts](docs/scripting.md). [v1.3.0](docs/releases/v1.3.0.md) adds [versioned Rust transformations](docs/transformations.md). [v1.2.0](docs/releases/v1.2.0.md) adds [data-driven business rules](docs/business-rules.md). [v1.1.0](docs/releases/v1.1.0.md) adds [local AMQP messaging](docs/messaging.md) alongside HTTP. [v1.0.0](docs/releases/v1.0.0.md) defines [1.x compatibility](docs/compatibility.md) and adds [offline validation, verified backups, shutdown and diagnostics](docs/operations.md) to local and [shared workspaces](docs/shared.md). It supports local OpenAPI import and request validation alongside timed workflows, isolated instances and static responses. Later milestones remain planned.

**Project identity:** Independent Rust open-source simulator. ETRM is the initial reference domain, not a dependency of the engine.

The [v1.0 design and acceptance plan](docs/v1.0-design.md) records the agreed scope and the verification cases. The [configuration reference](docs/configuration.md) defines supported matching semantics. The [contribution workflow](docs/contributing.md) describes the repository and release process.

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
| Protocols | REST and outbound webhooks today. An optional embedded AMQP 0-9-1 broker shares instance state. |
| Behavior | Static and dynamic responses; request matching; conditions; state; data manipulation; scheduled and triggered actions. |
| State | Generic, instance-local data and workflow state, with a repeatable initial state. |
| Configuration | Declarative files and reusable templates. Schema 5 supports structured expressions, operator-approved built-ins and typed external scripts. |
| Instances | Multiple concurrent instances; distinct URL prefixes; dynamic lifecycle. |
| Runtime control | Preconfigured behavior and management API controls can both influence an instance. |
| Time | Scheduled events, request-count triggers, manual triggers, state conditions and simulated time. |
| Observability | Record interactions, matched rules, relevant diagnostics and contract violations. |
| API contracts | Optional OpenAPI import; accepting requests with warnings for violations by default; strict mode optional. |
| Deployment | Standalone Rust executable and Docker support; local, CI and shared environments; in-memory storage by default and optional local SQLite. |
| Version control | Required from v0.1: Git tracks implementation, tests, examples and documentation together; releases are version-tagged. |
| GUI | Management dashboard, visual scenario editor and workflow designer. |

### Boundaries

- The simulator provides the external behavior needed by a test. It is not expected to reproduce every feature or business rule of a real third-party application.
- Verification of internal integrator state and business outcomes belongs to the test harness or the tester. The simulator verifies ordered HTTP interactions against the retained evidence.
- The engine must remain domain-independent; ETRM entities and regulatory reporting rules belong in example configurations.
- Authentication scenarios may be composed from general endpoint, header and state capabilities. The [authentication template](examples/authentication.yaml) models these flows.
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
    G["Optional dashboard"] --> M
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

The management and simulation interfaces share a runtime but serve different purposes. All administrative operations used by the dashboard are available through the management API so that automation can use the same capabilities.

Schemas 2–4 implement the [management API](docs/management-api.md) and instance paths below. Schema 3 adds workflow controls. Schema 4 adds message inspection, controls and assertions. Schema 1 retains direct routes.

| Interface | Illustrative operation |
|---|---|
| Management | `POST /admin/v1/instances` — create an instance from a scenario definition. |
| Management | `GET /admin/v1/instances` — list instances. |
| Management | `GET /admin/v1/instances/{id}` — inspect an instance. |
| Management | `POST /admin/v1/instances/{id}/reset` — restore initial state. |
| Management | `DELETE /admin/v1/instances/{id}` — delete an instance. |
| Management | `GET /admin/v1/instances/{id}/snapshot` — inspect stored records, permitted events and history with `--dashboard`. |
| Management | `GET /admin/v1/instances/{id}/interactions` — inspect history. |
| Management | `POST /admin/v1/instances/{id}/verify` — check the observed HTTP sequence. |
| Management | `POST /admin/v1/instances/{id}/controls` — advance virtual time or trigger a configured event. |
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

- Prefer the matching route with the fewest variables. Reject equally specific overlapping routes per method. Evaluate rules in descending priority and use declaration order on ties.
- Provide configurable fallback behavior when no rule matches. By default an unhandled request should fail clearly and be recorded, rather than silently produce a successful response.
- Run an action sequence in a defined order. Record the matched rule and outcome.
- Validate configurations before creation. Invalid syntax, missing references and incompatible actions are errors. Detectable rule overlaps and conflicts are warnings; arbitrary expressions or scripts may make complete conflict detection impossible.
- Treat user-defined data as generic values, not built-in trade or reporting types.

The engine should expose a small set of typed actions and conditions, with an extension boundary. Complex expressions and scripts should be considered only after representative configurations show where the declarative model falls short.

### 5.3 Isolation, reset and concurrency

Every instance owns its data, counters, runtime settings, scheduled events and history. Common definitions and templates may be shared as immutable input.

Reset restores the original configured data, counters and controls. Pending events and webhook actions from the previous run must be canceled or prevented from mutating reset state. Deletion releases the instance's resources and prevents further dispatch.

In managed instances, reset increments the instance generation and preserves retained interactions across generations. Deletion drops the data and history. The [stateful runtime](docs/architecture.md#instance-and-transaction-boundaries) serializes commits per instance. Late requests cannot cross reset or deletion. [Shared mode](docs/shared.md) checks ownership for every simulated request.

Within an instance the commit lock defines execution order. Each request's writes, ID allocation and scheduled events commit together after successful response preparation. Requests in different instances do not share mutation locks. The [workflow runtime](docs/architecture.md#workflow-execution) orders due events by deadline and insertion sequence.

### 5.4 Time and failures

[Schema 3](docs/configuration.md#schema-3) uses per-instance virtual or real elapsed time. The reporting example supports these operations.

- Schedule named updates at positive millisecond delays.
- Match a normalized request by its ordinal on a route.
- Trigger a permitted update by record key through the management API.
- Check stored fields before selecting a rule or applying an update.
- Advance virtual time without waiting in real time.

Virtual time controls the simulator, not the integrator's own polling interval. The test environment must configure or otherwise control that separately if necessary.

Failure behaviors include HTTP errors, delayed responses, absent receipts, duplicates, malformed payloads where intentionally configured, and temporary outages. [Response faults](docs/configuration.md#response-faults) include bounded delays, deliberately invalid JSON and interrupted HTTP replies. Effects follow a successful commit. Network timing remains external.

### 5.5 Storage and observability

Use in-memory storage by default. The [workspace](docs/workspace.md) optionally commits instance snapshots and the scenario catalog to SQLite. Each instance pins its definition at launch. Recovery preserves pending work and resumes from the last committed clock value. Keep storage outside the decision core.

History should include a correlation identifier, timestamp, instance and reset generation, request metadata, selected rule, response or action result, and applicable warnings. Schema 3 records event outcomes and local HTTP or approved HTTPS webhook attempts in the same bounded history. Local history defaults to the latest 256 entries without raw bodies, query strings or headers. Set a count and optional age limit. Filter, clear or export retained interactions as JSON or CSV per instance. Shared mode adds per-account limits, fixed instance expiration and a separate bounded audit history.

### 5.6 Contract import and validation

[OpenAPI import](docs/openapi.md) accepts a bounded subset of 3.0.x and 3.1.x in local YAML or JSON. It creates a new, editable schema 2 document with an embedded contract and separate response rules derived from operations and examples. Keep custom behavior independent of contract updates. An explicit external contract can replace the snapshot for a run without changing either file.

Schemas 2 and 3 support optional request checks on configured routes. By default, violations enter interaction history as redacted warnings and simulated behavior continues. Strict mode returns 422 before selecting a rule or advancing request counters. Existing input limits and routing errors still apply. Enable advisory response validation per scenario and refresh the embedded contract into a new file without regenerating rules. Imported OpenAPI security definitions do not enforce authentication. Use [shared access](docs/shared.md) to protect the simulator.

### 5.7 Deployment and extensions

v1.0 offers [Windows and Linux x86-64 archives](README.md#download-a-binary), an [optional embedded dashboard](docs/management-api.md#dashboard-inspection) and a Linux container image for local and CI use. Both execute the same validated scenario. The Docker image includes static, stateful, timed and imported synthetic scenarios and accepts a read-only configuration mount. The image supports a writable named volume with a read-only root filesystem. The simulator targets local development, disposable CI runs and single-process shared environments.

For shared deployment, a separate [operator policy](docs/shared.md#account-policy) specifies accounts, roles, resource limits and permitted destinations. Configured mock authentication is different from protecting the management API itself.

Future protocol adapters use the common event/action engine. [Built-in Rust transformations](docs/transformations.md) and [typed scripts](docs/scripting.md) share the invocation model for [planned WebAssembly plugins](docs/roadmap.md#shared-transformation-contract). Operators approve implementations and capabilities. Scenarios pin versions and pass explicit inputs. The engine owns state, sequencing and effects. The core will not depend on proprietary ETRM interfaces.

## 6. Configuration design

YAML is the initial authoring format. See the [schema 1–3 reference](docs/configuration.md) and [schema 4 messaging](docs/messaging.md) for implemented behavior. The configuration is a versioned declarative document interpreted by the engine, with a typed structure rather than unrestricted program execution. A Rust implementation can later expose a schema for tooling and editors.

Proposed design conventions:

- `schema_version` identifies the configuration format independently of the server version.
- A scenario defines route patterns, ordered rules, responses, initial collections and named events.
- Matching supports literals and structured expressions over request and state context.
- Response and data templates may refer to request values, path variables and generated values.
- Actions have typed parameters; conditions and actions are validated before use.
- Runtime controls modify instance behavior through named, configured mechanisms rather than editing the source definition by default.
- The [designer](docs/designer.md) reads scenario files and templates, preserves uncompiled values and ordered lists, and exports revalidated JSON. It can save a catalog revision and launch an instance. It never replaces a running configuration. Unsupported fields are errors. Comments and layout are outside the data model.

The [runnable reporting workflow](examples/reporting-workflow.yaml) replaces the original illustrative draft. It shows the supported schema 3 syntax with ordered actions, keyed events, field guards, batch reads and individual polling. The [walkthrough](README.md#try-a-reporting-workflow) demonstrates independent accepted, rejected and held receipts. Use the [OpenAPI walkthrough](README.md#try-openapi-validation) to add a request contract without editing the workflow. Provider authentication remains outside this example.

## 7. Incremental release plan

### Released milestones

The current release is [v1.5.0](docs/releases/v1.5.0.md). The Cargo package is `business-integration-simulator` and the executable is `bis`. The [Docker build](README.md#docker) and [reporting workflow](README.md#try-a-reporting-workflow) are available today.

| Version | Deliverable | Acceptance criteria |
|---|---|---|
| v0.1 | Standalone and Docker delivery of a stateless REST engine with validated YAML, method, path, header, query and JSON body matching, priority, fallback and static responses. | Multiple routes and rules use an ordered `actions` list with exactly one `respond` action. Matching and precedence are predictable. Invalid configuration fails with useful diagnostics. Unmatched calls produce the documented fallback. The reporting example runs locally with `bis` and Docker. The non-root image accepts a mounted scenario and rejects an invalid file before serving. |
| v0.2 | Stateful runtime and management API: isolated instances, data, dynamic responses, lifecycle, history. | Two instances of the same scenario use different URL prefixes and independent state. Create/reset/delete works through the API. Stored records can be retrieved; reset restores initial values; interactions identify the matched rule. |
| v0.3 | Workflow engine: schedules, webhooks, counters, state conditions, manual controls, clock abstraction and virtual-time control. | The synthetic reporting example demonstrates accepted, rejected and pending receipts independently across multiple reports; batched or individual polling is possible; configured webhooks and runtime controls work; advancing virtual time releases scheduled events; a reset cannot execute an earlier generation's pending actions. |
| v0.4 | OpenAPI import and validation. | An OpenAPI specification produces a documented, editable scaffold; custom behaviors can be added; validation violations generate history warnings without blocking by default; optional strict validation is demonstrated. |
| v0.5 | Management dashboard, precompiled binaries and Docker registry publication | A tester can start the simulator from a downloaded binary or published image without compiling Rust. Through the management API, the dashboard can create, inspect, reset and delete instances, display state, history and contract warnings, advance virtual time and trigger permitted events. The headless API remains usable. |
| v0.6 | Visual scenario editor, workflow designer and reusable templates | A tester can start from a template or file, edit endpoints, rules and scheduled events, validate and export the result, then run it with `bis`. Supported behavior survives the round trip. The editor flags unsupported fields and prevents silent data loss. |
| v0.7 | Optional persistence, scenario catalog, history export and configurable retention | One process can host multiple scenario definitions. A tester can select one per instance, restore persisted state after restart and export retained, redacted interactions for one instance. In-memory runs remain available. |
| v0.8 | Advanced matching, failure simulation, broader OpenAPI support and interaction assertions | A tester can match multiple path parameters, reproduce delayed responses and transport failures, check responses against an imported contract and assert the sequence of submissions and polls. Mismatches identify the failed expectation. |
| v0.9 | Authentication, authorization, shared deployment and advanced webhooks | Shared deployments restrict management and instance access and enforce resource limits. A tester can simulate authentication flows independently of administrator access. Approved HTTPS destinations support bounded retries that respect reset and deletion. |
| v1.0 | Stable public contracts, hardening, performance verification and release automation | Publish compatibility and migration guidance for configuration, CLI and management APIs. Verify the reporting workload against documented performance and resource budgets. Automate packaging, verification and authorized publication from the tested revision. |
| v1.1 | Embedded AMQP 0-9-1 with progressive native client compatibility | [Submit through HTTP or AMQP](docs/messaging.md), consume correlated receipts through competing consumers or independent queues and recover unsettled work. |
| v1.2 | [Data-driven business rules](docs/business-rules.md) | Compare equivalent results over HTTP and AMQP. Use exact decimal strings, conditional output and bounded ordered searches. Discard staged effects on evaluation failure. |
| v1.3 | [Built-in transformations](docs/transformations.md) | Validate exact approvals and typed calls. Replay both versions after restart. Discard effects on failure. |
| v1.4 | [Sandboxed scripts](docs/scripting.md) | Test client rules without rebuilding BIS. Pin exact source, enforce typed inputs and bounded execution, and replay fee schedules after recovery. |
| v1.5 | [Portable projects](docs/projects.md) | Validate, transfer and replay a complete project offline using locked resources. Keep operator policy and secrets outside the archive. |

The [engineering roadmap](docs/engineering.md) tracks developer tooling separately. ENG-01.1 adds local verification commands. ENG-01.2 indexes feature ownership, dependencies and invariants for bounded navigation and conservative development checks. Neither changes the product version, protocol scope or release approvals.

### Planned milestones

The agreed sequence prioritizes authoring and portable replay before additional protocols and independently compiled plugins. Detailed design remains open for each milestone. The [expanded roadmap](docs/roadmap.md) records reporting examples, trade-offs, candidate improvements and acceptance checks. Resolve the [open decisions](#9-decisions-still-open) as each milestone starts. The [engineering strategy](ENGINEERING_STRATEGY.md#8-progressive-rollout-and-release-checks) defines how to verify each increment.

| Target | Deliverable | Acceptance criteria |
|---|---|---|
| v1.6 | Additional protocols | Exercise one new protocol against the same report state and clock as HTTP. Verify equivalent outcomes and protocol-specific errors. |
| v1.7 | WebAssembly plugins | Install and run an independently compiled, approved plugin with the shared contract. Verify the same behavior on Windows, Linux and Docker. |
| v1.8+ | Distributed deployment, conditional on measured need | Demonstrate exclusive instance ownership and recovery through a node failure without allowing stale writes or duplicate scheduled transitions. |
| v2.0 | Platform maturity and compatibility, long-term proposal | Review public contracts and rehearse migration and rollback of representative 1.x projects. |

### Independent AI integration roadmap

[BIS Agent Skills](https://github.com/PokeThatWizard/bis-agent-skills) owns the [AI integration roadmap](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/docs/roadmap.md) and user-facing authoring methodology. Its goal is to let a user supply a business case and an OpenAPI document and receive a working, tested simulation without having to learn BIS configuration syntax. With authorized access to an application under test, an agent could also orchestrate integration tests and report deviations. The AI and product roadmaps have separate priorities, schedules and acceptance criteria. Neither gates the other.

**Design principle.** Every AI-generated simulation must be understandable, executable, version-controlled and reproducible without the agent that created it. Preserve the scenario, synthetic inputs, expected outcomes and replay instructions together. The simulator, deterministic core and regression runs must remain independent of AI services and agent runtimes. Apply the [engineering requirements for agent-authored scenarios](ENGINEERING_STRATEGY.md#agent-authored-scenarios).

The [AI-01 feasibility study](docs/ai-01.md) established a direct HTTP baseline for known scenarios. [AI-01.1](docs/ai-01-1.md) assessed authoring from unseen inputs using the existing CLI and HTTP APIs in the [Meadow Print trial](https://github.com/PokeThatWizard/business-integration-simulator/blob/a27507ccefbb1be6238b02218857a92119a60997/experiments/ai-01-1/README.md). The trial leaves the comparative value of Model Context Protocol (MCP) tools and external Code Mode open.

Before implementing either capability, the project owner and Codex must review the design, scope, trust model and evidence of benefit. Implementation requires separate owner authorization. Review any proposed change to the simulator core independently through the product roadmap.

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
| `docs/roadmap.md` | Proposed milestone details, reporting examples, trade-offs and acceptance checks. |
| `docs/ai-roadmap.md` | Link to the authoritative BIS Agent Skills roadmap and historical feasibility studies. |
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

The owner established the [GitHub repository](https://github.com/PokeThatWizard/business-integration-simulator) with an [MIT license](LICENSE). The [release procedure](docs/contributing.md#release-procedure) requires review and explicit authorization before automated publication.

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

| Target | Decisions to resolve |
|---|---|
| v1.6 | First additional protocol and the minimum behavior a real client needs. |
| v1.7 | WebAssembly runtime, host interface, permissions, installation and upgrade policy. |
| v1.8+ | Evidence for multiple nodes, ownership, failure recovery and acceptable downtime or data loss. |
| v2.0 | Changes that require a major version, supported migration paths and rollback criteria. |

## 10. Next step

Retain the [portable replay checks](docs/v1.5-design.md#acceptance) and earlier regressions. Select [one additional protocol](docs/roadmap.md#v16-additional-protocols) for v1.6 based on client requirements. Verify shared report state, ordering, authorization and protocol errors.
