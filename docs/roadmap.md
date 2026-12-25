# Roadmap from v1.0 onward

**Released through [v1.2.0](releases/v1.2.0.md).** The next milestone is v1.3. The [project specification](../PROJECT_SPEC.md#planned-milestones) defines the planned scope and the [engineering strategy](../ENGINEERING_STRATEGY.md#8-progressive-rollout-and-release-checks) defines how to verify it.

**Why this order?** We want an engineer or agent to turn a business case and an OpenAPI document into a simulation another tester can run independently. Built-in transformations cover reusable operations. Scripts add client-specific rules. Packaging brings the scenario, dependencies and tests together before we expand protocol support and add compiled plugins. Runtime choices, syntax and release dates remain open.

| Target | Question a tester should be able to answer |
| --- | --- |
| [v1.0](#v10-stable-release) | Can I upgrade the simulator and trust my existing tests? |
| [v1.1](#v11-asynchronous-messaging) | Does my consumer handle a missing, repeated or late receipt? |
| [v1.2](#v12-data-driven-business-rules) | Can I calculate the expected outcome from the submitted data? |
| [v1.3](#v13-extension-architecture-and-built-in-transformations) | Can I reuse a versioned Rust transformation across scenarios? |
| [v1.4](#v14-sandboxed-user-authored-scripting) | Can I add a client-specific rule without rebuilding BIS? |
| [v1.5](#v15-simulation-packaging-and-portability) | Can another tester reproduce my project offline on a clean machine? |
| [v1.6](#v16-additional-protocols) | Can a second client use its native protocol against the same simulation? |
| [v1.7](#v17-webassembly-plugins) | Can I install an independently compiled validator and replay it across platforms? |
| [v1.8+](#v18-distributed-deployment) | Does measured demand justify recovery across processes or machines? |
| [v2.0](#v20-platform-maturity-and-compatibility) | Can I migrate a complete 1.x simulation and verify the outcome? |

[BIS Agent Skills](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/docs/roadmap.md) tracks scenario authoring and optional MCP and Code Mode experiments independently. The [original studies](ai-roadmap.md#historical-studies-in-bis) remain in BIS. Neither roadmap gates the other. The same discovery, testing and packaging workflows should serve people and agents. Every project must remain runnable without the authoring agent.

## One workflow across releases

Start with the existing [regulatory reporting example](../examples/reporting-workflow.yaml). Within one instance, submit a normal report and a second with `?outcome=reject`. Save both references. Poll each report and the batch endpoint at the following virtual times.

| Elapsed time | Normal report | Rejected report |
| --- | --- | --- |
| 0 ms | Both receipts pending | Both receipts pending |
| 5,000 ms | Technical accepted, validation pending | Technical accepted, validation pending |
| 15,000 ms | Both accepted | Technical accepted, validation rejected |

Check the individual rejection response for `correction_required`. For an isolation check, start two fresh instances with the same submissions. Advance both clocks to 14,999 ms. Reset the first instance, advance its new clock by 15,000 ms and verify that its batch is empty. Advance the second by 1 ms and check both final results above. Keep the data synthetic and the business rules in the example.

Use this sequence to compare later features. When a new transport changes how a receipt arrives, the same ordered inputs and virtual clock should still produce the same committed report state. Record external acknowledgements and faults explicitly. Network arrival times may differ.

## v1.0 Stable release

The [stable contracts](compatibility.md) cover schemas 1-3, CLI, HTTP APIs, SQLite upgrades and the Rust interface. The [acceptance plan](v1.0-design.md) connects recovery and shutdown checks to the [reporting workload](performance.md) and [verified publication](contributing.md#distribution-checks).

The six high-priority improvements are included. The [first run](getting-started.md) covers offline validation and a complete reporting example. The [operations guide](operations.md) covers backup and restore, JSON logs, Prometheus metrics and deployment checks.

### Remaining candidates

The [v1.5 packaging plan](#v15-simulation-packaging-and-portability) now covers project portability. The remaining improvement has no scheduled release.

| Priority | Candidate | Smallest useful result |
| --- | --- | --- |
| Medium | Dashboard usability | Trace one submission through its receipts, retries and verification result with clear empty, error and read-only states. |

## v1.1 Asynchronous messaging

**Delivered.** The [embedded broker](messaging.md) matched the RabbitMQ reference trace with Python and .NET clients. See the [reporting example](../examples/reporting-messaging.yaml).

**Agreed direction.** Embed an optional AMQP 0-9-1 broker in BIS. An existing client using the tested subset should need only connection settings changed. Support both inbound submissions and outbound receipts. Keep HTTP-only runs unchanged. Expand compatibility as real client tests demonstrate a need. See the [design and staged acceptance plan](v1.1-design.md).

**Reporting case.** Submit through HTTP or AMQP. Two reporting workers compete for one queue. An audit queue receives its own copy. A reporting worker acknowledges the technical receipt. The auditor disconnects before acknowledging. Only the audit copy should be redelivered. Both queues still receive the validation result.

**Acceptance checks.** Exercise lost acknowledgements, explicit rejection, delayed or missing receipts, retry exhaustion and a full queue. Check that the same reference in two instances cannot cross subscriptions. Reset during retry and verify that the old delivery cannot update the new generation. Use a controlled transport for replay and a real client for protocol compatibility.

**Tester experience.** Combine configured topology with bounded client declarations and management operations. Inspect individual deliveries and inject faults from the API or dashboard. Keep memory as the default and require SQLite for durable declarations. The [agreed policies](v1.1-design.md#agreed-policies) cover client coverage, retry limits, full queues, recovery and local access.

## v1.2 Data-driven business rules

**Implemented.** [Schema 5](business-rules.md) supports structured YAML expressions, typed comparisons, exact decimal calculations, conditional output, transformations and bounded record searches. See the [design and acceptance plan](v1.2-design.md).

**Reporting case.** A report declares two parties but contains one party record. A configured comparison rejects validation and reports a synthetic reason. Correcting the record and resubmitting produces acceptance. A literal equality check alone would miss other possible party counts.

**Acceptance checks.** Compare equivalent HTTP and AMQP submissions. Test decimal precision, conflicting matches, missing fields, explicit nulls and budget exhaustion. A failed evaluation must discard staged records, generated IDs, jobs and outgoing copies. A configured rejection commits normally.

**Deferred.** A later textual expression syntax should reuse the typed evaluator. User-authored scripts have a separate execution model planned for v1.4.

## Shared transformation contract

A transformation maps explicit inputs to a typed result. Start with [schema 5 expressions](business-rules.md) for ordinary rules. Use a built-in Rust transformation for a common operation, a script for client-specific logic that changes frequently, or a compiled WebAssembly plugin for an independently distributed implementation. All three should use one invocation model. Build each execution method in its own milestone.

- Scenario authors select a transformation by name and version. Operators decide which implementations and capabilities are available. Validate compatibility before starting a simulation.
- Give each call only its declared inputs, including any clock value or record fields selected by the scenario. Bound execution and memory. Prevent direct state changes, access to other instances, unrestricted I/O, host time and randomness.
- Pin the implementation used by each instance and preserve it across restart. The same inputs and version must yield the same result. A configured rejection can commit. Invalid output, execution failure or budget exhaustion must discard staged business effects.

## v1.3 Extension architecture and built-in transformations

**Next milestone.** Introduce typed contracts, a discoverable registry of operator-approved Rust transformations bundled with BIS, version resolution and integration with the expression evaluator. Show available transformations, argument types and versions in the designer. Document how to use them.

**Reporting case.** Two scenarios parse the synthetic fixed-width reference `BG2026122500012345` into country `BG`, date `2026-12-25` and sequence `12345`. A third scenario adopts a newer conversion while the first two continue to use their pinned version.

**Acceptance checks.** Reject missing or incompatible implementations before launch. Replay both versions after restart. Inject malformed output and failure after a staged write. Verify rollback and isolation across instances.

**Decision before implementation.** Compare the conversion with a reusable template or expression. Select a small initial set of operations that fill demonstrated gaps. Candidates include identifier validation, fixed-width parsing, date and business-day calculations, financial conversions with configured rates, text and encoding conversions and collection aggregation. Define the version lifecycle and approval rules. Keep script and plugin execution for their own milestones.

## v1.4 Sandboxed user-authored scripting

**Goal.** Let an integration engineer or an authoring agent add client-specific logic without recompiling BIS. Register external script files through the shared contract. Validate scripts and their typed interfaces before startup. Support standalone tests, source locations in diagnostics and script references in the designer.

**Reporting case.** A client adds a fee schedule with exceptions for certain currencies and submission dates. Change the script and its fixtures while the same BIS executable continues to run the earlier version for existing instances.

**Acceptance checks.** Compare amounts and rejection reasons against independent expected results over HTTP and AMQP. Replay after restart. Reject forbidden access, incompatible results and excessive work or memory use. A failed script must leave no partial writes or receipts.

**Decision before implementation.** Compare language runtimes using the reporting case. Rhai is an initial candidate. Assess decimal behavior, resource enforcement, supported context, version pinning, error reporting and portability before selecting a language.

## v1.5 Simulation packaging and portability

**Goal.** Move a complete project between machines. Add a manifest, locked dependencies, integrity checks, offline project validation and portable archives. Include scenarios, OpenAPI contracts, scripts, synthetic fixtures, verification plans and replay instructions. Support dashboard import and export. Keep credentials and operator approvals local.

**Reporting case.** An engineer or agent prepares the reporting simulation on Windows. A second tester imports it on Linux and reproduces the same submissions, fees and receipts offline. Existing single-file scenarios remain usable.

**Acceptance checks.** Round-trip through the designer and catalog. Verify pinned resources and compare the results on clean hosts. Reject missing, altered or incompatible dependencies and paths outside the project before running any code. Importing a project must never grant it permissions.

**Decision before implementation.** Define the project and lock formats, resource layout, compatibility rules and offline workflow. Candidate commands include `bis init`, `bis validate`, `bis test`, `bis run` and `bis package`. These names are illustrative. Reserve room for future plugin dependencies without requiring a plugin runtime.

## v1.6 Additional protocols

**Proposed first step.** Select one additional protocol based on the client to be tested. SOAP/XML is the leading candidate for legacy reporting clients. Other candidates include WebSockets, gRPC, SFTP, file-based CSV or fixed-width batches and Kafka. Choose one based on a real integration need.

**Reporting case.** A legacy client submits a report through a SOAP operation. An HTTP client polls the returned reference in the same instance. Both see the same technical and validation decisions. The adapter owns envelope parsing and fault formatting. The instance owns the report and its clock.

**Acceptance checks.** Compare equivalent submissions in fresh instances. Reject malformed or oversized envelopes before mutation. If two mappings claim the same operation with equal precedence, reject the definition before serving traffic. Verify that requests cannot bypass shared authorization and that the client receives an appropriate protocol error.

**Decision before implementation.** A different transport justifies an adapter when a client relies on its framing, dispatch or failure semantics. For a payload variation alone, first evaluate a smaller format conversion. Keep optional dependencies out of unrelated workflows.

## v1.7 WebAssembly plugins

**Goal.** Run independently compiled extensions through the same typed contract. Add a WebAssembly runtime, versioned host interface, plugin manifests, local installation, permission checks, execution and memory limits, a developer SDK and a reference plugin. Include pinned plugin dependencies in portable projects.

**Reporting case.** A team distributes a proprietary trade validator separately from BIS. A tester installs an approved version and replays its synthetic acceptance and rejection fixtures on Windows, Linux and Docker.

**Acceptance checks.** Compare results across platforms and after restart. Reject incompatible host interfaces, changed modules and disallowed capabilities before launch. Exercise runtime traps, invalid output and exhausted budgets. Verify transaction rollback, isolation and continued replay of the previous version.

**Decision before implementation.** Select the runtime, interface and supported toolchains. Specify how to identify, approve, install and upgrade individual modules. Demonstrate a case that benefits from compiled distribution.

## v1.8+ Distributed deployment

**Conditional proposal.** First measure whether independent simulator processes per CI worker or a larger single process meet the need. Multiple nodes add coordination and recovery costs. Proceed when measured capacity or availability requirements justify them.

**Possible scope.** Evaluate shared catalogs, coordinated workflows, failover, horizontal scaling, centralized management and observability only where measurements justify them.

**Reporting case.** The owner of an instance stops after technical acceptance and before validation. A replacement restores the committed state, clock and pending receipt. The original owner reconnects late. Its stale writes must fail and it must be unable to initiate new deliveries.

**Acceptance checks.** Simulate a network partition, delayed ownership change, process restart and reset during recovery. Verify a single authorized writer, stable instance identity and one committed validation transition. Distinguish that transition from an external delivery that may already have reached a receiver. Check access grants, expiry and quotas across the handover.

**Decision before implementation.** Agree on acceptable downtime, data loss, storage and coordination requirements. Define how to reject stale owners and how to behave when ownership is uncertain. Preserve the standalone deployment path.

## v2.0 Platform maturity and compatibility

**Long-term proposal.** Review the public contracts together once the extension, project and protocol workflows have matured. Identify any changes that genuinely require a major version and provide migration guidance, compatibility checks and a rollback path. Distributed deployment is conditional and does not gate this review.

**Reporting case and acceptance checks.** Upgrade a representative 1.x project on a copy, including pinned transformations and saved state. Compare records, receipts, failures and verification results before and after the upgrade. Document intentional changes and rehearse recovery with the original project and database.

## Revisiting the plan

At the start of each milestone, choose a client workflow, identify the smallest useful change and write the observable contract, failure cases and reproducible checks in its design document. Update the [open decisions](../PROJECT_SPEC.md#9-decisions-still-open) and link the design here. Move a proposal earlier, narrow it or defer it when the evidence changes. Mark it released only after the [release gate](../PROJECT_SPEC.md#release-gate) passes.
