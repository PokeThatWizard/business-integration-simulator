# Scenario designer

Run the [dashboard](../README.md#try-the-dashboard) with a schema 2, 3, 4 or 5 file and `--dashboard`. Open **Scenario designer** or visit [the designer](http://127.0.0.1:8080/dashboard/designer). Use a current Edge or Chrome browser with JSON source access and `JSON.rawJSON`. All assets are embedded. No JavaScript installation or internet connection is needed at runtime.

## Choose a starting point

- For [scripted fees](scripting.md), start with `--script examples/fees-v1.bis` and open [reporting-fees.yaml](../examples/reporting-fees.yaml) using **Open YAML or JSON**. Check **Transformations** for approved pins, input fields and outputs. Export preserves the pin. Copy approved sources separately using the filenames shown in the launch command.
- **Decode a reference** appears with `--allow-transform fixed_reference@1`. On schema 5 drafts open **Transformations** to inspect approved contracts and edit aliases as JSON. The export command includes each required version once. See [the reference walkthrough](transformations.md).
- **Data-driven reporting** starts a [schema 5 scenario](business-rules.md). Edit Boolean expressions in the conditions panel and use **derive** to bind calculated values. Enter JSON in expression and template fields. Quote exact amounts. Workflow supports optional messaging and loopback webhook data.
- **Reporting with messaging** starts a [schema 4 scenario](messaging.md). Under Workflow, edit the JSON for queues, exchanges, bindings and handlers or the selected event's publication. Export and validate the draft before starting an AMQP client. The operator sets credentials and the listener separately.

- **New scenario** creates a minimal editable endpoint in the selected schema. Choose the schema before creating a draft. There is no automatic conversion between schemas.
- **Open YAML or JSON** reads one valid scenario. **Import OpenAPI** uses the [same subset and importer as the CLI](openapi.md). Generated rules and the embedded request contract are independently editable.
- Each template opens a new copy. **New or import** returns to the library. **Resume draft** restores the current edits if you have not replaced them. A failed import keeps your draft.

| API name | Template | Exercise |
| --- | --- | --- |
| `references` | [Decode a reference](../examples/reporting-references.yaml) | Parse a reference and issue a receipt. Requires `fixed_reference@1`. |
| `rules` | [Data-driven reporting](../examples/reporting-rules.yaml) | Calculate an amount and compare the declared and actual party counts. |
| `messaging` | [Reporting with messaging](../examples/reporting-messaging.yaml) | Route receipts to two queues. |
| `reporting` | [Regulatory reporting](../examples/reporting-workflow.yaml) | Schedule two receipts, reject a report or hold it for manual release. |
| `static` | [REST responses](../examples/reporting.yaml) | Match an exact JSON body and vary results by header and query. |
| `stateful` | [Store and retrieve](../examples/reporting-stateful.yaml) | Generate a reference, store a record and query by key. |
| `async` | [Asynchronous jobs](../examples/async.yaml) | POST to `/jobs`, advance 1000 ms, then GET `/jobs/1` under the instance prefix. |
| `outage` | [Service outage](../examples/outage.yaml) | GET `/health` with and without `X-Test-Case: outage` for 503 and 200. |
| `resilience` | [Receipt retries](../examples/resilience.yaml) | Replay a lost acknowledgement, delayed retry, outage and malformed poll. [Verify the attempts](verification.md) from the dashboard. |
| `authentication` | [Mock authentication](../examples/authentication.yaml) | [Exercise issue, expiry, refresh and denied operations](shared.md#mock-authentication-walkthrough). |
| `webhook` | [Local webhook](../examples/webhook.yaml) | After export and startup, manually trigger `notify` for key `sample` to POST to a trusted receiver at `http://127.0.0.1:8123/notify`. In Docker this means the container itself. |

## Edit and run

1. Set the name, select an endpoint and edit the method and path. Add, remove or move endpoints and rules. Higher priority wins. Ties follow declaration order. Keep at least one route and one rule per route.
2. Add conditions as needed. Headers and query parameters are JSON maps of strings. Exact body matching distinguishes JSON null, an absent condition, integer 1 and decimal 1.0. Check the [matching rules](configuration.md#matching) for details.
3. For managed scenarios, **Initial data** holds named collections such as `{"items":{"sample":{"state":"pending"}}}`. Add actions to generate an ID, read or store records, and for schema 3 list or schedule. New actions go before the final response. Move producers before consumers. Use `${vars.id}` in a key field or `"${vars.id}"` inside JSON. Leave an optional body blank to omit it. Custom response headers are unsupported.
4. In schema 3 select **Workflow & events**. The map shows up to 128 connections in declaration order. Edit schedule delays and keys on the originating endpoint. Edit the clock, collection, guard, patch, manual trigger and loopback or [named HTTPS webhook](shared.md#https-webhooks) on the workflow panel. Renaming an event updates matching schedules. Removing an event leaves any dangling references visible for correction.
5. **Validate & preview** checks the entire scenario. Fix errors and review overlap, shadowing and unreachable fallback warnings. **Export JSON** validates again and opens the warning list before download when needed. The pretty preview and compact download represent the same data. The download uses the scenario name. Check the filename if your browser adds a suffix.
6. Start the download with `bis --config my-scenario.json --port 8081`. Add `--dashboard` for managed scenarios. Use the new port for requests. The existing process and instances stay unchanged. See [the reporting walkthrough](../README.md#design-a-reporting-scenario).

Use synthetic data in a trusted environment. Files are sent to the simulator for validation. No drafts are stored on the server. Closing or reloading the tab discards browser edits. The designer has no access to the launch file, external contract override or strict-mode options. Reapply any runtime flags when starting an export. JSON preserves supported values and list order. YAML comments, formatting and mapping presentation are not preserved.

## Match paths and simulate failures

In a managed endpoint use named segments such as `/institutions/{institution}/reports/{reference}`. Choose **Path parameters** to add exact conditions as a JSON object. Use the same names in whole references such as `"${request.path.reference}"`. In **respond**, enter a response delay or clear the JSON body and choose a fault. Select the blank option to remove a fault. The [configuration reference](configuration.md#response-faults) defines the limits. Under **OpenAPI contract**, enable advisory response validation for the embedded definition.

## Save and run

Choose **Save** for a new [catalog revision](workspace.md#catalog-api) or **Save & run** to save and launch it. If launch fails, the save may already have succeeded. Check the library before retrying. The editor indicates whether saves survive server exit. Export a file for a portable copy.

Use **New or import** to reopen a saved scenario with **Edit**, start a renamed copy with **Duplicate** or **Delete** the entry. Changing the name saves a new entry. A conflicting name or stale edit cannot overwrite another save. Reopen the current version or choose a distinct name. Existing instances keep their original definitions, including through reset.

## Designer API

These endpoints require the opt-in dashboard. Send the UTF-8 document as the entire request body. No filenames or paths are accepted. Document operations return 200 with a JSON object containing `document` (the complete runnable JSON **string**) and `warnings` (an array of strings). Save the decoded string directly to preserve numeric precision.

| Request | Input |
| --- | --- |
| `GET /admin/v1/designer/templates/{name}` | One of the names above, no body. |
| `GET /admin/v1/designer/transforms` | No body. Returns an array of approved contracts with `id`, `input` and `output`. Script entries also have `kind: script` and `input.fields`. Defaults to `[]`. |
| `POST /admin/v1/designer/validate` | A schema 1–5 YAML or JSON document. |
| `POST /admin/v1/designer/openapi` | A local OpenAPI document for generating a schema 2 scenario. |

The [loader limits](configuration.md#schema-1) apply. Input and exported document must each fit 1 MiB. Malformed UTF-8 or an unexpected GET body returns 400, an unknown operation 404, a wrong method 405 and excessive input 413. Unsupported fields, invalid documents and lossy conversions return 422 with `error: invalid_document` and a diagnostic `message`. Two concurrent validation jobs are permitted per server. Retry a 503 `designer_busy` after the active jobs finish. These operations never create instances, execute webhooks or consume simulation counters.

## Transfer a project

Use **Import project** to open a [BIS archive](projects.md#designer-and-docker) with the server's existing approvals. Edit the scenario, then **Save** for a complete catalog revision or **Export project** to download a checked archive with an updated lock. Supporting files stay with the draft. Recheck expectations with `bis test`. Use the source directory to edit scripts, fixtures and plans. A standalone managed draft can export a minimal project without tests if it needs no script file. **Export JSON** still exports the scenario alone.
