# Contributing and releasing

## Repository workflow

The initial review found a clean `main` at `3a5952f` matching [origin](https://github.com/PokeThatWizard/business-integration-simulator), with no tags. The merge joined the MIT license and planning documents. Preserve that history. The [project specification](../PROJECT_SPEC.md) and [engineering strategy](../ENGINEERING_STRATEGY.md) govern work here.

- Start from an up-to-date, verified `main`. Use short-lived topic branches such as `codex/v0.1-config`. Review the diff and relevant tests before merging. Keep changes to behavior, tests, fixtures, examples, docs and changelog in the same focused commit, for example `feat(config): reject duplicate routes before binding`.
- Track Cargo.toml, Cargo.lock, toolchain selection, CI, source, tests, documentation, release notes, project instructions, skills and synthetic scenarios. Use [the ignore file](../.gitignore) for build output, local scenarios, credentials and generated graph data. Keep client information outside the repository. Inspect staged changes, including new files, before committing.
- Use a draft pull request for collaboration. Include the observable change, invariant, reproduction, actual check results and any compatibility impact. Keep publication separate from local commits. Avoid rewriting shared history.

## Quality checks

Use the [ENG-01.1 verification profiles](engineering.md#daily-use) from the source checkout. Start with `cargo xtask verify quick` or `cargo xtask verify feature projects`. Run `cargo xtask doctor --full` before the full local checks. `cargo xtask verify regression` includes the checks below, the client comparison, packages and browser walkthroughs. `cargo xtask verify release` adds reference-host performance. Hosted verification and publication remain separate. The individual commands remain available.

Use the stable channel selected in [rust-toolchain.toml](../rust-toolchain.toml) with rustfmt and Clippy. Cargo.lock fixes dependency resolution. Building bundled SQLite also requires a C compiler and platform headers. Stable can advance, so capture `rustc -Vv` and `cargo -V` with a failure and use that exact toolchain to reproduce it.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
python -B scripts/test_release.py
```

[CI](../.github/workflows/ci.yml) uses GitHub Actions on pull requests and pushes to main with read-only repository access. Run formatting and Clippy on Linux, and the test suite including the reporting example on Linux and Windows. Build the release binary on both platforms. The normal Rust suite uses ephemeral ports and works without Docker. The Linux job also runs the following Docker release checks from the repository root.

```sh
docker build --tag bis:1.5.0 .
cargo test --locked --test http docker::image_contract -- --ignored --exact
```

Confirm one Docker test ran and passed, including a network-disabled [portable replay](projects.md), [business rules](business-rules.md), [approved reference parsing](transformations.md) and [scripted fees](scripting.md). It launches temporary read-only containers on dynamically assigned host loopback ports. It verifies the default static scenario, managed lifecycle, timed reporting workflow, imported scenario, strict request validation, opt-in dashboard inspection, designer validation, retry faults, assertion results, templates, authenticated requests, a mounted example, named-volume recovery, SIGTERM with an admitted request and invalid startup, then removes the containers. The test uses a local engine and local image. Review both base image digests for updates at release time. Keep the image tag aligned with Cargo.toml, CI and the README. Registry publication is separate.

Run [AMQP compatibility and recovery checks](../experiments/amqp/README.md#production-binary) before a messaging release. The normal Cargo tests stay offline. CI runs both client libraries against each release build and the stored trace. Compare with the pinned RabbitMQ image separately.

## Release procedure

1. Compare a candidate with the milestone acceptance criteria and applicable earlier regressions. Resolve failures or explicitly revise the intended contract with its rationale and migration guidance. Keep minimized reproductions.
2. Set the package version and update the lockfile. Move Unreleased changes into a dated [changelog](../CHANGELOG.md) entry. Write `docs/releases/vX.Y.Z.md` for the release, covering supported behavior, commands, limitations, compatibility, migration and verification. Include the README, configuration reference, example and decisions at that revision.
3. Review and merge. Verify a clean checkout of the exact resulting main commit with the checks above and the documented examples, including import and strict mode. Record the commit and results in the release review. Recheck if the candidate changes.
4. For an authorized release check that the tag is unused locally and remotely. Create an annotated tag on that verified commit, e.g. `git tag -a v0.1.0 <verified-commit> -m "Business Integration Simulator v0.1.0"`. Compare `git rev-parse 'v0.1.0^{commit}'` with the reviewed SHA. Never move a published tag.
5. Push the specific tag and publish the reviewed notes only as a separate authorized publication step. Verify the remote tag target.

### Distribution checks

[CI](../.github/workflows/ci.yml) packages each optimized x86-64 executable with tracked examples, guides, revision, README and license. [The packager](../scripts/package.py) unpacks it and runs offline validation, the [first run](getting-started.md), the [business rules walkthrough](../examples/business_rules.py), [both parser versions](../examples/transforms.py), [fee fixtures and HTTP runs](../examples/fees.py), [portable reporting](../examples/portable.py), the [dashboard](../tests/dashboard.cjs), [designer replay](../tests/designer.cjs) and [workspace recovery and verification builder](../tests/workspace.cjs) and [shared access](../tests/shared.cjs) browser tests on Windows Edge and Linux Chrome. To reproduce, use Python 3.11+, Node 22+, the installed browser, a clean checkout and a release build. Run `npm install --prefix local/browser --ignore-scripts --no-audit --no-fund playwright-core@1.66.1`, set `NODE_PATH` to the absolute path of `local/browser/node_modules`, then run `python scripts/package.py`. These tools are only for verification and packaging.

Compare the [starter archive](projects.md) and JSON replay trace from Windows with Linux using the downloaded binaries. Verify a Windows archive on Linux with networking disabled. Run the [reporting budget check](performance.md) on the reference host. Record the reviewed commit, tree, lockfile, toolchain, compatibility tests, benchmark results and limitations. The [offline gate tests](../scripts/test_release.py) exercise approval, failed checks, changed revisions and archive integrity.

Use the successful **main** push run of Rust checks at the reviewed SHA. Download its two artifacts, verify their Actions digests and unwrap the outer ZIPs. Compare both REVISION files with the reviewed commit. Exercise the extracted packages. Generate SHA256SUMS in ASCII with one lowercase SHA256 digest, two spaces, the archive filename and LF per line, Windows ZIP first and Linux tarball second. Record the SHA256 of this file too.

After explicit approval and verification of the annotated tag, dispatch [Publish verified release](../.github/workflows/image.yml) on that tag. Substitute the recorded values in this example.

```sh
gh workflow run image.yml --ref v1.5.0 -f revision=FULL_SHA -f run_id=MAIN_RUN_ID -f sums=SHA256_OF_SHA256SUMS -f approval=publish-v1.5.0
```

[The release verifier](../scripts/release.py) checks approval, main, tag, successful run and download identities. The workflow tests the labeled image, creates and downloads the draft assets, pushes the versioned image, checks anonymous access and publishes the draft. It compares all three public files with the reviewed bytes. Independently confirm the public downloads, image digest, revision, version and [dashboard walkthrough](../README.md#try-the-dashboard). Record results with the review. Publication spans two services. Inspect partial results before recovery and never move a published tag or overwrite a versioned image.

## Development tools

[AGENTS.md](../AGENTS.md) defines one Rust Engineer with five [repository skills](https://developers.openai.com/codex/skills/). Use individual workflows as appropriate. These are development aids. Building, testing and running the simulator must remain independent of Codex.

| Tool | Recommendation and trade-off |
| --- | --- |
| [rust-analyzer](https://rust-analyzer.github.io/book/installation.html) | Use for navigation, types and feedback. Choose the editor's supported distribution. A rustup proxy alone does not demonstrate a working language server. Verify against the first Cargo package. |
| [Context7](https://github.com/upstash/context7) | Optional for finding version-specific examples. Check APIs against the locked crate's docs and compile tests. Keep queries free of project secrets. Direct docs suffice for v0.1. |
| [Superpowers](https://github.com/obra/superpowers) | Defer installation. Its planning, test-first and review workflows overlap the project skills. Reconsider if repeated review gaps emerge. |
| [Rustlings](https://github.com/rust-lang/rustlings) | Optional practice outside the repository. Use a relevant exercise for a learning gap after a project milestone. |
| [Graphify](https://github.com/Graphify-Labs/graphify) | Use the local CLI for code navigation. Keep the CLI and its generated data out of Cargo and CI. |

The initial Windows review found stable Rust and Cargo 1.100.1, rustfmt and Clippy installed. rust-analyzer was absent from rustup's installed component list. Graphify was absent from PATH. These are observations about one workstation.

### Graphify for local navigation

The Windows pilot uses Python 3.14 and [Graphify](https://github.com/Graphify-Labs/graphify#install) 0.9.131. Recreate it in an ignored virtual environment using PowerShell.

```powershell
python -m venv local/graphify-venv
.\local\graphify-venv\Scripts\python.exe -m pip install graphifyy==0.9.131
$graph = '.\local\graphify-venv\Scripts\graphify.exe'
& $graph --version
cargo xtask graph status
cargo xtask graph refresh
cargo xtask graph query "dispatch decide" --budget 800
```

On Unix use `local/graphify-venv/bin/python` and `local/graphify-venv/bin/graphify`. Follow the [Rust Engineer instructions](../AGENTS.md) and [ENG-01.2 workflow](engineering.md#context-and-impact) to scope the CLI to tracked code. This keeps local navigation independent of generated skills, global hooks and model backends.

The wrapper copies selected code to an isolated local directory. The [exclusions](../.graphifyignore) apply to direct root scans, which have broader inputs. Use only public synthetic material. The [supported inputs](https://docs.graphify.com/open-source/features/languages) include YAML even in code-only mode. Verify query results in the source. The pilot located `dispatch` in src/http.rs and `decide` in src/engine.rs. It did not extract symbols for the re-export module src/lib.rs.

Check freshness after changes. Queries refresh the isolated index when needed unless you pass `--no-refresh`. Keep generated data under target/engineering/graph disposable and ignored. Consult Markdown directly. Indexing documentation would require a separately reviewed model backend, input set and cost. See the [CLI reference](https://docs.graphify.com/open-source/configuration/cli).
