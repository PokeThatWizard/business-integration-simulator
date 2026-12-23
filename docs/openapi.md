# OpenAPI contracts

Use a local synthetic [OpenAPI document](../examples/reporting.openapi.yaml) to create a managed scenario or check requests against your existing behavior. The [walkthrough](../README.md#try-openapi-validation) exercises both modes. Keep credentials and client material out of these files. The generated document contains the original contract data, including examples and metadata.

## Import and edit

```sh
bis --import-openapi examples/reporting.openapi.yaml --output reporting.local.yaml
bis --config reporting.local.yaml
```

The importer writes pretty JSON, which the YAML loader accepts. The file contains a schema 2 scenario named `imported`, empty initial collections, a `contract` snapshot and editable `routes`. Paths and methods are sorted lexicographically. Each operation generates one unconditional rule named after its `operationId` when it is a valid simulator name, otherwise `operation-N` using one-based order. Duplicate operation IDs fail import.

The response uses the lowest explicit status (200–599), or 501 for a default-only response. For `application/json` it takes the media example, then the first named example in key order, then a schema example or the first schema `examples` item. Without one it returns an empty body. Statuses 204, 205 and 304 always have empty bodies. Selected examples containing `${` are rejected to prevent accidental template evaluation. Request examples remain in the snapshot. No workflow or authentication behavior is inferred.

The importer validates the entire generated scenario before creating a new file. Existing output paths are refused. To update the contract without losing edits, use `--update-openapi` to write a new compact JSON scenario or supply a different file for one process. Refresh preserves the parsed scenario except for `contract`, including custom routes, actions and order. The new snapshot must validate. Existing files are never overwritten. Review route coverage separately because refresh does not add or delete routes.

```sh
bis --config examples/reporting-workflow.yaml --update-openapi examples/reporting.openapi.yaml --output refreshed.local.yaml
bis --config reporting.local.yaml --openapi examples/reporting.openapi.yaml
bis --config examples/reporting-workflow.yaml --openapi examples/reporting.openapi.yaml --strict
```

An explicit `--openapi` takes precedence over the snapshot. It never writes the scenario. Neither an embedded nor an external contract changes the simulated paths or responses. A schema 2 or 3 scenario can omit the contract entirely. Schema 1 has no instance history and rejects contract attachment. Strict mode requires a contract.

## Supported subset

The importer targets a subset of [OpenAPI 3.0](https://spec.openapis.org/oas/v3.0.4.html) and [OpenAPI 3.1](https://spec.openapis.org/oas/v3.1.1.html). Use a separate specification linter for full standards conformance. The server does not apply security schemes, contact declared servers or fetch external documents.

| Area | Support |
| --- | --- |
| Document | Local UTF-8 YAML or JSON with `openapi` 3.0.x or 3.1.x, string `info.title` and `info.version`, and `paths`. Use the simulator's [YAML limits](configuration.md#schema-1). Quote status keys. |
| Routes | GET, POST, PUT, PATCH and DELETE. [Managed paths](configuration.md#schema-2) support eight named variables. Import retains the old `{id}` spelling for a single trailing variable. Other templates keep their names. Contract lookup compares method, literals and parameter positions. Diagnostics use declared OpenAPI names. Equivalent template shapes and equally specific ambiguous matches are rejected. |
| Parameters | Path-level and operation-level parameters use scalar schemas. Operations override matching path-level declarations. Path parameters are required. Query names are exact and headers are case-insensitive. Repeated scalar parameters and unreadable headers fail validation. Extra query and header names are ignored. Use single values, JSON spelling for numbers and booleans, and no explicit serialization options. Header declarations for Accept, Content-Type and Authorization are unsupported. |
| Request bodies | Optional or required `application/json` with an optional schema. A present body needs a matching Content-Type, optionally with parameters, and valid JSON. A body with no declared request body generates a warning. A missing body differs from JSON null. |
| Types | Explicit `object`, `array`, `string`, `number`, `integer` or `boolean`. Use `nullable` only with 3.0. Scalar enums contain 1–64 choices. Numeric comparisons use floating point for ranges. Use bounds within ±9,007,199,254,740,991. |
| Constraints | Nested `properties`, declared `required` names, boolean `additionalProperties`, array `items`, `minItems`, `maxItems`, `minLength`, `maxLength` in Unicode scalar values, `minimum` and `maximum`. Unknown request constraints, including patterns, formats, composition and unions, fail startup. |
| References | Direct local `#/components/<section>/<name>` references for schemas, parameters, request bodies, responses and selected named examples. No siblings, alias chains, external resolution or recursive request models. Only consumed references are resolved. |
| Limits | Input and generated files each fit 1 MiB. Up to 128 operations, 64 effective parameters per operation, 2,048 compiled schema nodes, 16 schema levels and 4 MiB of cumulative resolved component JSON. Parameter, property and component names use 1–64 ASCII letters, digits, hyphens, underscores or periods. |

## Validation and history

Create an instance and use its base path as in the [management API](management-api.md). Request validation runs after route lookup and input decoding. A route without a matching documented method and pattern produces `undocumented_operation`. Requests with no configured route retain their normal 404 or 405. Management requests and outbound notifications bypass validation.

**Default mode** preserves the configured response, fallback, counters and actions. Normal simulator failures still apply. For example, malformed JSON produces a warning but a static example can still respond. A rule requiring parsed JSON retains its normal 400 error.

**Strict mode** returns 422 `{"error":"contract_violation"}` on a warning before rule selection or mutation by that request. It consumes no route attempt, generated ID or scheduled work. It records the failure with a null rule. Real-time events already due can still run independently.

Read `GET /admin/v1/instances/{id}/interactions`. A violating entry includes up to 16 diagnostics like the following. Valid entries omit `warnings`.

```json
[
  {"location":"header.x-client","code":"required"},
  {"location":"body.parties","code":"maximum"}
]
```

Locations use declared parameter and property names and zero-based array indices. Unknown property names, actual values, raw URLs and headers are excluded. Checks visit path, query, header and body in that order. Fields are checked in name order. Codes include `required`, `type`, `enum`, `minimum`, `maximum`, `additional_property`, `media_type`, `invalid_json`, `invalid_parameter`, `unexpected_body` and `undocumented_operation`. Bounds on lengths and item counts use `minimum` and `maximum` too. After 65,536 schema and property visits, checking stops with `validation_limit`. The usual generation and history bounds apply.

## Response checks

Set `validate_responses: true` at the scenario root with an embedded or external OpenAPI contract. This is disabled by default. In the designer open **OpenAPI contract** and enable response validation for an embedded contract.

For each selected rule or configured fallback the simulator checks the actual rendered response. It selects the exact documented status, then `default`. An unknown status records `response.status` with `undocumented_status`. A response without `content` expects no body. Otherwise declare `application/json` content. The simulator requires a JSON body and checks any schema using the same supported subset as request bodies. Unsupported response schemas or media declarations without JSON fail compilation when enabled. Other media, response headers and examples are outside response checking.

Findings use `response.body` and declared property names. Request findings come first and both share the 16-warning limit. A malformed JSON fault records `invalid_json` for a documented status. Disconnects, built-in simulator errors and undocumented operations skip response checking. Even with `--strict`, response findings are advisory. A configured failure still reaches the integrator. See the [retry example](verification.md).
