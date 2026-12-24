# Roadmap from v1.0 onward

[v0.9.0](releases/v0.9.0.md) is the released baseline. **v1.0 is planned. The subsequent versions are proposals.** The [project specification](../PROJECT_SPEC.md#planned-milestones) owns scope and the [engineering strategy](../ENGINEERING_STRATEGY.md#8-progressive-rollout-and-release-checks) owns verification. This document records why each proposal might be useful and how we could decide whether to ship it.

| Target | Question a tester should be able to answer |
| --- | --- |
| [v1.0](#v10-stable-release) | Can I upgrade the simulator and trust my existing tests? |
| [v1.1](#v11-asynchronous-messaging) | Does my consumer handle a missing, repeated or late receipt? |
| [v1.2](#v12-expressions-and-bounded-scripting) | Can I calculate the expected outcome from the submitted data? |
| [v1.3](#v13-custom-extensions-and-plugins) | Can my team reuse a specialized transformation across scenarios? |
| [v1.4](#v14-additional-protocols) | Can a second client use its native protocol against the same simulation? |
| [v1.5+](#v15-distributed-deployment) | Can a test survive the loss of the process that owns its instance? |

The [AI integration roadmap](ai-roadmap.md) tracks optional MCP and Code Mode experiments independently. No product milestone depends on an AI stage.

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

The planned release has four goals. Agree on the compatibility policy and measurement method first so the release review can use concrete evidence.

| Goal | Proposed work | Evidence for release |
| --- | --- | --- |
| Stable public contracts | Define supported configuration versions, CLI flags and exit codes, management routes, error codes, deprecation rules and migration steps. Explicitly decide how to support existing SQLite workspaces and Rust callers. | Replay fixtures for schemas 1–3, CLI invocations and management clients. Demonstrate an upgrade on a copy of a v0.9 workspace or document and test the required migration. |
| Hardening | Exercise graceful shutdown, interrupted commits, corrupt input, storage exhaustion, concurrent reset and deletion, shared access and webhook cancellation. Review diagnostics and the [TLS provider decision](architecture.md#shared-access-and-callbacks). | A failed submission leaves no partial record, allocated ID or pending event. An interrupted run recovers the last committed state or reports an actionable startup error. |
| Performance verification | Measure submissions and individual and batch polls in memory and with SQLite. Vary concurrent clients and instances. Measure scheduling and webhook delivery separately. | Publish hardware, build profile, fixture sizes, run duration, throughput, p50/p95/p99 latency, peak memory and storage growth. Set budgets from repeatable baselines and verify correctness under load. |
| Release automation | Connect existing packaging and container checks to an authorized release from one reviewed revision. Verify archive revisions, checksums and image labels. | Rehearse a successful release and three blocked attempts. A failed check, changed commit or missing approval must each prevent public publication. |

### Improvements to consider for v1.0

These are candidates for the scope review. Prioritize work that closes a demonstrated release risk. Record any remaining items here when the scope is agreed.

| Priority | Candidate | Smallest useful result |
| --- | --- | --- |
| High | Backup and restore | Restore a consistent SQLite backup into a fresh location. Verify pinned scenario revisions, pending receipts, access grants and history. Preserve the original on failure. |
| High | Structured JSON logs | Correlate a submission, scheduled event and failed callback without logging credentials or payloads. |
| High | Prometheus-compatible metrics | Expose bounded counts for requests, failures, active instances, queue depth and retries. Keep report IDs, user names and raw URLs out of metric labels. Decide who may read metrics. |
| High | Offline configuration validation | Validate a scenario before deployment with the same checks as startup, meaningful exit codes and no listener, workspace writes or callbacks. |
| High | Getting-started guide | Take a new user from a download or Docker image to a submitted report, a delayed receipt and a passing verification plan. |
| High | Security and deployment checklist | Walk through TLS ingress, account rotation, quotas, storage permissions, backups and approved receiver configuration. |
| Medium | Scenario portability | Round-trip a scenario through the designer and catalog. Identify external dependencies and incompatible fields before import. |
| Medium | Dashboard usability | Trace one submission through its receipts, retries and verification result with clear empty, error and read-only states. |

## v1.1 Asynchronous messaging

**Proposed first step.** Choose one protocol from a real client requirement. Start with HTTP submission and receipt delivery through a queue. Add inbound message submission only if the reference client needs it. Keep the existing HTTP-only workflow runnable without a broker.

**Reporting case.** A consumer processes the technical receipt but loses its acknowledgement. Redeliver that same receipt with a stable identity and a distinct attempt count. Then deliver the validation receipt. The tester can distinguish a repeated delivery from a second business event.

**Acceptance checks.** Exercise lost acknowledgements, explicit rejection, delayed or missing receipts, retry exhaustion and a full queue. Check that the same reference in two instances cannot cross subscriptions. Reset during retry and verify that the old delivery cannot update the new generation. Use a controlled transport for replay and a real client for protocol compatibility.

**Decision before implementation.** Choose the delivery guarantee, ordering scope, acknowledgement deadline, retention and behavior after restart. A bounded in-memory queue is simpler, but loses pending deliveries on process exit. Require durable delivery only if the chosen test needs it.

## v1.2 Expressions and bounded scripting

**Proposed first step.** Collect rules that are awkward to express today. Start with typed comparisons, field references and small transformations. Consider a script runtime only after demonstrating a remaining gap.

**Reporting case.** A report declares two parties but contains one party record. A configured comparison rejects validation and reports a synthetic reason. Correcting the record and resubmitting produces acceptance. A literal equality check alone would miss other possible party counts.

**Acceptance checks.** Define missing-field, null, type and overflow behavior. Reject excessive nesting and cap evaluation work and output size. An evaluation failure after a staged write must roll back records, generated IDs and scheduled receipts. Replay identical inputs and check identical decisions. Keep time and external I/O under engine control.

**Decision before implementation.** If one new typed condition handles the real cases, ship that smaller change. Any general scripting proposal must explain how it bounds execution and preserves replay.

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
