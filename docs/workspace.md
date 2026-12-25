# Local workspaces

Start with a schema 2, 3 or 4 configuration. The startup scenario remains the default. A fresh workspace starts empty. Use trusted synthetic data and a loopback port. Local HTTP management has no authentication. The [optional AMQP socket](messaging.md) requires its own password. For managed access see [shared workspaces](shared.md). Catalog access exposes saved definitions, and dashboard inspection exposes full stored records.

For upgrades, follow the [offline backup and restore procedure](compatibility.md#upgrade-a-v09-reporting-database). Stop the active server first.

## Run a saved scenario

From the repository or an extracted binary directory, run the following command. Substitute `.\bis.exe` on Windows or `cargo run --locked --` when building from source.

```sh
./bis --config examples/reporting-workflow.yaml --database reports.sqlite --dashboard --history-limit 100 --history-ttl-seconds 86400
```

Open the [designer](http://127.0.0.1:8080/dashboard/designer). Choose **Regulatory reporting**, name the copy `receipts` and choose **Save & run**. Copy its instance URL. For instance 1 submit a held report with the following command.

```sh
curl -i -H "Content-Type: application/json" -d "{}" "http://127.0.0.1:8080/instances/1/reports?outcome=hold"
```

Expect 201 and reference `1`. Stop the process and repeat the startup command with identical inputs. Open the [dashboard](http://127.0.0.1:8080/dashboard). The instance still has one pending event at virtual time zero. Advance 5000 ms, then trigger **accept** for key **1**. The report shows two accepted receipts. Filter for `technical`, download **JSON** or **CSV**, then clear history. Verify the record remains. The next request continues the sequence.

## Catalog API

Use `--catalog` for headless management. The dashboard enables the same endpoints automatically. To reproduce the API example start a fresh workspace using `./bis --config examples/reporting-stateful.yaml --catalog`. Use Bash or supply the equivalent JSON body in your HTTP client.

```sh
base=http://127.0.0.1:8080/admin/v1
curl -i -X PUT --data-binary @examples/reporting-workflow.yaml "$base/scenarios/reporting-workflow/0"
curl -i "$base/scenarios"
curl -i -H 'Content-Type: application/json' -d '{"scenario":"reporting-workflow","revision":1}' "$base/instances"
curl -i -X DELETE "$base/scenarios/reporting-workflow/1"
curl -i "$base/instances/1"
```

The save and launch each return 201. The saved definition disappears after the 204 delete. The last call still returns a workflow summary with revision 1. Use the actual revision returned by each save.

| Request under `/admin/v1` | Result |
| --- | --- |
| `GET /workspace` | Startup name in `startup` and a `persistent` boolean. |
| `GET /scenarios` | Current entries in name order. Each has a case-sensitive `name` and a numeric `revision`. |
| `GET /scenarios/{name}` | Current `revision`, normalized JSON string `document` and validation `warnings`. |
| `PUT /scenarios/{name}/0` | Create from a raw UTF-8 YAML or JSON scenario. Returns 201 and the saved name and revision. |
| `PUT /scenarios/{name}/{revision}` | Replace that revision. Returns 200 with a new revision. |
| `DELETE /scenarios/{name}/{revision}` | Remove the current definition, returning 204. |
| `POST /instances` | Pass the exact saved pair as `{"scenario":"receipts","revision":1}`. Omit the body to select the startup file even if names coincide. |

Up to 32 entries can coexist with the startup file. Revisions increase across the workspace, including after deletion. Only the current revision is available for new launches. An instance keeps its own definition through edits, reset, deletion of the catalog entry and recovery. Static scenarios also use the instance prefix when launched this way. The [32 live instance limit](management-api.md) still applies.

Save uses the [designer validation and size limits](designer.md#designer-api). The document name must match the path. Only the startup definition receives an external `--openapi` override. With `--strict`, each saved definition needs an embedded contract. The server rejects catalog webhooks unless explicitly started with `--catalog-webhooks`. That flag enables catalog access and permits callers to configure outbound requests to supported local endpoints or, in shared mode, approved HTTPS destinations. Use only with trusted callers and receivers. Retain the flag for recovery while any saved or pinned definition needs it.

Expect 400 for an invalid revision or mismatched name, 404 for a missing scenario, 409 for `revision_conflict` or `catalog_limit`, 422 for rejected documents and 503 for a busy validator. On conflict, reopen the current entry and review changes or save a copy under another name.

## History

Each instance keeps the latest 256 entries by default. Set `--history-limit` to 1 through 1024. Optional `--history-ttl-seconds` takes a positive 32-bit unsigned integer. Entries expire at that age in wall time, including downtime. Pruning runs on access or mutation. Expiration is independent of virtual time. A tighter limit can permanently discard entries when next accessed.

The dashboard filter applies to the visible table. Search by method, route pattern, rule, status, outcome, correlation ID, warning or `generation 1`. Downloads and clearing cover **all retained entries for the selected instance**, including earlier generations. [History fields](management-api.md) exclude payloads, record keys captured from paths, query strings and headers. Names, route patterns, method and warning locations remain visible. Review metadata before sharing. CSV uses quoted cells, doubled quotes, empty optional values and a JSON warnings column. Formula-like cells receive an apostrophe. JSON retains the original metadata.

## Storage and recovery

- Without `--database`, state lasts for this process only. With it, one process exclusively owns a local SQLite file. Give it a writable directory. Keep the unencrypted database and journal private. They can contain source documents, contracts and all stored values. Logical deletion and age limits do not guarantee physical erasure.
- Restart with exactly the same startup text, external contract text and strict setting. Even whitespace changes matter. A locked, incompatible or invalid workspace fails startup. For a different configuration use a new file. Stop the server before backing up the directory. Use local storage with SQLite locking.
- Successful writes commit before responding. Recovery includes active IDs, generations, counters, generated keys, records, history and scheduled events ordered by deadline then insertion. Virtual time resumes exactly. Real time resumes from the last committed elapsed value. Unobserved elapsed time and downtime do not advance it. Timers resume after binding. Reset cancels queued events. Already dispatched callbacks cannot be recalled.
- Outbound callbacks wait for the local commit. Delivery and its result are best effort. A crash can lose a callback or its history result. Startup never resends past attempts. A lost HTTP response may still correspond to a committed operation. Inspect before retrying.
- `--database-limit-mib` caps the main file at 512 MiB by default, configurable from 1 to 4096. Leave extra space for the journal and replacement pages. HTTP 507 `storage_failed` rolls back the affected operation. Check free space and permissions, or restart with a larger limit. A real-time job whose commit fails stays queued for retry. This single-writer design favors local test runs over concurrent throughput.

## Docker volume

```sh
docker volume create bis-reports
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 --mount type=volume,source=bis-reports,target=/var/lib/bis ghcr.io/pokethatwizard/business-integration-simulator:1.0.0 --dashboard --config /etc/bis/workflow.yaml --database /var/lib/bis/reports.sqlite
```

Repeat the reporting exercise and run the same container command again after stopping it. The named volume survives container removal. The image prepares the mount directory for UID and GID 10001. A host bind mount must also grant that user write access.

## Project revisions

A [project upload](management-api.md#project-transfers) stores the complete project text, including script sources and synthetic fixtures, with a revision. Treat database files and backups accordingly. Instances retain their pinned revision. Recovery rechecks the lock, editable scenario and current transformation permissions. Retain the locally approved script files. A plain scenario PUT creates a scenario-only revision.
