# Roadmap from v1.0 onward

[v1.0.0](releases/v1.0.0.md) is the stable baseline. v1.1 is in progress and v1.2 has an agreed direction. Later milestones remain proposals. The [project specification](../PROJECT_SPEC.md#planned-milestones) owns scope and the [engineering strategy](../ENGINEERING_STRATEGY.md#8-progressive-rollout-and-release-checks) owns verification.

| Target | Question a tester should be able to answer |
| --- | --- |
| [v1.0](#v10-stable-release) | Can I upgrade the simulator and trust my existing tests? |
| [v1.1](#v11-asynchronous-messaging) | Does my consumer handle a missing, repeated or late receipt? |
| [v1.2](#v12-data-driven-business-rules) | Can I calculate the expected outcome from the submitted data? |
| [v1.3](#v13-custom-extensions-and-plugins) | Can my team reuse a specialized transformation across scenarios? |
| [v1.4](#v14-additional-protocols) | Can a second client use its native protocol against the same simulation? |
| [v1.5+](#v15-distributed-deployment) | Can a test survive the loss of the process that owns its instance? |

[BIS Agent Skills](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/docs/roadmap.md) tracks scenario authoring and optional MCP and Code Mode experiments independently. The [original studies](ai-roadmap.md#historical-studies-in-bis) remain in BIS. No product milestone depends on an AI stage.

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

These improvements have no scheduled release.

| Priority | Candidate | Smallest useful result |
| --- | --- | --- |
| Medium | Scenario portability | Round-trip a scenario through the designer and catalog. Identify external dependencies and incompatible fields before import. |
| Medium | Dashboard usability | Trace one submission through its receipts, retries and verification result with clear empty, error and read-only states. |

## v1.1 Asynchronous messaging

**Progress.** The [isolated Rust listener](../experiments/amqp/README.md) matched the RabbitMQ reference trace with Python and .NET clients. Instance-owned queues and workflow integration are still pending.

**Agreed direction.** Embed an optional AMQP 0-9-1 broker in BIS. An existing client using the tested subset should need only connection settings changed. Support both inbound submissions and outbound receipts. Keep HTTP-only runs unchanged. Expand compatibility as real client tests demonstrate a need. See the [design and staged acceptance plan](v1.1-design.md).

**Reporting case.** Submit through HTTP or AMQP. Two reporting workers compete for one queue. An audit queue receives its own copy. A reporting worker acknowledges the technical receipt. The auditor disconnects before acknowledging. Only the audit copy should be redelivered. Both queues still receive the validation result.

**Acceptance checks.** Exercise lost acknowledgements, explicit rejection, delayed or missing receipts, retry exhaustion and a full queue. Check that the same reference in two instances cannot cross subscriptions. Reset during retry and verify that the old delivery cannot update the new generation. Use a controlled transport for replay and a real client for protocol compatibility.

**Tester experience.** Combine configured topology with bounded client declarations and management operations. Inspect individual deliveries and inject faults from the API or dashboard. Keep memory as the default and require SQLite for durable declarations. The [agreed policies](v1.1-design.md#agreed-policies) cover client coverage, retry limits, full queues, recovery and local access.

## v1.2 Data-driven business rules

**Agreed direction.** Start with structured YAML expressions. Introduce comparisons, calculations, transformations and conditional output across HTTP, messaging, workflows and verification. Include exact decimal arithmetic and bounded, deterministically ordered record searches. See the [design and acceptance plan](v1.2-design.md).

**Reporting case.** A report declares two parties but contains one party record. A configured comparison rejects validation and reports a synthetic reason. Correcting the record and resubmitting produces acceptance. A literal equality check alone would miss other possible party counts.

**Acceptance checks.** Compare equivalent HTTP and AMQP submissions. Test decimal precision, conflicting matches, missing fields, explicit nulls and budget exhaustion. A failed evaluation must discard staged records, generated IDs, jobs and outgoing copies. A configured rejection commits normally.

**Deferred.** A later textual expression syntax should reuse the typed evaluator. Revisit custom scripting alongside v1.3 only if a concrete need remains.

## v1.3 Custom extensions and plugins

**Proposed first step.** Use a versioned transformation with explicit input and output types. Begin with an operator-approved implementation bundled with the executable. Consider loading external code only after establishing isolation, upgrade and failure behavior.

**Reporting case.** Two scenarios need the same specialized conversion from a synthetic fixed-width trade reference to a canonical value. An existing instance must continue to use its pinned conversion when another scenario adopts a newer version.

**Acceptance checks.** Reject missing or incompatible implementations before launch. Reproduce the same result with the pinned version after restart. Inject invalid output, failure and resource exhaustion. Verify that no partial state commits and that one instance cannot read another's data.

**Decision before implementation.** Prefer a reusable template or expression if it can represent the conversion. Otherwise define the trust model, capability limits and version lifecycle before committing to a plugin interface. Keep scenario authors separate from the operators who approve code.

## v1.4 Additional protocols

**Proposed first step.** Select one additional protocol based on the client to be tested. SOAP/XML is a candidate for legacy reporting clients. Other candidates include gRPC and file-based batch exchange. Each needs its own concrete use case.

**Reporting case.** A legacy client submits a report through a SOAP operation. An HTTP client polls the returned reference in the same instance. Both see the same technical and validation decisions. The adapter owns envelope parsing and fault formatting. The instance owns the report and its clock.

**Acceptance checks.** Compare equivalent submissions in fresh instances. Reject malformed or oversized envelopes before mutation. If two mappings claim the same operation with equal precedence, reject the definition before serving traffic. Verify that requests cannot bypass shared authorization and that the client receives an appropriate protocol error.

**Decision before implementation.** A different transport justifies an adapter when a client relies on its framing, dispatch or failure semantics. For a payload variation alone, first evaluate a smaller format conversion. Keep optional dependencies out of unrelated workflows.

## v1.5+ Distributed deployment

**Conditional proposal.** First measure whether independent simulator processes per CI worker or a larger single process meet the need. Multiple nodes add coordination and recovery costs. Proceed when measured capacity or availability requirements justify them.

**Reporting case.** The owner of an instance stops after technical acceptance and before validation. A replacement restores the committed state, clock and pending receipt. The original owner reconnects late. Its stale writes must fail and it must be unable to initiate new deliveries.

**Acceptance checks.** Simulate a network partition, delayed ownership change, process restart and reset during recovery. Verify a single authorized writer, stable instance identity and one committed validation transition. Distinguish that transition from an external delivery that may already have reached a receiver. Check access grants, expiry and quotas across the handover.

**Decision before implementation.** Agree on acceptable downtime, data loss, storage and coordination requirements. Define how to reject stale owners and how to behave when ownership is uncertain. Preserve the standalone deployment path.

## Revisiting the plan

At the start of each milestone, choose a client workflow, identify the smallest useful change and write the observable contract, failure cases and reproducible checks in its design document. Update the [open decisions](../PROJECT_SPEC.md#9-decisions-still-open) and link the design here. Move a proposal earlier, narrow it or defer it when the evidence changes. Mark it released only after the [release gate](../PROJECT_SPEC.md#release-gate) passes.
