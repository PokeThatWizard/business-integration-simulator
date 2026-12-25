# Compatibility and upgrades

Version 1.0 establishes the following public contracts. During 1.x, minor releases may add opt-in features and response fields. Patch releases correct defects. Announce deprecations in the changelog and affected reference with a replacement and migration example. Retain deprecated public behavior until the next major version. Document urgent safety fixes and any rejected unsafe inputs explicitly.

| Surface | Compatibility commitment |
| --- | --- |
| [Configuration](configuration.md) | Continue to accept documented schemas 1–5. Preserve ordered rule selection, typed action semantics, fallback behavior, instance isolation and virtual-time ordering. Schema versions are independent of executable versions. Unknown fields in input documents remain errors. |
| CLI | Preserve documented flags, defaults, required combinations, version output and the `Listening on http://...` readiness line. Exit 0 means success, 1 means a runtime, configuration or storage error and 2 means invalid CLI usage. Help text, diagnostics and timing may change. |
| [Management HTTP v1](management-api.md) | Preserve documented paths, methods, request fields, statuses, error codes, generation, sequencing and [verification semantics](verification.md). Consumers must accept additional response fields and avoid relying on object-key order or English messages. |
| Simulation HTTP | Scenario definitions govern paths, bodies and status. Configured faults may prevent delivery even after a commit. Exact transport error text and arrival order across clients depend on the environment. |
| [Shared mode](shared.md) | Preserve the separate simulator credential, authorization boundaries, owner and reader grants, bounded history, and the distinction between local and shared databases. Keep user names stable across upgrades. |
| Storage | Support opening verified v0.9 SQLite format 1 workspaces with the original inputs. Future format changes require migration guidance and a tested upgrade path. The file layout and internal tables are private. Downgrade by returning to a preserved pre-upgrade copy. |
| Rust | Preserve public signatures and existing struct construction in 1.x. v0.9 callers using `WorkspaceOptions` need no changes. `Workspace::validate` and `Workspace::with_diagnostics` are additive. No stable binary ABI, private module or serialized Rust layout is promised. |

Dashboard markup, CSS selectors, generated sample formatting, log text and benchmark timings are outside the compatibility promise. The [v1.0 acceptance cases](v1.0-design.md) and [upgrade fixture](../tests/fixtures/v0.9-workspace.sql) anchor these commitments.

## Upgrade to v1.5

Existing single-file commands, schema versions and SQLite workspaces need no migration. [Format 1](projects.md#format-1) is independent of the scenario schema. Keep original project directories and trusted source copies. Once a catalog or pinned instance contains a project, recovery requires a project-aware binary and the corresponding operator approvals. Preserve a verified pre-upgrade backup for downgrade.

## Upgrade to v1.4

Existing schemas, CLI commands, built-ins and workspace formats stay unchanged. Before adding [script pins](scripting.md), keep a copy of the workspace for downgrade. Store the exact approved script files with your project and provide them again on restart, backup and restore, including files used by older instances. A v1.3 executable cannot resolve script pins.

## Upgrade to v1.3

No migration is required. Existing CLI and Rust entry points start with no approvals. Before adding [transformations](transformations.md) back up the original workspace. Supply the union of all required versions on restart, including older live instances and catalog revisions. A v1.2 executable cannot open scenarios or recover workspaces using the new field. Downgrade using the original copy.

## Upgrade to v1.2

Existing scenarios keep their schema and launch commands. To use [business rules](business-rules.md) start a new schema 5 copy with initial data and a workflow. Messaging is optional. Review any literal `$expr` objects and whole-value references in event updates before opting in. Use decimal strings for prices and amounts. Existing catalog revisions and format 1 checkpoints need no conversion. Keep the original database and scenario files for downgrade. A previous executable cannot load a schema 5 scenario or workspace that requires it.

## Upgrade to v1.1

Keep existing inputs and commands. Schema 4 adds [messaging](messaging.md) explicitly and the CLI opens no new port by default. Existing format 1 workspaces remain readable. Message checkpoints are additive. Preserve the pre-upgrade file and original definitions for rollback, particularly before launching a schema 4 catalog entry. Use the same offline procedure below for v1.0 or v0.9.

## Upgrade a v0.9 reporting database

For a disposable or in-memory run, keep the same configuration and launch command. For SQLite, stop the old process cleanly and retain its binary, database and original files. Use the new executable from a directory where the following paths are valid. Use `.\bis.exe` on Windows.

```sh
./bis --config examples/reporting-workflow.yaml --validate
./bis --config examples/reporting-workflow.yaml --database reports.sqlite --backup-to reports.before.sqlite
./bis --config examples/reporting-workflow.yaml --database reports.before.sqlite --restore-to reports.v1.sqlite
./bis --config examples/reporting-workflow.yaml --database reports.v1.sqlite --dashboard
```

Use the **exact original configuration text**, including line endings, external contract and strict setting. For a shared database include `--shared` with the current operator policy. Restore any required `--catalog-webhooks` approval, receiver configuration and storage limits. The backup contains records and pinned definitions. Preserve the operator policy, startup configuration and receiver secrets separately. Protect both copies like the original.

Check the instance list, grants, pending work, retained history and next generated ID against a known checkpoint. Expired shared instances are removed before serving. Keep the prior file offline until the new copy is accepted. If recovery fails, restore the original inputs and use a fresh destination. To roll back, stop the new process before reopening the untouched original with its v0.9 executable. Later writes to the new copy do not transfer back.

See [offline operations](operations.md) for what each command checks and how shutdown affects pending deliveries.
