# AI integration roadmap

**Primary use case.** A user supplies a business case and an OpenAPI document. An agent sets up Business Integration Simulator (BIS), generates scenarios and synthetic data, validates and runs them, and returns a coverage report and reusable tests. If the user also grants access to an application under test, the agent can coordinate a separate client to evaluate that integration.

**Status.** The [AI-01 HTTP baseline](ai-01.md) used known scenarios. In the first [AI-01.1 trial](../experiments/ai-01-1/README.md), a fresh agent created a simulation from an unfamiliar business case and an OpenAPI file using BIS v1.0.0. Six requirements passed independent checks. Retry identity remains unspecified. Model Context Protocol (MCP) and [external Code Mode](https://developers.cloudflare.com/agents/tools/codemode/) remain optional proposals. Their value over direct automation is unmeasured.

**Adopted principle.** Every AI-generated simulation must be understandable, executable, version-controlled and reproducible without the agent that created it. The [engineering strategy](../ENGINEERING_STRATEGY.md#agent-authored-scenarios) defines the evidence needed for acceptance.

The [product roadmap](roadmap.md) and this roadmap have separate priorities, schedules and acceptance criteria. Either can proceed, pause or stop independently. AI stage numbers indicate a possible evaluation order. They carry no product version or release date.

## Stages

| Stage | Question | Evidence for a decision |
| --- | --- | --- |
| [AI-01 · Architecture and feasibility](ai-01.md) | What can direct HTTP establish? | Completed five cases covering reporting, isolation, retries, incomplete evidence and permissions. Retain the runner and diagnostic findings. |
| [AI-01.1 · Autonomous scenario authoring](ai-01-1.md) | Can an agent turn an unfamiliar business case and OpenAPI file into a correct, runnable simulation? | [Meadow Print](../experiments/ai-01-1/README.md) covers authoring, review and replay. Use fresh cases before generalizing the result. |
| AI-02 · MCP foundation | Which typed tools reduce setup work? | Compare the smallest useful subset against AI-01.1 with equivalent permissions. Preserve denied operations and replay results. Stop if direct automation is sufficient. |
| AI-03 · Automated scenario lifecycle | Can an agent generate, validate, save and launch isolated scenarios safely? | Pin revisions, export portable configurations, handle conflicts and partial saves, and clean up only resources created for the run. |
| AI-04 · Automated integration testing | Does an authorized application behave as required? | Drive test cases with a separate harness. Compare its observations and BIS evidence with independently specified expectations. Record unobservable outcomes. |
| AI-05 · External Code Mode | Does composing approved calls reduce the cost of running many combinations? | Compare with ordinary MCP on identical tasks. Measure model round trips, token use, runtime overhead, cancellation and isolation. |
| AI-06 · Autonomous investigation and reporting | Can an agent explain and reproduce a deviation? | Identify the first divergence, preserve a minimal regression and link the report to requirements, client observations and redacted BIS history. |
| AI-07 · Advanced execution environments | Is there a proven need beyond external orchestration? | Review isolation, deployment and maintenance costs only for a demonstrated gap. Keeping execution external is a valid outcome. |

## Candidate MCP tools

The [original five-tool study](ai-01.md#five-proposed-tools) assumed an existing scenario. The following candidates cover setup through cleanup. Use AI-01.1 observations to select a small initial set. Tool names are illustrative and carry no compatibility commitment.

| Purpose | Proposed tools | Existing BIS capability or constraint |
| --- | --- | --- |
| Discover configuration options | `get_capabilities`, `list_templates` | Derive supported features from the installed version and enabled options. The [designer](designer.md#designer-api) exposes named templates. |
| Prepare a contract and check behavior definitions | `import_openapi`, `validate_scenario` | The [importer](openapi.md) creates a schema 2 starting point. The agent must supply workflow rules. Validate the complete edited document. |
| Manage definitions | `save_scenario`, `get_scenario`, `list_scenarios` | The [catalog](workspace.md#catalog-api) uses revisions. Save and launch can fail independently. |
| Control runs | `create_instance`, `advance_time`, `trigger_event` | Launch an approved definition. Restrict changes to owned instances, virtual time and explicitly permitted events. |
| Inspect evidence | `get_summary`, `get_history` | Return bounded, redacted observations. Keep raw record snapshots private. |
| Verify attempts | `verify_interactions` | Apply an independently reviewed plan to the current run's evidence window. |
| Clean up | `reset_instance`, `delete_instance` | Limit destructive actions to authorized, run-owned resources. Record the new cursor after reset. |

## Engineering and quality assurance

Use the [HTTP baseline](ai-01.md#direct-http-baseline) for repeatable checks. Retain interactive diagnosis as a secondary use case for AI-06. Record the earliest divergence, isolate the smallest triggering sequence and replay it without the agent. Preserve confirmed defects in the regression suite. Release checks must remain runnable without AI.

## Proposed boundary

The agent interprets the business case and authors declarative files. The proposed adapter would call public designer, catalog and [management APIs](management-api.md). A separate harness would send simulation traffic, including GET requests that can consume a rule attempt. BIS retains ownership of validation, instance state, ordering and simulation decisions. Keep the simulator independently deployable without an AI service, Cloudflare account or scripting engine.

Use [shared mode](shared.md#account-policy) to test per-user authorization, quotas and audit. A tester can launch approved scenarios. Designer and catalog writes require developer or administrator privileges. Prefer a disposable authoring workspace or file export when those rights are unavailable. Never elevate the agent automatically. The default local server has no authentication.

Code Mode would coordinate external API calls. The product proposals for [expressions](roadmap.md#v12-expressions-and-bounded-scripting) and [plugins](roadmap.md#v13-custom-extensions-and-plugins) concern behavior inside a simulation. They have separate deterministic execution, permission and performance requirements.

Evaluate the AI client's execution environment first. Boa, QuickJS, Deno Core, Wasmtime and Rhai are possible subjects for a later feasibility review only. An interpreter alone cannot enforce the required isolation.

## Reference experiment

Begin with [the unseen authoring task](ai-01-1.md). Keep the following known scenarios for regression and later orchestration comparisons. They must stay outside the authoring challenge's answer set.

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
