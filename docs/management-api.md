# Management API v1

Start `bis` with [schema 2](configuration.md#schema-2), [schema 3](configuration.md#schema-3), [schema 4](messaging.md) or [schema 5](business-rules.md) to enable this API. The startup file supplies the default scenario. A new workspace starts with no instances. Without [shared mode](shared.md#account-policy) the API has no authentication. See [workspaces](workspace.md) for optional persistence and the scenario catalog. Use only in trusted local or isolated CI environments. In default local mode anyone with network access can manage instances.

For stable behavior and upgrades see the [1.x compatibility policy](compatibility.md). With `--metrics`, `GET /admin/v1/metrics` returns [aggregate metrics](operations.md#diagnostics) in Prometheus text format. Shared mode requires an administrator key.

## Operations

Schema 4 adds [message inspection, controls and queue verification](messaging.md#inspect-and-control) at the instance paths `/messages` and `/verify-messages`. Dashboard snapshots include the message view.

| Request | Successful result |
| --- | --- |
| `POST /admin/v1/instances` | 201 with a new summary. Send no body, `{}` or `{"scenario":"reporting-stateful"}` using the loaded scenario name. To launch a [catalog revision](workspace.md#catalog-api) include both `scenario` and `revision`. |
| `GET /admin/v1/instances` | 200 with an array of summaries ordered by numeric ID. Concurrent changes may appear between individual summaries. |
| `GET /admin/v1/instances/{id}` | 200 with the current summary. |
| `POST /admin/v1/instances/{id}/reset` | 200 with the restored summary and incremented generation. |
| `GET /admin/v1/instances/{id}/snapshot` | 200 with a consistent inspection view when `--dashboard` is enabled. |
| `GET /admin/v1/instances/{id}/interactions` | 200 with the retained entries in ascending sequence order, default 256. |
| `GET /admin/v1/instances/{id}/interactions.json` or `.csv` | 200 with a [redacted download](workspace.md#history), oldest first. |
| `DELETE /admin/v1/instances/{id}/interactions` | 204 clears history and preserves the sequence and records. |
| `POST /admin/v1/instances/{id}/verify` | 200 with [ordered assertion results](verification.md#plan-and-result). Check the `passed` boolean. Invalid plans return 400 and incomplete coverage returns 409. |
| `DELETE /admin/v1/instances/{id}` | 204 with no body. Releases records and history. |

Creation, verification and workflow controls accept bodies. IDs are positive decimal integers with no leading zeros. IDs increase within the workspace and survive restart when persisted. Catalog instance summaries include the pinned numeric revision. A fresh [reporting instance](../examples/reporting-stateful.yaml) has one seed record.

```json
{"scenario":"reporting-stateful","id":1,"base_path":"/instances/1","generation":0,"records":1,"interactions":0}
```

Append `base_path` to the server origin to get the integration base URL. For example, submit at `POST /instances/1/reports`, then use the returned reference in `GET /instances/1/reports/1`. Record contents are available through scenario routes. The management summary reports counts.

## Dashboard inspection

The same flag exposes the [designer API](designer.md#designer-api). Designer requests leave the instance registry unchanged. Use `GET /admin/v1/designer/transforms` to discover the approved [built-ins](transformations.md) and [script interfaces](scripting.md). Script files and local paths stay on the host.

Follow the [dashboard walkthrough](../README.md#try-the-dashboard) and open `/dashboard`. The assets and snapshot return 404 on managed servers without the flag. Schema 1 rejects it before binding.

`GET /admin/v1/instances/{id}/snapshot` takes no body. A new workflow instance returns a view like this.

```json
{
  "summary": {
    "scenario":"reporting-workflow","id":1,"base_path":"/instances/1",
    "generation":0,"records":0,"interactions":0,
    "workflow":{"clock":"virtual","now_ms":0,"pending":0}
  },
  "collections":{"reports":{}},
  "manual_events":{"accept":"reports"},
  "history":[]
}
```

- Each collection maps keys to **compact JSON strings**. For example, a stored object appears as `{"reports":{"1":"{\"status\":\"PENDING\"}"}}`. The dashboard displays this exact text to preserve numeric precision. A program can parse each value separately. Storage limits remain [unchanged](configuration.md#schema-2).
- Only events with `manual: true` appear, mapped to their target collection. Runtime guards still apply. The browser accepts whole-number advances through 9007199254740991 ms on virtual clocks. Use the API for larger values. Schema 2 omits workflow information and has no manual events.
- Summary, records and bounded ascending history share a single observation after real-clock synchronization. Inspection cannot consume a rule attempt or advance virtual time. The dashboard lists newest entries first and labels generations. External activity requires **Refresh**. A command admitted after reset acts on the current generation.
- The response uses `Cache-Control: no-store`. Stored values and keys are **unredacted**. Without shared mode anyone reaching this process can inspect them. Restrict access to trusted synthetic workloads. History keeps the same redaction rules with or without the flag.

## Isolation and evidence

State changes and history append are serialized per instance. A failed action commits no writes or generated IDs. A reset restores seed data and generated IDs while preserving the instance ID and history. Requests admitted before a reset but still reading input cannot modify the new generation. A response committed just before reset may finish arriving afterwards.

The summary's `interactions` counts all recorded entries since creation, including entries later evicted. History includes matches, configured fallbacks, malformed input and failed actions. A record for a successful submission looks like this.

```json
{
  "correlation_id": "1-1",
  "instance_id": 1,
  "generation": 0,
  "sequence": 1,
  "timestamp_ms": 1800000000000,
  "method": "POST",
  "route": "/reports",
  "rule": "submit",
  "status": 201,
  "outcome": "respond"
}
```

Use `sequence` for ordering. The Unix timestamp in milliseconds is diagnostic. The correlation ID combines the instance and sequence numbers. The method is capped at 32 characters. Route and rule are null when unavailable. The route is the configured pattern, excluding captured values. For simulation requests, outcome is `respond`, `fallback`, `delayed`, `disconnect`, `malformed_json` or the error code. See [response faults](configuration.md#response-faults) for the distinction between committed status and delivery. Raw payloads, query strings and headers are omitted. Startup configuration warnings go to stderr. Management calls themselves, requests for missing instances, obsolete generation attempts and transport failures before dispatch do not enter history.

### Request contract warnings

Managed simulations can attach an [OpenAPI request contract](openapi.md). Optional [response checks](openapi.md#response-checks) use the same history entry. A violating entry adds a `warnings` array of location and code pairs. Advisory mode records the configured result as usual. In strict mode the entry has status 422, outcome `contract_violation` and a null rule. Valid requests omit this field. Control calls and event history do not undergo request validation.

## Errors

Errors use JSON such as `{"error":"instance_not_found"}`. Unsupported methods return 405 and an Allow header. The [HTTP and action errors](configuration.md) also apply to simulation requests.

| Status | Error | Meaning |
| --- | --- | --- |
| 400 | `invalid_scenario`, `invalid_json`, `unexpected_body` | The creation body is unsupported, the JSON is malformed or an operation received a forbidden body. |
| 404 | `instance_not_found` | The ID is invalid, missing or deleted. |
| 404 | `route_not_found` | Unknown path or missing instance prefix. |
| 507 | `storage_failed` | Local checkpoint failed. Follow the [recovery steps](workspace.md#storage-and-recovery). |
| 409 | `instance_limit` | The process has 32 live instances. Delete one before creating another. |
| 409 | `instance_reset` | A reset invalidated a pending simulation request. |
| 413 | `body_too_large` | Body exceeds 1 MiB. |
| 507 | `sequence_exhausted` | An instance, interaction or generation counter cannot advance. |

## Workflow controls

With [schema 3](configuration.md#schema-3), summaries include `"workflow":{"clock":"virtual","now_ms":0,"pending":0}`. Pending counts scheduled events. Send a single JSON object to `POST /admin/v1/instances/{id}/controls`. Success returns 200 with the updated summary. Inspect history for individual scheduled outcomes.

| Body | Effect |
| --- | --- |
| `{"advance_ms":15000}` | Advance the virtual clock by 15 seconds and apply all events due through the new time. Zero is valid. |
| `{"trigger":"accept","key":"3"}` | Immediately run a named event with `manual: true` on one record. Other pending events stay queued. Guards still apply. |

Invalid controls return 400 `invalid_control`. Unknown or non-manual events return 404 `event_not_found`. Advancing a real clock returns 409 `real_clock`. Invalid keys or clock overflow return 422. Manual execution reports event failures directly. Controls acquire a generation ticket before reading input. A concurrent reset can invalidate them with 409 `instance_reset`.

Schema 3 history adds `time_ms` for elapsed workflow time. Event and webhook entries use the event time, set `route` to null and identify the event in `rule`. The `method` field uses `EVENT` for updates and `WEBHOOK` for delivery results. Successful updates report 200 `applied`. Delivery uses the receiver's HTTP status with `delivered` or `webhook_rejected`, or a local 502 `webhook_failed`, 503 `webhook_queue_full` or 504 `webhook_timeout`. Completion order relative to other requests depends on network timing. A reset clears pending jobs, counters and clock while retaining bounded history. A late delivery result cannot enter the new generation.

See [shared mode](shared.md) for session, audit, reader grants, role requirements, expiry, 401, 403 and 429 errors and manual redelivery. Shared summaries include `access` with owner, readers and expiry. A retained failed notice sets `redeliverable` to true. [HTTPS retries](shared.md#https-webhooks) use the same history stream.

## Project transfers

With the dashboard enabled, designer permissions apply to both operations. See [format 1](projects.md#format-1) for paths, approvals and limits.

| POST under `/admin/v1/designer/` | Input | Success |
| --- | --- | --- |
| `project-import` | Raw canonical .bisproj bytes | 200 JSON with scenario JSON string `document`, `warnings` and `project` mapping paths to text |
| `project-export` | JSON with edited `document` string and optional unchanged `project` map | 200 `application/zip` with a refreshed lock |

A missing project map creates a minimal scenario-only project. Neither operation executes tests or supplies approvals. Invalid transfers return 422 `invalid_project`. Existing body, concurrency and access limits apply. The [catalog](workspace.md#catalog-api) also accepts raw project bytes on revision PUT. GET of a saved project includes the resource map alongside the editable scenario.
