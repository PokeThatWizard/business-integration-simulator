# Operating BIS

## Local messaging

See [AMQP connection settings](messaging.md#connection-settings) for loopback credentials and container isolation. Shut down consumers before stopping the server. HTTP drain does not wait for AMQP acknowledgements. Recoverable unsettled deliveries can repeat on reconnect. Use a protected SQLite volume for durable queues.

## Transformation approvals

Use `bis --list-transforms` to inspect bundled versions. Pass [explicit approvals](transformations.md#failures-and-upgrades) for the startup scenario and all saved and active revisions when starting, backing up or restoring the workspace. Keep these flags in operator configuration. Supply each [script file](scripting.md) with a separate `--script FILE`. BIS reads the file at startup. Preserve the source snapshots separately from SQLite backups.

## Offline commands

Run `bis --help` for option syntax. Offline commands never bind a listener or start workers.

- `bis --config FILE --validate` checks parsing, rules, contracts, workflow references, shared policy and approved destinations. Supply the intended runtime options. Warnings are printed and a valid configuration exits 0. No database is opened, created or checked. Validation cannot prove that a port, database or receiver is available.
- `bis --config FILE --database SOURCE --backup-to NEW` creates an offline SQLite snapshot. Stop BIS first. A missing, locked, oversized or incompatible source fails. The source opens read-only.
- `bis --config FILE --database BACKUP --restore-to NEW` uses the same verified copy path. It checks SQLite integrity, startup identity, saved definitions and instance recovery before publishing the new file. Both operations require a fresh destination in an operator-controlled directory without existing SQLite sidecars. Leave room for the staging copy. Keep the original until the [upgrade checks](compatibility.md#upgrade-a-v09-reporting-database) pass.

## Shutdown

Ctrl+C or Unix SIGTERM stops accepting connections and gives admitted HTTP requests up to eight seconds to finish. A drain timeout exits with an error. Allow more than eight seconds before a supervisor force-stops the process. A stalled body or delayed response may be interrupted. A client timeout cannot establish whether a submission committed. Inspect history before retrying.

A persistent run recovers the last committed checkpoint and its pending scheduled events. In-memory state ends with the process. Pending webhook deliveries, manual retry state, rate windows, audit records and diagnostic queues are volatile. A receiver may already have seen a request.

## Diagnostics

Add `--json-logs` for newline-delimited HTTP and committed interaction diagnostics on stderr. Startup messages and fatal errors can still be plain text. The process uses a bounded queue of 1,024 lines. A saturated queue drops diagnostic lines. Log delivery is best effort. Use retained interactions for verification.

In managed scenarios, match `instance_id`, `generation` and `origin_sequence` to follow a submission through a scheduled event and a webhook. Each entry has its own `sequence`. A manual event or a job recovered without origin metadata starts a new chain at the event. The separate HTTP summary counts completed handler responses, including management calls. Diagnostics omit raw paths, record keys, bodies and credentials.

Enable `--metrics` on a schema 2 or 3 workspace and request `GET /admin/v1/metrics`. Shared mode requires an administrator key. In local mode anyone with network access can read enabled metrics. The endpoint returns [Prometheus text format 0.0.4](https://prometheus.io/docs/instrumenting/exposition_formats/) with no labels. Reading it does not advance clocks or consume simulated attempts.

| Metric | Meaning |
| --- | --- |
| `bis_http_requests_total` | Completed HTTP handlers, including prior scrapes, probes and management calls |
| `bis_http_errors_total` | Handler responses with status 400 or above, including intentional simulated failures |
| `bis_webhook_retries_total` | Committed retry decisions, including retries later canceled |
| `bis_log_dropped_total` | Diagnostic lines rejected by the bounded queue |
| `bis_active_instances` | Current unexpired instances |
| `bis_pending_events` | Scheduled events awaiting execution |
| `bis_queued_webhooks` | Waiting notices, excluding an in-flight delivery |

Counters start at zero on restart. Gauges sample individual instances during collection. Scrapes do not guarantee a single instant across all instances.

## Deployment checklist

- [ ] Use synthetic data. Keep unauthenticated runs on loopback. For shared access use a dedicated origin, a TLS reverse proxy, connection limits and a private listener. Block direct access around the proxy. See the [OWASP REST guidance](https://cheatsheetseries.owasp.org/cheatsheets/REST_Security_Cheat_Sheet.html).
- [ ] Protect the [shared policy](shared.md#account-policy) and provision separate generated keys. Test a denied request, grant and revoke reader access, then rehearse key rotation and restart. Keep secrets out of logs, URLs and scenario files.
- [ ] Limit instances, request rates, lifetime, retained interactions and database growth. Monitor disk space and ensure a reliable system clock. Protect enabled metrics and restrict inspection of full snapshots.
- [ ] Run one process per SQLite file. Grant write access only to the intended service account. Back up into a private directory and verify restoration to a fresh file. The container runs as UID 10001.
- [ ] Permit only required [HTTPS receivers](shared.md#https-webhooks). Review their pinned address, TLS identity, credential source and egress restrictions. Test exhaustion and cancellation. Keep catalog callbacks disabled unless required.
- [ ] Verify readiness and an actual synthetic submission and poll. Rehearse shutdown, restart, pending event recovery and rollback before admitting other users.

## Portable projects

[Offline replay](projects.md) needs no credentials, database or listener. Review all files and verify the sender before approving script IDs. Projects saved to a catalog become part of local storage and backups. Keep the approved source files available for [recovery](workspace.md#project-revisions).
