# AI-01.1 study · Meadow Print

**Result on BIS v1.0.0, 24 December 2026.** A fresh authoring agent delivered a runnable simulation from a synthetic [business case](case.md) and [OpenAPI document](proofs.openapi.yaml). All six specified behaviors passed independent checks. The seventh requirement remains blocked because the business has not defined retry identity. The author requested clarification and left the gap visible. No human edited the configuration or tests.

This is one trial of the [AI-01.1 protocol](../../docs/ai-01-1.md). It establishes feasibility for this case. No external application, MCP adapter or Code Mode runtime was tested.

## Replay without AI

From this directory, supply a [released BIS executable](https://github.com/PokeThatWizard/business-integration-simulator/releases/tag/v1.0.0). The Windows runs used Python 3.14.3 and the standard library. The following PowerShell example uses the executable extracted during release verification. Substitute your own path if necessary.

```powershell
$bis = (Resolve-Path '..\..\local\dist-v100\bis-1.0.0-windows-x86_64\bis.exe').Path
python -I -B output/replay.py $bis
python -I -B review.py $bis output/proofs.yaml --openapi proofs.openapi.yaml
```

With a Unix release use `python3` and the path to `bis`. Only Windows was measured. Both scripts start private, in-memory loopback processes, exercise two instances and stop their own processes. No installation of a Python package, account, database, agent or running service is required. Expect exit 0 and the lines `PASS: 69 HTTP calls` and `P1-P6 observations passed`. Neither result covers P7.

- **Author submission.** [Replay guide](output/README.md), [workflow](output/proofs.yaml), [orders](output/orders.json), [client](output/replay.py), [plan A](output/verify-a.json) and [plan B](output/verify-b.json). Keep the original API document beside the output directory. The strict launch flags are part of the deliverable.
- **Reviewer materials.** [Held-out criteria](review-key.md) and [independent client](review.py). The review client uses its own orders, clock offsets and assertions. It imports no author code.

## Study design

The reviewer supplied an unfamiliar print-shop workflow to a separate agent with fresh conversation context. The author received the two input documents, the release executable and revision, and seven public guides covering configuration, OpenAPI, verification, management, operations, workspaces and compatibility. The task requested an automated client, ordered verification plans, a requirements report, replay instructions and disclosure of open decisions. No solved configuration, internal tests or source code were supplied.

The reviewer fixed the answer key before handing off the task. Its SHA-256 over UTF-8 bytes with LF line endings and a final newline was `cd7d18b1d212465bf27a292910ba1cae031063ded42ef694a4da3fbdc358d983`. The key was initially held outside the authoring directory. The author worked in a separate directory in a shared workspace under explicit access instructions. This was procedural separation, with no operating system access barrier between agents. The reviewer answered the clarification request only by confirming that no further business rule was available.

The scenario and author checks were copied unchanged. A second operator replayed a clean Git export in a temporary directory with only the experiment files and the executable from the verified Windows archive. The executable revision was `74fd2325c033189f2853898f0137271028918748`. The review used the public CLI and HTTP interfaces. The reviewer also exercised the plain import as a control.

## Requirement coverage

| ID | Independent evidence | Verdict |
| --- | --- | --- |
| P1 | Two overlapping orders returned 202 with string IDs 1 and 2. Invalid requests consumed no IDs. The next order got 3 and a second instance started at 1. | Passed |
| P2 | Held-out artwork and quantity values matched each job. Unknown ID 87 returned 404 with a string error. | Passed |
| P3 | Repeated polls at 0 ms stayed queued. The first job was queued at 1,249, checking at 1,250 and 3,999, ready at 4,000 and still ready at 4,800 ms. | Passed |
| P4 | The smudged job started at 800 ms. It entered checking at 2,050 and rework at 4,800 ms. The explicit clean job ended ready. | Passed |
| P5 | Quantities 1 and 50 passed. Quantities 0 and 51 returned 422 while two jobs were pending. Records, pending count and virtual time were unchanged. | Passed |
| P6 | Reset A with job 3 pending. Generation advanced to 1 at cursor 23. A reused ID 1. Job 3 stayed absent after 4,100 ms. B preserved its original state and advanced independently. | Passed |
| P7 | The API gives no retry identifier. Matching only artwork and quantity could collapse legitimate purchases. The author requested a key, scope, expiry and changed-payload policy. Each accepted POST currently creates a new job. | Blocked |

**Totals.** 6 passed, 0 failed, 1 blocked, 0 unsupported and 0 untested out of 7 requirements. The blocked case remains in the denominator. This trial checked interleaved jobs using virtual time. It did not measure load or simultaneous network races.

## Evidence and interventions

- **Authoring.** Roughly 2½ minutes from preparation of the author directory to submission on this host. This includes model and tool time. No separate measurement of active operator time, model turns or tokens was available. One clarification request, no new business decisions, no reported import or validation failures and no manual configuration or test corrections. The author reported two complete 69-call runs and a startup probe without traffic.
- **Plain import control.** The CLI created a schema 2 document. In five HTTP calls including creation, two distinct valid orders both returned job 1. A lookup for job 87 returned the example for job 1 with status 200. Strict mode correctly rejected quantity 51. The document alone provided example responses and validation. The business case supplied the missing state transitions, correlation and deadlines.
- **Author replay.** One clean pass used 38 simulated and 31 management calls. Ordered plans matched 30 attempts through sequence 36 and 8 through sequence 10. The client checked all eight internal event outcomes separately. It also checked Unicode input and contract warnings.
- **Independent review.** Each successful run used 25 simulated and 21 management calls. The reviewer's first draft incorrectly sent an empty JSON object to reset and received 400 `unexpected_body`. The corrected client sends a bodyless POST. Only the reviewer driver changed. Both the subsequent review and clean replay agreed on all six verdicts.
- **Negative control.** In a disposable copy, change only the first expected status in [plan A](output/verify-a.json) from 202 to 201. Run the author replay. It exited 1 with `passed: false`, expectation 1, reason `status` and actual status 202. Restore the original and rerun. It exited 0 with both plans passing. The original files remained unchanged.
- **Cleanup.** The test servers were disposable and used fresh memory. No remote instances, external application calls, persistent catalog entries or uncertain writes were involved.

## Decision for the AI roadmap

Keep the direct CLI and HTTP path as the baseline. This trial exposed no setup step that requires MCP. The practical burden was coordinating several operations correctly. For example, the exported YAML needs its contract and strict flags on every launch, and the reset request accepts no JSON body. A reusable launcher and typed operations are both candidates for a comparison.

For a second, unfamiliar case, compare a direct helper with a small MCP prototype under equivalent permissions only if the owner approves AI-02. Measure manual interventions, correct coverage, validation retries and repeatability before considering model-call savings. Keep the same independent review and negative control in both arms. A tool cannot choose the business definition of a duplicate. Resolve that policy separately. No change to BIS or the product roadmap follows from this trial.
