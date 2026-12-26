# Engineering Strategy

**Status:** Agreed engineering direction; implementation details evolve with each release.

This document describes a Rust-adapted approach to reliable software development, inspired by [TigerStyle](https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/TIGER_STYLE.md) and TigerBeetle's [deterministic simulation testing](https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/internals/vopr.md). It is designed for Business Integration Simulator, but its principles can also be applied to workflow engines, job schedulers, integration services and other stateful applications.

## 1. Engineering philosophy

Build systems that are straightforward to reason about, verify and extend. The order of priorities is:

1. **Correctness and safety.** The system must preserve its defined behavior, including when inputs, timing or dependencies fail.
2. **Predictability and simplicity.** A developer should be able to explain how the system reaches a result and reproduce it.
3. **Efficiency.** Resource usage and performance matter, but optimization should preserve correctness and be justified by measurements.
4. **Developer experience.** Clear errors, useful documentation, focused abstractions and understandable code make the first three goals easier to sustain.

These are adapted principles, not a literal transcription of TigerStyle. For example, we will not impose static allocation of all memory at startup: the simulator needs dynamically created instances, configurations and records. Rust's ownership, type system and standard error-handling conventions should be used in ways appropriate to this application.

## 2. Design before implementation

For each substantial feature, document:

- The behavior and its observable contract.
- The state it owns, inputs it accepts and outputs it produces.
- The properties that must always hold (invariants).
- The expected failure behavior and relevant boundary cases.
- How behavior will be verified and reproduced.
- Known trade-offs, assumptions and unresolved questions.

Start with the smallest design that satisfies the current release and preserves useful architectural boundaries for later releases. Avoid abstractions without a concrete use case. Significant decisions and changes in behavior should be recorded with their rationale.

## 3. Rust implementation principles

| Principle | Application |
|---|---|
| Explicit types | Represent meaningful distinctions with structs and enums where practical, rather than loosely interpreted strings or flags. |
| Defined ownership | Make it clear which component owns mutable data and which operations may change it. |
| Explicit errors | Model expected failures with recoverable results and clear diagnostics. Malformed requests or invalid configuration must not cause a process panic. |
| Small, understandable functions | Separate distinct responsibilities and keep control flow comprehensible. Preserve cohesion rather than splitting solely to satisfy an arbitrary line limit. |
| Predictable state transitions | Centralize related mutations; avoid hidden changes through unrelated components. |
| Controlled side effects | Keep HTTP, time, external I/O and other effects at identifiable boundaries. |
| Bounded resources | Define appropriate limits for request size, history, concurrent instances and scheduled work as those capabilities are introduced. |
| Safe by default | Prefer safe Rust. Any necessary unsafe code needs a clear justification, documented assumptions and focused verification. |

Use assertions to express internal assumptions that should be guaranteed by correct code; use ordinary validation and error handling for failures that can reasonably occur at runtime. An assertion is evidence that a specific property was checked, not proof that the complete system is correct.

## 4. Deterministic core, controlled environment

Determinism means that a specific configuration, initial state, ordered input sequence and controlled dependency behavior produce reproducible outputs and state transitions.

Separate the decision-making core from environmental effects. The normal runtime and testing harness should exercise the same implementation of the decision-making logic.

```mermaid
flowchart TD
    H["HTTP runtime or test harness"] --> I["Normalized input events"]
    I --> E["Rule and workflow engine"]
    C["Clock and controlled identifiers"] --> E
    E --> S["Instance state"]
    E --> O["Result and requested effects"]
    O --> P["Runtime or test effect adapter"]
    P --> I
```

The diagram describes the target architecture. The initial stateless release does not need every adapter or a full scheduler.

Introduce controlled dependencies as they become relevant:

| Dependency | Production behavior | Deterministic test behavior |
|---|---|---|
| Time | System clock or configured simulation clock | Manually advanced clock with a known starting point |
| Generated identifiers and randomness | Defined runtime generation | Explicitly controlled sequence or seeded generator |
| HTTP and webhooks | Actual requests and outbound delivery | Controlled input events and recorded or simulated delivery results |
| Messaging | AMQP connections, channels and deliveries | Ordered publish, credit, acknowledgement, disconnect, clock and recovery inputs with recorded effects |
| Scheduling | Runtime execution of due actions | Defined event order, including ties at the same timestamp |
| Storage | Instance-owned runtime storage | Known starting contents and inspectable resulting state |

Use explicit ordering when it matters. For example, equal-priority rules have a documented tie-breaker, and simultaneous scheduled events need defined ordering or a documented set of allowed outcomes. Test isolation requires each instance to have its own state and any relevant controlled dependencies.

The simulator can control **its own** clock and effects. It cannot guarantee deterministic execution of another application or an uncontrolled network. A deterministic test harness should supply those inputs explicitly when testing the engine itself.

## 5. Invariants

Invariants are properties that must hold regardless of which valid sequence of operations leads to the current state. They turn architectural expectations into concrete review and testing targets.

| Simulator invariant | How to exercise it |
|---|---|
| A rule's precedence is deterministic. | Generate requests matching overlapping rules and verify priority and declaration-order behavior. |
| Missing or non-matching routes behave as documented. | Exercise unknown paths, methods and match conditions. |
| Instance state never leaks across instances. | Interleave writes, reads, resets and deletions between independent instances. |
| Reset restores the configured initial state. | Mutate data and counters, reset, then compare with a fresh instance. |
| Work scheduled before a reset cannot mutate the reset instance. | Reset immediately before and at the point where a scheduled event becomes due. |
| Deleted instances cannot continue executing actions or accept new simulation requests. | Delete during pending work and verify the defined cleanup behavior. |
| Clock and scheduling semantics are consistent. | Advance virtual time with multiple pending events and verify defined execution order and outcomes. |
| Invalid configuration is rejected before use. | Generate malformed and internally inconsistent configurations; verify actionable errors. |
| A contract warning alone does not override configured behavior in warning mode. | Exercise requests that violate the imported API contract but still match configured rules. |

Shared-mode checks must run before request normalization. Treat simulation as a write even on GET. A revoked reader must not regain access by stalling the body. Retry admission and completion must check the generation and wall-clock expiry. Never put simulator keys or receiver credentials in scenario data, audit records or interaction history.

These are progressively implemented invariants. Each becomes a release requirement when its capability becomes available. New features must define additional invariants and identify interactions with existing ones.

## 6. Layered verification

Keep new checks independently runnable without an agent. For local work, use the [engineering profiles](docs/engineering.md#daily-use). Keep successful output compact, detailed evidence local and failures reproducible. A retry or focused result covers only the work it ran. Missing prerequisites block dependent checks. Preserve full regression and release verification for the exact revision.

Use complementary tests rather than relying on any single testing technique.

| Layer | What it establishes |
|---|---|
| Unit tests | Focused behavior of parsing, rule evaluation, transformations and state operations. |
| Integration tests | The public HTTP and management interfaces behave correctly when real components are assembled. |
| Regression fixtures | Previously supported configurations and scenarios retain their documented behavior, unless an intentional change is documented. |
| Property-based tests | Generated inputs or operation sequences satisfy defined properties, including unusual combinations and boundaries. |
| Model-based tests | Where worthwhile, compare the engine against a simpler independent reference model of expected behavior. |
| Deterministic simulation tests | Run the real core through controlled event sequences, time changes and injected faults, checking invariants throughout execution. |

For each layer, include meaningful success and failure cases. Test the public contract and important state transitions rather than mirroring incidental implementation details.

Property-based and simulation testing are valuable for discovering interactions a fixed example may miss. They do not establish that all possible bugs have been eliminated. Clear designs, code review, ordinary regression tests and inspection of failures remain necessary.

### Agent-authored scenarios

Every AI-generated simulation must be understandable, executable, version-controlled and reproducible without the agent that created it. Apply these rules to generated scenarios and later edits.

1. **Trace each behavior to a requirement.** Use OpenAPI for the interface and the business case for state changes, timing and outcomes. Separate stated rules from assumptions. Surface conflicting or missing requirements that change a verdict. Do not silently invent a rule or discard an unsupported constraint.
2. **Keep decisions in BIS.** The agent translates requirements into declarative configuration and coordinates public interfaces. BIS validates the configuration and owns matching, state, ordering and time. Keep model calls and generated orchestration code outside the decision core.
3. **Check behavior independently.** Define expected results from the requirements before generating the scenario. Use a separate client to send requests and observe delivered results. Cross-check interactions with BIS evidence. A valid configuration alone cannot demonstrate business correctness.
4. **Preserve a portable test.** Version the reviewed scenario, synthetic fixtures, contract or reproducible reference, verification plans, requirement mapping, tool versions and exact replay commands together. Exclude secrets, private data, workspace-specific IDs and dependencies on chat history. Review generated scripts before execution.
5. **Prove replay from a clean checkout.** Start fresh instances, replay the ordered inputs and clock advances without an agent, MCP server or Code Mode, and check the same expected outcomes. Include a deliberately wrong expectation to demonstrate failure detection. Record any external dependencies and limits on reproducibility.

The [AI-01.1 experiment](docs/ai-01-1.md) applies these rules to an unseen business case. AI tooling remains optional for both development and deployment.

### Agent-assisted investigation

When evaluating an agent, compare its conclusions with independent client observations and the same ordered inputs over direct HTTP. Record the instance, pinned revision when available, generation and exclusive starting sequence. Reset preserves earlier history. A successful HTTP status alone cannot establish that the current run passed. The [AI-01 study](docs/ai-01.md#two-traps-for-a-verifier) demonstrates both pitfalls. Preserve minimized failures in tests runnable without AI. Agent experiments remain independent of release checks.

### Example: reset during asynchronous processing

1. Start an instance from a known reporting scenario and submit a report.
2. Schedule a future receipt.
3. Reset the instance before the receipt becomes available.
4. Advance its simulated clock.
5. Verify the reset state, verify that the obsolete action cannot mutate it, and verify another instance is unaffected.

Repeat with generated delays, event ordering, report identifiers and operation sequences. When a failure is found, preserve the smallest useful reproduction and add it to the regression suite.

## 7. Reproducible failures and regression discipline

For seeded or generated tests, capture enough information to replay a failure:

- Source revision and relevant tool/dependency versions.
- Scenario configuration and initial state, or an exact reference to them.
- Random seed where used.
- Ordered input events, controlled clock and scheduling decisions where necessary.
- Failed invariant or expected versus actual result.

A seed alone is insufficient if code, generator behavior or inputs change. Prefer an explicit minimized case or a stable test fixture when preserving a bug for future releases.

When fixing a defect:

1. Reproduce the failure.
2. Determine its cause and the violated contract.
3. Add a meaningful regression case when practical.
4. Implement the fix.
5. Verify the reproduction and affected earlier behavior.
6. Document any intentional change to the public contract.

Do not weaken an existing test solely to make a new implementation pass. If expected behavior legitimately changes, record the reason and revise the expectation deliberately.

## 8. Progressive rollout and release checks

The [release plan](PROJECT_SPEC.md#7-incremental-release-plan) defines product scope. The checks below apply as each capability enters its milestone. Rows from v1.6 onward describe planned verification.

| Milestone | Verification focus |
|---|---|
| v0.1 | Define rule-matching and configuration invariants. Use deterministic inputs, examples, formatting, Clippy, unit and HTTP integration tests. Establish a regression fixture structure. Exercise generated matching cases if useful. Run shared HTTP cases against the Linux image, including a read-only configuration override and failed startup for malformed input. |
| v0.2 | Check instance isolation, deterministic ID replay, rollback, record capacity and history eviction. Use a 100-continue handshake to pause a submission while resetting or deleting its instance. Preserve the [lifecycle regressions](tests/support/managed.rs) across releases. |
| v0.3 | Replay four seeds of 2,048 operations against the [queue and sorted reference model](src/workflow.rs). Retain [reset and delivery fault tests](src/instances.rs) and [HTTP workflow tests](tests/support/workflow.rs) for clock boundaries, receipt outcomes, delayed input and real loopback callbacks. Use virtual time for exact order assertions. |
| v0.4 | Verify [deterministic import and refusal to overwrite](tests/openapi.rs). Run the same [request contract checks](tests/support/contract.rs) with real managed behavior. Check advisory responses and redaction, strict rejection before simulation actions, independent edits, bounded validation and Docker parity. |
| v0.5 | Compare [browser and API actions](tests/dashboard.cjs) on the same reporting scenario. Check [isolation, warnings and reset during inspection](tests/support/dashboard.rs). Run the walkthrough from the downloadable binaries and registry image on their supported platforms. Verify artifact identity against the release revision. |
| v0.6 | Exercise [visual editing and downloads](tests/designer.cjs) on packaged binaries. [Reload and replay](tests/support/designer.rs) identical inputs and compare rule selection, responses and event order. Check that editing a template copy leaves the original intact and that unsupported fields cannot disappear silently. |
| v0.7 | [Restart with pending work](tests/support/workspace.rs) and compare restored state against the [documented recovery policy](docs/workspace.md#storage-and-recovery). Verify [packaged browser saves](tests/workspace.cjs) and repeat recovery across containers on one volume. Exercise reset, deletion, failed writes and isolated catalog entries. Check retention boundaries, export order and redaction. Repeat the in-memory suite. |
| v0.8 | Generate overlapping path matches and verify precedence. [Replay faults over real sockets](tests/support/resilience.rs) and check commit order independently of delivery time. Exercise [delay capacity](src/http.rs), restart, incomplete history and [browser verification](tests/workspace.cjs). Check response validation and both passing and failing interaction assertions, including missing or duplicate polls. |
| v0.9 | [Test allowed and denied operations](tests/support/shared.rs) across users and instances. Keep mock authentication separate from management access. Exercise concurrent limits, [packaged sign-in and exports](tests/shared.cjs), TLS restrictions, exhaustion, redelivery and cancellation on reset or deletion. |
| v1.0 | Replay [compatibility and offline operations](tests/support/stable.rs) against a v0.9 checkpoint. Check SIGTERM during an admitted request. Run the [reporting budgets](docs/performance.md) on comparable hardware. Rehearse the [publication gate](scripts/test_release.py) with failed checks, a changed revision and missing approval. Each must block publication. |
| v1.1 | Replay the [messaging policies](docs/v1.1-design.md#agreed-policies) and [acceptance cases](docs/v1.1-design.md#acceptance-checks) with controlled inputs. Check per-queue settlement, commit failure, isolation, recovery and reset. Compare Pika and then RabbitMQ.Client for .NET against BIS and a pinned RabbitMQ reference for the declared subset. Keep this comparison independent of routine offline tests. |
| v1.2 | Replay the [business rule cases](docs/v1.2-design.md#verification) across [HTTP](tests/support/rules.rs) and [AMQP](experiments/amqp/lifecycle.py). Keep the independent [packaged walkthrough](examples/business_rules.py) in both distribution checks. Check exact decimals, missing and null values, query order and resource limits against independent expectations. Verify that configured rejections commit and failed evaluations discard staged records, IDs, jobs and outgoing copies. |
| v1.3 | Pin the built-in transformation version in each [replay fixture](tests/support/transforms.rs). Check [both packaged versions](examples/transforms.py), native AMQP parity and designer discovery. Reject incompatible types, versions and unsupported capabilities. Run two scenarios on different versions across restart. Inject failure after a staged write and verify rollback. |
| v1.4 | Compare [script fixtures](examples/fees-v1.yaml) with independent [HTTP](tests/support/scripts.rs) and [AMQP](experiments/amqp/lifecycle.py) expectations. Check source diagnostics, version and digest pinning, denied access, deterministic operation and allocation bounds, invalid results and instance isolation. Run the [packaged walkthrough](examples/fees.py). |
| v1.5 | Export a [complete project](docs/projects.md) and replay it offline on a clean host. Compare archive bytes and ordered outcomes with the [independent walkthrough](examples/portable.py). Reject missing, modified, incompatible or out-of-project resources before execution. Verify that archives exclude credentials and grant no permissions. |
| v1.6 | Run the same normalized events through HTTP and the proposed adapter. Compare state, ordering and failures. Test ambiguous mappings, malformed frames and size limits at the adapter boundary. |
| v1.7 | Run a pinned WebAssembly reference plugin on Windows, Linux and Docker. Check host interface compatibility, denied imports, traps, instruction and memory exhaustion, rollback and replay of older versions. |
| v1.8+ | If justified, model ownership changes with controlled delays, partitions and restarts. Replay against multiple processes and verify that stale owners cannot commit or start new effects. |
| v2.0 | Rehearse 1.x migration on copies. Compare pinned project behavior and recovered state, document approved differences and verify rollback with preserved originals. |

These [future milestone proposals](docs/roadmap.md) carry forward the same verification rule. Capture the ordered inputs, clock advances, scenario revision and external outcomes needed for replay. Compare committed decisions separately from transport timing. Preserve a minimal failure case for each new boundary.

Every release runs the applicable earlier regression suite in addition to its new tests. Use fast, deterministic checks during routine development and CI. Introduce larger seeded simulation campaigns as the engine gains meaningful state and concurrency. The exact test runner, property-testing library, CI platform, seed budget and scheduling strategy are implementation decisions.

Performance checks should measure relevant workloads when a performance requirement or bottleneck is identified; do not make unsupported performance claims.

## 9. Development and teaching workflow

### Context efficiency

Read both governing documents in full at onboarding. For ongoing development, use [bounded context and impact analysis](docs/engineering.md#context-and-impact) to find relevant sections and source. Expand the budget when correctness, ambiguity or investigation requires more evidence. Confirm freshness after edits or branch changes. Prefer focused navigation and summaries before full logs. Reuse discoveries only while inputs remain current. Keep feature ownership and invariants reviewable. Optional graph results may suggest additional checks and can never remove required coverage.

Each new engineering capability includes corresponding agent guidance, documentation and independent verification. Full regression before merge and release checks on the exact candidate remain mandatory.

### Version control and release traceability

Use Git from the beginning of the project. Make focused, understandable commits that preserve implementation changes with their relevant tests, examples and documentation. Use feature branches when useful, keep the main branch in a verifiable state, and tag each verified release. Retain the source revision alongside deterministic failure reproductions so developers can reproduce the relevant implementation. Track dependency manifests and the application's lockfile; exclude local secrets and unnecessary generated artifacts according to a documented ignore policy.

The primary Rust Engineer agent follows this strategy when implementing and reviewing changes. Its architecture and release-review skills check decisions against invariants and verify that the necessary tests and documentation exist.

The Rust Mentor skill can use real implementation choices to explain why an invariant exists, how ownership helps enforce it, where control flow or side effects matter, and how a test demonstrates the contract. Teaching takes place on request or at meaningful milestones.

For an open-source contributor, the implementation strategy should make it possible to independently understand a feature, reproduce a known failure, run the relevant checks and make an informed change. Documentation, examples and test fixtures belong in version control with the implementation.

## 10. Adapting the approach to other systems

Other stateful applications can reuse this approach by identifying their own transition boundaries, observable contracts and invalid states. A job scheduler may focus on preventing duplicate execution; a message processor may focus on ordering and retries; a storage layer may focus on consistency and recovery.

The reusable pattern is to make state and effects explicit, define properties worth preserving, control nondeterministic inputs in tests, and turn discovered failures into reproducible regression cases. Adapt the details to the application's risk, performance needs and development cost.

## References and attribution

- [TigerStyle](https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/TIGER_STYLE.md) — inspiration for explicit safety principles, simplicity and disciplined engineering.
- [TigerBeetle: deterministic simulation testing (VOPR)](https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/internals/vopr.md) — inspiration for controlled environments, seeded replay, assertions and state checkers.

This is an independently developed adaptation for a Rust application, not an official TigerBeetle methodology or an assertion of equivalent reliability.
