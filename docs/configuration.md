# Scenario configuration and HTTP behavior

Choose [schema 1](#schema-1) for static, direct URLs, [schema 2](#schema-2) for isolated instances, [schema 3](#schema-3) for workflows, [schema 4](messaging.md#schema-4) for messaging or [schema 5](business-rules.md) for business rules. Supply one UTF-8 YAML file with `bis --config <path>`. Restart to load edits. Schemas 2–5 accept an optional top-level `contract` containing a local [OpenAPI document](openapi.md). See the [complete reporting scenario](../examples/reporting.yaml) and [request examples](../README.md).

Run `bis --config FILE --validate` for [offline configuration checks](operations.md#offline-commands). Supply the same contract, policy and other validation options as the server.

For trusted local inspection of schemas 2–5, add `--dashboard` to the launch command. See the [snapshot and visibility contract](management-api.md#dashboard-inspection). This option exposes record contents and requires no configuration file changes.

```yaml
schema_version: 1
name: example
routes:
  - method: POST
    path: /check
    rules:
      - name: accepted
        priority: 10
        when:
          headers: { x-mode: strict }
          query: { client: "001" }
          json: { items: [1, 2] }
        actions:
          - respond: { status: 200, json: { ok: true } }
    fallback: { status: 422, json: { ok: false } }
```

This rule requires all three conditions. A POST to `/check?client=001` with `X-Mode: strict` and body `{"items":[1,2]}` matches. A request missing the header gets the configured 422 fallback.

The [scenario designer](designer.md) opens valid files in all three schemas and exports JSON that loads with the same command. Choose a schema when creating a draft. No new configuration keys are needed.

Schema 5 also accepts an optional `transforms` mapping of 1–32 aliases to exact [built-in versions](transformations.md) or [script pins](scripting.md). Each version needs an operator approval. Earlier schemas reject this field.

## Schema 1

| Mapping | Required | Optional |
| --- | --- | --- |
| Scenario | Integer `schema_version: 1`, `name`, ordered `routes` | None |
| Route | `method`, `path`, ordered `rules` | `fallback` response |
| Rule | `name`, `actions` list | Signed 32-bit integer `priority` defaults to 0. Omit `when` for unconditional matching. |
| Condition | At least one of `headers`, `query`, `json` | Combine any of the three. |
| Action | `respond` response | Exactly one action per rule. |
| Response | Integer `status` from 200 to 599 | `json` payload and [response faults](#response-faults). Omit both body and fault for an empty body. Explicit `null` sends JSON null. Status 204, 205 and 304 forbid a body. |

- Names contain 1–64 ASCII letters, digits, hyphens or underscores. Rule names are unique within each route. Method/path pairs are unique within a file.
- Use one document. Unknown typed fields, duplicate mapping keys, anchors, aliases, merges, unsupported tags and invalid shapes fail before binding. Quote strings that resemble numbers, booleans or null. Use JSON-compatible body data. There is no expression evaluation or interpolation.
- Limits are 1 MiB per file, 1 MiB per incoming body, 64 levels of YAML nesting, 1–128 routes and 1–128 rules per route. The YAML library also enforces its parsing budgets.
- Responses with a JSON body use compact UTF-8 and `Content-Type: application/json`. The HTTP stack handles message framing. Custom response headers, arbitrary malformed payloads and special semantics for individual status codes beyond the documented body restrictions are unsupported.

## Matching

1. Match the method and literal path segments exactly. [Managed routes](#schema-2) can capture variables. Configure GET, POST, PUT, PATCH or DELETE. Use `/` or slash-separated nonempty segments containing ASCII letters, digits and `-_.~`. Exclude `.` and `..` segments. No trailing slash except root. The path excludes the query and undergoes no decoding, normalization or case folding.
2. Check higher priorities first. On ties check declaration order. Use the first matching rule. Diagnostics warn about shadowed rules, ties that can overlap and unreachable explicit fallbacks. Each rule receives at most one conflict warning.
3. All configured conditions must match. Extra headers and query parameters are ignored. Both maps must be nonempty when present. A required key must appear exactly once.
   - **Headers** use case-insensitive HTTP field names and case-sensitive string values. Use nonempty printable ASCII values without surrounding spaces. Values are compared after HTTP parsing. Comma lists stay intact.
   - **Query** uses case-sensitive, nonempty string keys and exact string values. Split on `&`, then the first `=`. A missing value means the empty string. Decode percent escapes as UTF-8 and `+` as space. Encode a literal plus as `%2B`. Repeated decoded keys cannot satisfy a condition.
   - **JSON** compares the entire parsed value using serde_json equality. Object key order and whitespace are irrelevant. Extra members, array order and JSON types matter. Integer and floating representations such as `1` and `1.0` differ. Avoid duplicate request object keys as the last value wins. Missing bodies do not match JSON null. If any rule on the route inspects JSON, every nonempty body must parse as JSON regardless of Content-Type. Other routes ignore body content after enforcing size limits.
4. If no rule matches, use the route's fallback or return the built-in 404. Built-in errors have the form `{"error":"no_matching_rule"}`.

## Response faults

Use these optional fields in `respond` or `fallback` in any schema. A status is always required.

| Field | Behavior |
| --- | --- |
| `delay_ms` | Integer 0–30000, default zero. Wait in real time before sending the reply, including a configured fault. Choose a delay beyond your client's deadline to test timeouts. |
| `fault: disconnect` | Abort the HTTP/1 response body. The client can observe a dropped connection or an incomplete transfer. The presence of headers and the exact client error depend on transport buffering. |
| `fault: malformed_json` | Send a single opening brace as `application/json` with the configured status. |

Omit `json` when selecting a fault. Statuses 204, 205 and 304 prohibit a fault. At most 64 requests across routes that can delay may hold a delay slot per server. The server reserves a slot before rule selection. Excess requests return 503 `delay_limit` without consuming an attempt or staging actions.

In managed mode the status and decision enter history before the delay or network effect. The outcome records the fault name, or `delayed` for a normal delayed reply. Reset cannot recall a committed reply. A failed storage commit returns the normal storage error and suppresses the effect. Use [schema 3](#schema-3) request numbers to select repeatable failure attempts. See [receipt retries](verification.md).

## Failures and diagnostics

| HTTP status | Code | When |
| --- | --- | --- |
| 413 | `body_too_large` | Fixed-length or streamed body exceeds the limit, checked before routing. |
| 400 | `invalid_body` | Body read failure when a reply is possible. |
| 404 | `route_not_found` | Unknown path. |
| 405 | `method_not_allowed` | Known path, wrong method. `Allow` lists configured methods alphabetically. No automatic GET rule for HEAD. HEAD sends no response body. |
| 400 | `invalid_query` | Invalid percent escape or decoded UTF-8 on a known route. |
| 400 | `invalid_json` | Nonempty body fails required JSON parsing. |
| 404 | `no_matching_rule` | No winning rule or explicit fallback. |
| 422 | `contract_violation` | Strict OpenAPI validation found a violation on a configured route. See [warnings](openapi.md#validation-and-history). |

The HTTP stack can reject malformed framing before dispatch. Invalid files and bind failures exit nonzero. Startup errors identify the file or address. Request diagnostics on stderr identify rule selection or failure and status without logging payloads, headers or query strings. Schema 2 and 3 instances retain interaction history.

## Schema 2

Use `schema_version: 2` and add a required `initial_data` mapping to enable [managed instances](management-api.md). The routes, conditions, response fields and matching precedence described above still apply with the extensions below. Serve the [full stateful example](../examples/reporting-stateful.yaml) with the [quick start](../README.md#try-isolated-reporting-instances).

- Declare up to 128 named collections. Each is a mapping of record keys to JSON values. Use `initial_data: {}` for none or `initial_data: { reports: {} }` for one empty collection. Quote numeric-looking keys. Initial values are literal. Creation and reset copy this snapshot.
- Each instance has its own data and deterministic ID sequence. Managed paths are at most 512 bytes. Use up to eight distinct whole-segment variables, for example `/institutions/{institution}/reports/{reference}`. Names contain 1–64 ASCII letters, digits or `-_.`. Each variable captures one key. The key must contain 1–128 ASCII letters, digits or `-_.~` and cannot be `.` or `..`. The same restriction applies to record keys. No percent decoding. For a given method the matching route with the fewest variables wins. Overlapping routes with the same number of variables fail startup. A winning route never falls through to another route. Use `when: { path: { institution: ACME } }` to require exact captured strings. Supply a nonempty map of declared variables.
- Execute 1–16 ordered actions per rule. Require one final `respond`. Earlier actions can use the following forms. Each `as` name follows the rule name syntax and can be bound once per rule.

| Action | Required parameters | Result |
| --- | --- | --- |
| `generate_id` | `as` | Bind the next decimal string starting at `"1"`, skipping existing keys across collections. |
| `store` | `collection`, `key`, `value` | Insert or replace a JSON record. Subsequent actions see the staged value. |
| `retrieve` | `collection`, `key`, `as` | Bind a stored JSON value. A missing record fails with 404. |
| `respond` | `status`, optional `json` | Render the reply and commit the sequence. A configured 4xx or 5xx still commits a successful action sequence. |

Use references as entire scalar values in `key`, `value` or response `json`, including nested JSON values. Object keys and route fallbacks are literal. References do not interpolate into larger strings. Substituted values are never reinterpreted as templates.

| Reference | Meaning |
| --- | --- |
| `"${request.body}"` | Complete parsed request JSON, including explicit null. When any rule uses this reference the route parses nonempty bodies as JSON. Reading an absent body yields 400 `missing_json`. |
| `"${request.path.id}"` | Captured string for `{id}`. Replace `id` with any declared variable, for example `${request.path.reference}`. |
| `"${vars.name}"` | A variable bound by an earlier action. JSON types are preserved. |

Unknown collections, invalid references, incompatible paths and invalid action order fail at startup. Runtime failures leave records and generated IDs unchanged. Invalid dynamic keys give 422 `invalid_record_key`, missing records give 404 `record_not_found`, and excessive JSON expansion gives 422 `expanded_json_limit`. Each rendered value is limited to 1 MiB and must fit the JSON decoder's nesting limit. Retrieved values have a combined 4 MiB read budget per execution. Each instance holds at most 1,024 records and 4 MiB of compact JSON values across collections. Exceeding storage capacity returns 507 `instance_capacity`.

## Schema 3

Use `schema_version: 3` with the schema 2 fields including `initial_data`. Add one required `workflow` mapping. See the [complete reporting workflow](../examples/reporting-workflow.yaml), [walkthrough](../README.md#try-a-reporting-workflow) and [controls](management-api.md#workflow-controls). There are no changes to schemas 1 and 2.

```yaml
workflow:
  clock: virtual
  events:
    finish:
      collection: jobs
      when: { state: pending }
      set: { state: complete }
      manual: true
      webhook: http://127.0.0.1:8123/notify
```

Declare 1–128 named events. Event names follow the rule name syntax. Each event must reference an existing collection. Each event targets the key supplied by the schedule or control. At execution, read the current JSON object at that key. Optional `when` requires all listed top-level fields to exist and equal the supplied JSON values. Apply the nonempty `set` mapping as one shallow update, preserving other fields. Both maps use literal JSON and nonempty field names. A nested object replaces the entire previous field. Omit `manual` or set it to false to disallow triggering through the API. Scheduled events are independent of this flag.

### Actions and conditions

| Form | Behavior |
| --- | --- |
| `schedule: { event: finish, key: "${vars.id}", after_ms: 5000 }` | Queue an event at a positive integer delay from the current workflow time. Use a valid literal key or schema 2 key reference. The key is captured now. The record is read at execution. |
| `list: { collection: jobs, as: all }` | Bind an object mapping all keys to their records in lexicographic key order. Use `json: "${vars.all}"` to return a batch. The existing read and response limits apply. |
| `when: { request_number: 1 }` | Match exactly the first normalized request to this route in this instance. Use a positive integer. All captured IDs on one route share a counter. |
| `when: { record: { collection: jobs, key: "${request.path.id}", field: state, equals: complete } }` | Match an existing top-level field by exact JSON equality. Use a literal key or any named capture. Missing records or fields do not match, including when comparing with null. |

Combine conditions under one rule's `when`. Existing priority and tie-breaking rules apply. Count once after successful routing and input normalization, before selection. Fallbacks and action failures consume that attempt. Malformed input rejected during normalization does not. Counter state resets with the instance.

### Clock and failure behavior

Use `clock: virtual` to start at zero and move only through the controls API. Use `clock: real` to measure monotonic elapsed milliseconds from creation or reset. A background timer wakes for due work even without incoming requests. Due events also run before the next simulation decision. Workflow time does not control the integrator's polling interval.

Events run in ascending deadline order, then insertion order. A large advance visits every due deadline before reaching its target. A reset discards the old queue. Events cannot schedule additional work. Each instance holds up to 256 pending events. Overflow returns 507 `event_limit`. Millisecond values and counters are unsigned 64-bit integers. Clock addition overflow returns 422 `clock_overflow`. Schedule failures roll back every action in that rule, including earlier schedules, writes and generated IDs.

A scheduled event that fails consumes its queue entry and records the error. Other events continue. Missing records produce 404 `record_not_found`, non-object values 422 `record_not_object`, unmet guards 409 `condition_failed`. Existing storage limits apply. No webhook is emitted for a failed event.

### Local webhooks

For [shared HTTPS delivery](shared.md#https-webhooks), use a named target such as `webhook: "destination:receipts"`. The server validates named targets against the operator policy. In local mode optionally supply a fixed `webhook` per event. Only `http://127.0.0.1:PORT/path` is supported, with an explicit positive port, a path of up to 512 bytes starting with a single slash, and no credentials, query, fragment or redirects. Only use a trusted receiver. In Docker, loopback is inside the container's network namespace. The reporting scenarios omit webhooks.

After an event succeeds, the simulator queues one JSON POST. A sample payload follows.

```json
{"instance_id":1,"generation":0,"event":"finish","key":"1","time_ms":5000}
```

The key identifies the affected record. Keep it synthetic. Headers, trade data and stored objects are excluded. Each instance delivers in order with one in-flight request, 64 queued notifications and a two-second real-time deadline per attempt through receipt of response headers. A 2xx is success. Other statuses, timeouts, connection failures and full queues are recorded without retries or rollback. Reset and deletion cancel queued work and stop the worker. A receiver may already have observed an in-flight POST. Use the generation to distinguish it.

## Project configuration

The optional [format 1 manifest](projects.md#format-1) references a single schema 2–5 file. Project version, scenario schema and transformation versions are independent. Project validation checks declared resources before constructing the same scenario used by the single-file server.
