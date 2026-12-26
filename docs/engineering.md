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
| `verify feature NAME` | Explicit Rust test selection. See `cargo xtask verify feature --help` for current names. Use `verify affected` for impact-based selection. |
| `verify tooling` | Developer package formatting, Clippy, Rust tests, Python documentation and graph tests, registry checks and consistency checks. |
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

## Context and impact

ENG-01.2 adds development guidance to the existing runner. Product scope and acceptance criteria remain in [PROJECT_SPEC.md](../PROJECT_SPEC.md) and [ENGINEERING_STRATEGY.md](../ENGINEERING_STRATEGY.md). Use these compact views after initial onboarding. They are regenerated from the checkout on every request. Recheck them when the branch or working files change.

```sh
cargo xtask context
cargo xtask context --feature scripting
cargo xtask context --affected --base main
cargo xtask context --milestone
cargo xtask context --release
cargo xtask impact --file src/script.rs
cargo xtask impact --feature designer
cargo xtask impact --base main
cargo xtask verify affected --base main
```

- **Orientation** shows the product revision, next milestone, engineering entry point, registered capabilities and invariant sources. Feature context adds owning paths, dependency and test guidance. Milestone context reads the first proposed product milestone and its reporting acceptance checks. Release context points to the exact release procedure.
- **Planning** with `impact --file PATH` or `--feature NAME` is hypothetical. It never schedules a test. Use repository-relative paths. Only `verify affected` selects work to execute from the real Git diff.
- **Local edits** include the union of staged, unstaged, deleted and untracked nonignored paths. Both sides of a rename count. Pass `--base main` to include changes from the merge base to HEAD, including committed branch work. Omit it for the working tree alone. Apply the same base to preview, affected context and verification. An invalid base or unreadable Git state fails explicitly.
- **Selection** follows all downstream consumers once and adds fresh suite prerequisites in fixed order. The designer includes browser and dashboard coverage. When the complete HTTP test target is selected it covers filtered subsets of that same target in one run. Changes to shared state, storage, authorization, engine or other designated boundaries, unknown paths and invalid registry data require full regression. An invalid registry also fails its own tests. A clean comparison runs quick checks. Markdown edits select the documentation checker, with executable examples for README. Other unregistered inputs including build and tooling changes default to full regression.
- **Guardrails** keep `affected` labeled as a development profile even when all regression suites ran. Preserve explicit `verify regression` before merge and `verify release` on the reference host. Always investigate unregistered behavior and run additional checks where justified. A graph may suggest more work. It cannot narrow selection.

### Maintaining the index

[Feature ownership](../engineering/features.json) records the first shipped milestone, owned paths, guide, upstream dependencies, test obligations and [invariants](../engineering/invariants.json). Dependencies represent verification impact. For example, changing a script can affect the transformation registry, business rules and messaging. Reverse links are derived. Full regression rules apply to directly changed boundaries. Test names are compiled into the [runner](../xtask/src/plan.rs). Data files grant no authority to launch commands. JSON keeps parsing in the existing developer dependency set.

Update ownership and add regression cases with new features. Run `cargo xtask verify tooling` to check shipped milestone coverage, every source module, unique owners, references, dependency cycles and known suites. Keep unique feature and invariant IDs. Stage new documentation before checking links. The registry is an aid to review. It cannot discover missing semantic dependencies on its own.

### Graphify navigation

Set up the [optional CLI](contributing.md#graphify-for-local-navigation) in the repository virtual environment or on PATH. The Python helper uses the standard library. Run one refresh or query at a time.

```sh
cargo xtask graph status
cargo xtask graph refresh
cargo xtask graph query "dispatch decide" --budget 800
cargo xtask graph query "register_script" --no-refresh
```

The [helper](../scripts/bis_graph.py) mirrors Git-tracked Rust, JavaScript, Python and C# source under src, tests, xtask/src, scripts, examples and experiments/amqp. Only use synthetic repository inputs. It reads current working copies including local edits. New files enter the index after staging. Markdown, client material, untracked files and credentials must stay out. The index and cache live under ignored `target/engineering/graph`. A separate earlier root index is independent.

SHA-256 fingerprints of paths, source bytes and the graph detect drift. A current refresh is a no-op. A query refreshes missing or stale data using incremental code-only extraction. Single-symbol queries prioritize exact source and test locations before graph traversal. Use `--no-refresh` for read-only inspection. If Graphify is missing or yields no useful result, the query falls back to literal symbol matches. If Python is unavailable, use Git searches directly. Impact reports only consult a current graph for related paths. Always confirm callers, behavior and tests in source.

### Context budgets

[Defaults](../engineering/context.json) are soft targets for orientation (1,500 tokens), feature discovery (2,000), graph queries (800), impact (1,000), success summaries (500), investigation (3,000) and architecture review (5,000). Navigation output uses an approximate four UTF-8 bytes per token with an explicit truncation marker. Pass `--budget N` between 64 and 8,192 to context, impact or a graph query. Inspect original sources when a decision requires more evidence. Success and failure budgets guide reading. Verification evidence and machine-readable reports remain intact.

### Acceptance exercise

On a clean checkout, trace a proposed change to script registration. Identify the owning files, call sites, approval rule, affected clients, scenario guide and regression suites. Check one unknown path and one shared boundary. Repeat the navigation without an index. Compare the selected tests and inspect the same source locations. Measure bytes of orientation and query output separately from underlying source and logs. No model-specific token counts are assumed.

## Later proposals

- ENG-01.3 would evaluate evidence reuse, engineering metrics and release orchestration.

These engineering improvements are independent of the [product roadmap](roadmap.md).
