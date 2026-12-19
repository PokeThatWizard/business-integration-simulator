# Schema 1 and HTTP behavior

Supply one UTF-8 YAML file with `bis --config <path>`. Restart to load edits. See the [complete reporting scenario](../examples/reporting.yaml) and [request examples](../README.md).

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

## Configuration fields

| Mapping | Required | Optional |
| --- | --- | --- |
| Scenario | Integer `schema_version: 1`, `name`, ordered `routes` | None |
| Route | `method`, `path`, ordered `rules` | `fallback` response |
| Rule | `name`, `actions` list | Signed 32-bit integer `priority` defaults to 0. Omit `when` for unconditional matching. |
| Condition | At least one of `headers`, `query`, `json` | Combine any of the three. |
| Action | `respond` response | Exactly one action per rule. |
| Response | Integer `status` from 200 to 599 | `json` payload. Omit for an empty body. Explicit `null` sends JSON null. Status 204, 205 and 304 forbid a body. |

- Names contain 1–64 ASCII letters, digits, hyphens or underscores. Rule names are unique within each route. Method/path pairs are unique within a file.
- Use one document. Unknown typed fields, duplicate mapping keys, anchors, aliases, merges, unsupported tags and invalid shapes fail before binding. Quote strings that resemble numbers, booleans or null. Use JSON-compatible body data. There is no expression evaluation or interpolation.
- Limits are 1 MiB per file, 1 MiB per incoming body, 64 levels of YAML nesting, 1–128 routes and 1–128 rules per route. The YAML library also enforces its parsing budgets.
- Responses with a JSON body use compact UTF-8 and `Content-Type: application/json`. The HTTP stack handles message framing. Custom response headers, templates, malformed payloads and special semantics for individual status codes beyond the documented body restrictions are outside v0.1.

## Matching

1. Match the method and path literally. Configure GET, POST, PUT, PATCH or DELETE. Use `/` or slash-separated nonempty segments containing ASCII letters, digits and `-_.~`. Exclude `.` and `..` segments. No trailing slash except root. The path excludes the query and undergoes no decoding, normalization or case folding.
2. Check higher priorities first. On ties check declaration order. Use the first matching rule. Diagnostics warn about shadowed rules, ties that can overlap and unreachable explicit fallbacks. Each rule receives at most one conflict warning.
3. All configured conditions must match. Extra headers and query parameters are ignored. Both maps must be nonempty when present. A required key must appear exactly once.
   - **Headers** use case-insensitive HTTP field names and case-sensitive string values. Use nonempty printable ASCII values without surrounding spaces. Values are compared after HTTP parsing. Comma lists stay intact.
   - **Query** uses case-sensitive, nonempty string keys and exact string values. Split on `&`, then the first `=`. A missing value means the empty string. Decode percent escapes as UTF-8 and `+` as space. Encode a literal plus as `%2B`. Repeated decoded keys cannot satisfy a condition.
   - **JSON** compares the entire parsed value using serde_json equality. Object key order and whitespace are irrelevant. Extra members, array order and JSON types matter. Integer and floating representations such as `1` and `1.0` differ. Avoid duplicate request object keys as the last value wins. Missing bodies do not match JSON null. If any rule on the route inspects JSON, every nonempty body must parse as JSON regardless of Content-Type. Other routes ignore body content after enforcing size limits.
4. If no rule matches, use the route's fallback or return the built-in 404. Built-in errors have the form `{"error":"no_matching_rule"}`.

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

The HTTP stack can reject malformed framing before dispatch. Invalid files and bind failures exit nonzero. Startup errors identify the file or address. Request diagnostics on stderr identify rule selection or failure and status without logging payloads, headers or query strings. There is no retained interaction history.
