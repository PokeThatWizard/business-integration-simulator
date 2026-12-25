# Engineering roadmap

## ENG-01.1 — Local verification

The developer should see one result per suite and open a log only when needed. The runner must preserve the outcome of the existing checks. A failure, an unavailable required tool, an empty test selection or a blocked prerequisite prevents success. Never run a dependent check against a stale binary. Retrying failures runs prerequisites again and reports a partial result. Only the full requested profile can attest to that profile.

Keep developer dependencies in a separately locked Cargo package. Use existing Rust tests, Python scripts, native probes and browser walkthroughs. Store generated evidence outside source control. The local release profile covers local checks. The [release procedure](contributing.md#release-procedure) still governs hosted jobs, authorization and publication.

## Daily use

Run from the root of the source checkout. The [Cargo alias](../.cargo/config.toml) builds the [separate developer package](../xtask/Cargo.toml) under `target/xtask`. The first run may need to download locked dependencies. Application dependencies, the released executable and its CLI are unchanged.

```sh
cargo xtask status
cargo xtask doctor
cargo xtask verify quick
cargo xtask verify feature projects
cargo xtask report --format json
```

The example checks the portable reporting project, including recovery with a missing approval. A successful focused run says only that the selected Rust tests passed. It gives no assurance about browser support or native clients. Continue to run a new feature's dedicated checks directly until included in the [suite plan](../xtask/src/plan.rs).

| Command after `cargo xtask` | Coverage |
| --- | --- |
| `status` | BIS version, Git HEAD, local changes and the latest completed run. Modified or different revisions make the previous result historical. |
| `doctor` | Rust compiler, Cargo, rustfmt and Git. Also probes optional tools including a headless browser and Docker. |
| `doctor --full` | Also requires Clippy, Python 3.11+, Pika 1.3.2, .NET SDK 10 and the built client probe, Node 22+, Playwright with Chrome on Linux or Edge on Windows and a Linux Docker engine. |
| `verify quick` | Application formatting and locked compilation checks for all targets. |
| `verify feature NAME` | Explicit Rust test selection. See `cargo xtask verify feature --help` for current names. No impact inference. |
| `verify tooling` | Developer package formatting, Clippy, Rust tests, Python documentation tests and consistency checks. |
| `verify docs` | Documentation consistency, optimized application build, documented single-file flags, bundled YAML scenarios and strict validation of an imported OpenAPI example. |
| `verify regression` | Tooling, application formatting, Clippy, all regular Rust tests, release safeguards, build, examples, native AMQP lifecycle and RabbitMQ comparison, local package and browser walkthrough, Docker build and explicit image test. |
| `verify release` | Regression plus [performance budgets](performance.md). Run on the reference host without other workloads. |
| `verify failed` | Retry failed and blocked suites from the last completed run, including fresh prerequisites. Returns an error when nothing failed. |
| `report` | Print the latest completed report and propagate its outcome. No tests are executed. |

### Setup for full checks

Follow the [browser installation](contributing.md#distribution-checks) and [AMQP setup](../experiments/amqp/README.md#reproduce). The runner prefers the Pika environment at `local/amqp-venv` and uses system Python if absent. Restore the locked .NET probe dependencies first. The runner rebuilds the probe with `--no-restore`. Allow local loopback listeners and Docker access. Images may be pulled on first use. Full checks write packages under `target/dist` and build the local versioned Docker image. They never push, merge, tag, dispatch a workflow or publish. The existing CI matrix retains its platform-specific gates.

### Reports and recovery

```sh
cargo xtask verify regression
cargo xtask report --format markdown
# After fixing a failure
cargo xtask verify failed
cargo xtask verify regression
```

Run one verification at a time. Avoid editing inputs mid-run. Each completed run records the starting revision and working tree state. All profiles execute fresh checks in order. A dependent suite is blocked when its prerequisite fails. Unrelated suites continue. No unavailable external check counts as a pass. A retry is always labeled and never represents a full run. After an interruption or report write failure, the last completed report can still refer to an earlier run.

Use `--format text`, `--format json` or `--format markdown` with `verify` and `report`. The JSON includes `passed`, `profile`, `retry`, `dirty`, `revision`, `run` and per-suite outcomes. The command exits unsuccessfully for a failure, a blocked suite or unreadable evidence. Successful checks show compact results. Failure summaries include a bounded diagnostic and the relevant log path.

Under `target/engineering/<run>/` find `report.json`, `report.md` and individual logs recording commands, stdout and stderr. The runner atomically replaces `target/engineering/latest.json` after completion. Logs remain local and may contain paths or test data. Review before sharing and clean old run directories when no longer needed. No evidence is reused to skip work.

### Documentation checks

[The checker](../scripts/check_docs.py) compares current package and lock versions, release references, changelog, release note sections, roadmap milestone and image tags. It checks inline local links and simple heading anchors in Git-tracked Markdown. Stage new documentation and examples before verifying the complete set. It also checks literal single-file flags in README examples against the built CLI. External URLs, free-form prose, advanced Markdown syntax and semantic correctness still require review.

## Later proposals

- ENG-01.2 would introduce a regression registry, dependency analysis and compact agent context.
- ENG-01.3 would evaluate evidence reuse, engineering metrics and release orchestration.

These engineering improvements are independent of the [product roadmap](roadmap.md).
