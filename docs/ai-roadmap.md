# AI integration roadmap

**Status — [AI-01 feasibility study complete](ai-01.md).** The direct HTTP baseline passed on v1.0.0. AI-02 awaits owner review and separate authorization. Later stages are unscheduled. This roadmap explores whether an agent can configure, orchestrate and verify Business Integration Simulator (BIS) scenarios more effectively through the Model Context Protocol (MCP) and [Cloudflare’s Code Mode pattern](https://developers.cloudflare.com/agents/tools/codemode/). Neither capability is implemented.

The [product roadmap](roadmap.md) and this roadmap have separate priorities, schedules and acceptance criteria. Either can proceed, pause or stop independently. AI stage numbers indicate a possible evaluation order. They carry no product version or release date.

## Stages

| Stage | Question | Evidence for a decision |
| --- | --- | --- |
| [AI-01 · Architecture and feasibility](ai-01.md) | Which integration task might benefit from an agent? | Replayed five direct HTTP cases and identified interactive failure diagnosis for comparison. The proposed tools, trust boundaries and decision thresholds await review. |
| AI-02 · Minimal MCP adapter | Can a small set of typed tools drive BIS through its public APIs? | Create a disposable instance, inspect its summary, advance virtual time, read redacted history and verify expected attempts. Compare results and denied operations with direct HTTP. |
| AI-03 · Scenario lifecycle and verification | Can the agent manage several isolated runs safely? | Launch pinned revisions, test reset and deletion, and identify partial failures. Demonstrate that cleanup affects only instances created for that run. |
| AI-04 · External Code Mode | Does composing approved tools in the AI client reduce model round trips or token usage? | Compare equivalent tasks with ordinary MCP calls. Check correctness, cancellation, execution limits and the cost of operating the client sandbox. |
| AI-05 · Embedded runtime feasibility | Is there a demonstrated requirement that external execution cannot meet? | Document the gap, deployment costs and isolation requirements. A decision to keep execution external is a valid outcome. |

Possible later use cases include bulk scenario creation, OpenAPI-based configuration, conditional workflows, failure simulation and interaction analysis. Start with one reproducible task before expanding the tool set.

## Engineering and quality assurance

Use the [HTTP baseline](ai-01.md#direct-http-baseline) for repeatable checks. Evaluate agent assistance first on unfamiliar failures. Record the earliest divergence, isolate the smallest triggering sequence and replay it without the agent. Preserve confirmed defects in the regression suite. Later experiments could compare versions, generate synthetic edge cases or explore combinations of failure and reset. Release checks must remain runnable without AI.

## Proposed boundary

The proposed adapter would call the [management API](management-api.md). A separate harness would send simulation traffic, including GET requests that can consume a rule attempt. BIS retains ownership of validation, instance state, ordering and simulation decisions. Use [shared mode](shared.md) to test per-user authorization, quotas and audit. The default local server has no authentication. Keep the simulator independently deployable without an AI service, Cloudflare account or scripting engine.

Code Mode would coordinate external API calls. The product proposals for [expressions](roadmap.md#v12-expressions-and-bounded-scripting) and [plugins](roadmap.md#v13-custom-extensions-and-plugins) concern behavior inside a simulation. They have separate deterministic execution, permission and performance requirements.

Evaluate the AI client's execution environment first. Boa, QuickJS, Deno Core, Wasmtime and Rhai are possible subjects for a later feasibility review only. An interpreter alone cannot enforce the required isolation.

## Reference experiment

1. Use the same synthetic [reporting workflow](../examples/reporting-workflow.yaml) and [receipt retry scenario](../examples/resilience.yaml) for direct HTTP automation, ordinary MCP calls and external Code Mode. Give each run fresh instances, equivalent permissions and identical ordered inputs. A separate test harness sends the simulated traffic.
2. Compare the accepted and rejected receipts at the [documented virtual times](roadmap.md#one-workflow-across-releases). For retries, use the [five expected HTTP attempts](../examples/verify.json). Include a missing poll, an extra poll and incomplete history. Check the [verification result](verification.md#plan-and-result), including the `passed` field. Only the test harness can establish the integrator's internal business outcome.
3. Record task success, model round trips, token usage where applicable, BIS request count, elapsed time, runtime overhead and maintenance cost. Separate model calls from API calls. Keep the model and tool permissions fixed across the agent comparisons.
4. Require the same correct outcomes and isolation across all approaches. Agree on a measurable improvement threshold before testing. Stop if the extra layer offers insufficient benefit.

## Correctness and security checks

- **Run identity.** Record the instance ID, scenario revision when available, generation and starting interaction sequence. Reset preserves history. Verify from the new cursor with `after_sequence` and check the expected generation. A fresh run with no traffic must never pass on earlier evidence.
- **Concurrent changes.** Test reset or deletion between calls and while a request is in flight. A generation ticket protects an individual request. A later call can enter a new generation. Stop on a detected change and treat any need for atomic cross-call protection as a separate API design question.
- **Permissions.** Keep credentials outside model inputs and generated code. Bind operations to the initiating user's permissions and approved instances. Test denied actions, revoked access, quota exhaustion and destructive operations. Correlate results through redacted audit records.
- **Untrusted data.** Treat scenario definitions, stored records and simulated responses as data. Return bounded, structured results. Check that instructions embedded in a receipt cannot expand permissions or redirect tool calls.
- **Partial execution.** Inject failure or cancellation after several successful calls. Report completed, failed and uncertain operations. Reconcile uncertain outcomes before retrying. Committed operations survive script failure.
- **Execution limits.** Bound calls, elapsed time, memory and output. Restrict host capabilities and external access. Check that cancellation stops new work and preserves the evidence needed to reproduce a failure.

## Decision before implementation

Follow the [project specification](../PROJECT_SPEC.md#independent-ai-integration-roadmap) and [engineering strategy](../ENGINEERING_STRATEGY.md#4-deterministic-core-controlled-environment). The project owner and Codex must review the proposed scope, trust model, benchmarks and acceptance checks before implementation. Obtain separate owner authorization for the agreed experiment. Any required change to the core or public API goes through independent product review.
