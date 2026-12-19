# Contributing and releasing

## Repository workflow

The initial review found a clean `main` at `3a5952f` matching [origin](https://github.com/PokeThatWizard/business-integration-simulator), with no tags. The merge joined the MIT license and planning documents. Preserve that history. The [project specification](../PROJECT_SPEC.md) and [engineering strategy](../ENGINEERING_STRATEGY.md) govern work here.

- Start from an up-to-date, verified `main`. Use short-lived topic branches such as `codex/v0.1-config`. Review the diff and relevant tests before merging. Keep changes to behavior, tests, fixtures, examples, docs and changelog in the same focused commit, for example `feat(config): reject duplicate routes before binding`.
- Track Cargo.toml, Cargo.lock, toolchain selection, CI, source, tests, documentation, release notes, project instructions, skills and synthetic scenarios. Use [the ignore file](../.gitignore) for build output, local scenarios, credentials and generated graph data. Keep client information outside the repository. Inspect staged changes, including new files, before committing.
- Use a draft pull request for collaboration. Include the observable change, invariant, reproduction, actual check results and any compatibility impact. Keep publication separate from local commits. Avoid rewriting shared history.

## Quality checks

The following checks begin with the first Cargo package. No Cargo project exists at the design stage. Select a tested stable toolchain in `rust-toolchain.toml` with rustfmt and Clippy. Use the same version locally and in CI. Record the version when reproducing a failure.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

Proposed CI uses GitHub Actions on pull requests and pushes to main with read-only repository access. Run formatting and Clippy on Linux, and the test suite including the reporting example on Linux and Windows. Require a release build for a candidate. Keep tests free of external services and fixed port assumptions. The project must pass without any optional developer tools.

## Release procedure

1. Compare a candidate with the milestone acceptance criteria and applicable earlier regressions. Resolve failures or explicitly revise the intended contract with its rationale and migration guidance. Keep minimized reproductions.
2. Set the package version and update the lockfile. Move Unreleased changes into a dated [changelog](../CHANGELOG.md) entry. Write `docs/releases/v0.1.0.md` for the first release, covering supported behavior, commands, limitations, compatibility, migration and verification. Include the README, configuration reference, example and decisions at that revision.
3. Review and merge. Verify a clean checkout of the exact resulting main commit with the checks above and the documented example. Record the commit and results in the release review. Recheck if the candidate changes.
4. For an authorized release check that the tag is unused locally and remotely. Create an annotated tag on that verified commit, e.g. `git tag -a v0.1.0 <verified-commit> -m "Business Integration Simulator v0.1.0"`. Compare `git rev-parse 'v0.1.0^{commit}'` with the reviewed SHA. Never move a published tag.
5. Push the specific tag and publish the reviewed notes only as a separate authorized publication step. Verify the remote tag target. Automated publishing, binary uploads and crates.io distribution remain open.

## Development tools

[AGENTS.md](../AGENTS.md) defines one Rust Engineer with five [repository skills](https://developers.openai.com/codex/skills/). Use individual workflows as appropriate. These are development aids. Building, testing and running the simulator must remain independent of Codex.

| Tool | Recommendation and trade-off |
| --- | --- |
| [rust-analyzer](https://rust-analyzer.github.io/book/installation.html) | Use for navigation, types and feedback. Choose the editor's supported distribution. A rustup proxy alone does not demonstrate a working language server. Verify against the first Cargo package. |
| [Context7](https://github.com/upstash/context7) | Optional for finding version-specific examples. Check APIs against the locked crate's docs and compile tests. Keep queries free of project secrets. Direct docs suffice for v0.1. |
| [Superpowers](https://github.com/obra/superpowers) | Defer installation. Its planning, test-first and review workflows overlap the project skills. Reconsider if repeated review gaps emerge. |
| [Rustlings](https://github.com/rust-lang/rustlings) | Optional practice outside the repository. Use a relevant exercise for a learning gap after a project milestone. |
| [Graphify](https://github.com/Graphify-Labs/graphify) | Pilot once there is a Rust call path to trace. Keep the CLI and its generated data out of Cargo and CI. |

The initial Windows review found stable Rust and Cargo 1.100.1, rustfmt and Clippy installed. rust-analyzer was absent from rustup's installed component list. Graphify was absent from PATH. These are observations about one workstation.

### Graphify pilot

After the first parser and matching code exist, follow the [installation guide](https://github.com/Graphify-Labs/graphify#install) and [CLI reference](https://docs.graphify.com/open-source/configuration/cli).

1. Choose and record a tested version of the `graphifyy` package and its Python requirements here. Install it in an isolated tool environment, e.g. `uv tool install "graphifyy==<tested-version>"` if uv is available. Verify the installed CLI version and help. Run `graphify install --project --platform codex` on a topic branch and review every generated change, especially instructions and skills. Preserve the Rust Engineer role. Keep installation reproducible from the version and commands. Exclude generated third-party skill files from commits unless explicitly reviewed for redistribution.
2. Check [the exclusions](../.graphifyignore) and inspect the proposed input set. Begin with a clean checkout containing only public synthetic material. Run `graphify extract . --code-only` for local parsing. Check the file list and confirm the Rust modules appear. [Supported inputs](https://docs.graphify.com/open-source/features/languages) include YAML, so code-only mode is insufficient to protect private scenarios.
3. Try `graphify query "validate scenario"` or use `$graphify` to trace a request from HTTP entry to selection. Verify a returned path against actual functions and tests. Treat inferred relationships as leads. Compare with rust-analyzer navigation before expanding use.
4. For documentation indexing, first review the model backend, data handling and cost. Use only approved public docs with an explicitly chosen backend. Otherwise consult Markdown directly. Keep the CLI-only workflow available without hooks, parallel agents or hosted services.
5. Refresh code with `graphify update .` after significant code changes and at release review. Re-extract approved docs when they change. Rebuild stale graphs after branch or tool changes. Keep `graphify-out/` local and disposable. Version the instructions and exclusions. Graph availability cannot block a release.
