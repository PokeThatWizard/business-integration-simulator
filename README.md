# Business Integration Simulator

Business Integration Simulator v1.5.0 lets you test an integrator against a local HTTP service without external credentials. Build scenarios in the [visual designer](#design-a-reporting-scenario), import a request contract, run a [timed workflow](#try-a-reporting-workflow), use [isolated records](#try-isolated-reporting-instances) or keep [static responses](#run-the-static-reporting-example). Use a precompiled executable, Docker or Rust.

## Share a reporting project

Run the following commands in the [extracted release](#download-a-binary). Review the [fee script](examples/fees-v1.bis) before approving its exact source. Send the resulting file to another tester and repeat the last two commands on their machine.

```sh
./bis init reports
./bis validate reports
./bis package reports --output reports.bisproj
./bis inspect reports.bisproj
./bis test reports.bisproj --allow-transform fees@1:06102c2c0d7bea63a6bd2723bbfa633c8b2bf59b721dc30ef2e50beb242a7e39
```

Expect ten passing steps covering ordinary fees, a holiday waiver, a rejected currency, virtual time, queued receipts and ordered HTTP history. See [portable projects](docs/projects.md) for editing, local approval, dashboard import and export, Docker and `bis run`.

## Test a client fee schedule

From the [extracted archive](#download-a-binary), run `python examples/fees.py` with Python 3.11+. The [walkthrough](examples/fees.py) checks two versions of a fee script and submits four reports. A EUR waiver applies only on the specified date. An unsupported currency produces a rejected receipt.

To run without Python, check the script against its fixtures and start the [reporting scenario](examples/reporting-fees.yaml).

```sh
./bis --check-script examples/fees-v1.bis --fixtures examples/fees-v1.yaml
./bis --config examples/reporting-fees.yaml --script examples/fees-v1.bis --dashboard
```

See [writing scripts](docs/scripting.md) for the language, exact source pins, Docker commands and replay steps.

## Decode a report reference

Run `python examples/transforms.py` from the [extracted archive](#download-a-binary) with Python 3.11+. The [example](examples/reporting-references.yaml) splits `BG2026122500012345` into country, date and sequence. One parser returns the number `12345`. The other preserves `"00012345"` as text.

List the bundled versions and approve one for the [designer](docs/designer.md). See [built-in transformations](docs/transformations.md) for the HTTP steps, Docker and upgrade rules.

```sh
./bis --list-transforms
./bis --config examples/reporting-references.yaml --allow-transform fixed_reference@1 --dashboard
```

## Try data-driven business rules

From the [extracted archive](#download-a-binary), run `python examples/business_rules.py` with Python 3.11+. The [schema 5 example](examples/reporting-rules.yaml) calculates an exact trade amount, returns the same reference on retries and rejects a party count mismatch. A corrected submission passes without changing the original rejection. From a release build in a source checkout, pass `target/release/bis` or `target/release/bis.exe` to the script.

For interactive testing run `./bis --config examples/reporting-rules.yaml --dashboard` and follow the [business rules guide](docs/business-rules.md). The Docker image includes the same file at `/etc/bis/rules.yaml`.

## Try asynchronous messaging

[Run the AMQP walkthrough](docs/messaging.md#try-a-rejection) to submit a report through a queue, receive its technical and validation decisions and inspect independent audit copies. The [schema 4 example](examples/reporting-messaging.yaml) also runs without an AMQP client. Start it with the following command and submit through HTTP. Open the dashboard and advance the instance clock to 5,000 and 15,000 ms.

```sh
./bis --config examples/reporting-messaging.yaml --dashboard
```

The embedded AMQP 0-9-1 listener is opt-in and loopback only. See [connection settings](docs/messaging.md#connection-settings) and the [tested subset](docs/messaging.md#tested-subset-and-limits).

## First run and upgrades

From the [extracted archive](#download-a-binary), run `python examples/first_run.py` with Python 3.11+ to submit a report, advance the clock and verify both polls. See [getting started](docs/getting-started.md) for source and Docker options. The server runs without Python.

Check a scenario offline with `./bis --config examples/reporting-workflow.yaml --validate`. Use `.\bis.exe` on Windows. Before upgrading a database follow the [1.x compatibility and migration guide](docs/compatibility.md). The [operations guide](docs/operations.md) covers backup, restore, shutdown, JSON logs, metrics and a deployment checklist. See [reporting measurements](docs/performance.md) for the reference workloads.

## Share a workspace or simulate authentication

The default remains an unauthenticated local server. To share a managed workspace, create a policy and start the [authentication scenario](examples/authentication.yaml) from the extracted archive.

```sh
mkdir -p local
./bis --init-shared local/shared.json
./bis --shared local/shared.json --dashboard --config examples/authentication.yaml
```

Save the administrator key printed once by the first BIS command. Sign in at [the dashboard](http://127.0.0.1:8080/dashboard) or send it in `X-BIS-Key`. Use a TLS proxy for remote access. The [shared guide](docs/shared.md) covers accounts, quotas, reader grants, Docker Compose, approved HTTPS receivers and a token expiry walkthrough. To test synthetic Basic, bearer and API-key behavior on your own machine, run just `./bis --config examples/authentication.yaml --dashboard`.

## Test an integrator's retries

From the [extracted archive](#download-a-binary), run the following command. Use `.\bis.exe` on Windows or substitute `cargo run --locked --` for `./bis` in a source checkout.

```sh
./bis --dashboard --config examples/resilience.yaml
```

Open the [dashboard](http://127.0.0.1:8080/dashboard) and create an instance. The [receipt retry walkthrough](docs/verification.md) sends a report, loses its acknowledgement and retries. The first poll returns 503 and the second sends broken JSON. After advancing virtual time, the third poll returns an accepted receipt.

Use **Verify request sequence** to check the five HTTP attempts. The same [JSON plan](examples/verify.json) works in CI. The simulator checks for missing or duplicate calls and refuses to pass when part of the requested history has expired. Use synthetic data on a trusted machine. The following local workflow runs without authentication.

## Save and resume a simulation

From the [extracted archive](#download-a-binary), run the command below. On Windows use `.\bis.exe`. To run from source, substitute `cargo run --locked --` for `./bis`. The bundled SQLite library requires a C compiler when building from source.

```sh
./bis --dashboard --config examples/reporting-workflow.yaml --database reports.sqlite
```

Open [Scenario designer](http://127.0.0.1:8080/dashboard/designer). Choose **Regulatory reporting**, change the name to `receipts` and choose **Save & run**. Use **Scenario** on the dashboard to create more instances. Each instance keeps its revision through edits and resets. Restart with the same command to recover records, pending work and history. Filter interactions or download the retained entries as JSON or CSV.

Use only trusted synthetic data. The local database includes full records and this local API runs without authentication. Omit `--database` for a disposable run. See the [restart walkthrough, headless catalog, retention settings and Docker volume](docs/workspace.md).

## Design a reporting scenario

Start the [dashboard](#try-the-dashboard) with a downloaded binary, the published image or Rust. For a quick start with Docker on Linux amd64, run the following command.

```sh
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 ghcr.io/pokethatwizard/business-integration-simulator:1.5.0 --dashboard --config /etc/bis/workflow.yaml
```

1. Open [Scenario designer](http://127.0.0.1:8080/dashboard/designer) in current Edge or Chrome. Choose **Regulatory reporting** and name the copy `receipt-demo`.
2. Under **POST /reports**, choose the **hold** rule. Change **Delay (ms)** from 5000 to 7000. Under **Workflow & events**, check that the held report now waits 7000 ms for technical acceptance.
3. Choose **Validate & preview**, then **Download JSON**. Run the file in a second process. With a downloaded binary, use `./bis --config receipt-demo.json --port 8081 --dashboard` from the directory containing both files. On Windows use `.\bis.exe`. With Docker, run from the download directory in PowerShell or Bash.

```sh
docker run --rm --init --read-only -p 127.0.0.1:8081:8080 --mount "type=bind,source=${PWD}/receipt-demo.json,target=/etc/bis/draft.json,readonly" ghcr.io/pokethatwizard/business-integration-simulator:1.5.0 --dashboard --config /etc/bis/draft.json
```

4. Create an instance in the [second dashboard](http://127.0.0.1:8081/dashboard). Submit a held report using the first instance on this fresh process. On Windows use `curl.exe`.

```sh
curl -i -H "Content-Type: application/json" -d "{}" "http://127.0.0.1:8081/instances/1/reports?outcome=hold"
```

5. Refresh, advance 5000 ms, and verify that both receipts remain pending. Advance another 2000 ms. Technical acceptance appears. Trigger **accept** for key **1** to complete validation.

The editor also opens YAML, JSON and OpenAPI files. See [templates and editing controls](docs/designer.md). Unsaved edits live in the current tab. Save or export before leaving. Validation sends the document to the simulator. The dashboard exposes full stored records without authentication. Use only trusted networks and synthetic data.

## Try the dashboard

Use synthetic data on a trusted machine. The following local workflow runs without authentication. **`--dashboard` exposes all stored records to anyone who can reach the server.** Keep the port on loopback. The dashboard is optional for schemas 2 and 3.

### Download a binary

Choose the Windows x86-64 ZIP or Linux x86-64 GNU tarball from [v1.5.0](https://github.com/PokeThatWizard/business-integration-simulator/releases/tag/v1.5.0). Compare the archive's SHA-256 with the entry in `SHA256SUMS`. Extract it and run from the directory containing `REVISION` and `examples`. The builds target modern Windows and glibc Linux systems such as Ubuntu 24.04.

```powershell
Get-FileHash .\bis-1.5.0-windows-x86_64.zip -Algorithm SHA256
Expand-Archive .\bis-1.5.0-windows-x86_64.zip -DestinationPath .
Set-Location bis-1.5.0-windows-x86_64
.\bis.exe --dashboard --config examples/reporting-workflow.yaml --openapi examples/reporting.openapi.yaml
```

```sh
sha256sum bis-1.5.0-linux-x86_64.tar.gz
tar -xzf bis-1.5.0-linux-x86_64.tar.gz
cd bis-1.5.0-linux-x86_64
./bis --dashboard --config examples/reporting-workflow.yaml --openapi examples/reporting.openapi.yaml
```

### Run the container or build from source

For Linux amd64 containers use the versioned image. The default without arguments is still the static example.

```sh
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 ghcr.io/pokethatwizard/business-integration-simulator:1.5.0 --dashboard --config /etc/bis/workflow.yaml --openapi /etc/bis/reporting.openapi.yaml
```

Alternatively run from a source checkout with Rust.

```sh
cargo run --locked -- --dashboard --config examples/reporting-workflow.yaml --openapi examples/reporting.openapi.yaml
```

### Inspect a delayed receipt

1. Open [the dashboard](http://127.0.0.1:8080/dashboard) in a modern browser and choose **Create instance**. Copy its base URL. The example uses instance 1 on a fresh process.
2. Run the following in a second terminal. Use `curl.exe` on Windows. The body deliberately lacks required fields.

```sh
curl -i -H "Content-Type: application/json" -d "{}" "http://127.0.0.1:8080/instances/1/reports?outcome=hold"
```

3. Expect 201. Choose **Refresh** to see record 1, rule `hold` and validation warnings. The history omits request values. Stored records can include them.
4. Advance 5000 ms. Technical acceptance appears while validation stays pending. Trigger `accept` for key `1`. Both receipts now show `ACCEPTED`. Creating a second instance leaves it empty.
5. Reset the first instance. Its records clear and its generation increases. History survives until deletion or eviction. Delete the instance to discard its state. Stop the process with Ctrl+C.

Refresh after external requests and real-time events. The [snapshot contract](docs/management-api.md#dashboard-inspection) explains which values are visible. All operations also work from an API client.

## Try OpenAPI validation

Use synthetic data in a trusted environment. The following local workflow runs without authentication. Run from the repository root with stable Rust. The importer creates a **new file** with an embedded contract and editable rules. Keep your edited file and choose a new output name when importing again.

```sh
cargo run --locked -- --import-openapi examples/reporting.openapi.yaml --output reporting.local.yaml
cargo run --locked -- --config reporting.local.yaml
```

Alternatively, use Docker with Linux containers. The build runs the same importer.

```sh
docker build --tag bis:1.5.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:1.5.0 --config /etc/bis/imported.json
```

From another terminal at the repository root, send one request without the required client header and one with it. Use `curl.exe` in Windows PowerShell. These commands assume a fresh server.

```sh
curl -i -X POST http://127.0.0.1:8080/admin/v1/instances
curl -i -H "Content-Type: application/json" --data-binary "@examples/report.json" http://127.0.0.1:8080/instances/1/reports
curl -i -H "Content-Type: application/json" -H "X-Client: synthetic" --data-binary "@examples/report.json" http://127.0.0.1:8080/instances/1/reports
curl -i http://127.0.0.1:8080/admin/v1/instances/1/interactions
```

Both submissions return the same documented 201 example, `{"reference":"1"}`. The first history entry shows the matched rule `submitReport` and a warning for `header.x-client`. The second has no warnings. In the generated file, change the response under `routes`, restart and repeat to try your own behavior. The `contract` field retains the source specification.

### Enforce the contract on a custom workflow

Stop the server with Ctrl+C. Start the existing [reporting workflow](examples/reporting-workflow.yaml) with the same [OpenAPI document](examples/reporting.openapi.yaml) and strict mode. Choose one command.

```sh
cargo run --locked -- --config examples/reporting-workflow.yaml --openapi examples/reporting.openapi.yaml --strict
```

```sh
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:1.5.0 --config /etc/bis/workflow.yaml --openapi /etc/bis/reporting.openapi.yaml --strict
```

Repeat the four requests above. The first submission returns 422 `contract_violation` with no matched rule. The second returns 201 with reference `"1"` and schedules the receipts. Omit `--strict` to continue the workflow on violations. See [supported OpenAPI features and limits](docs/openapi.md). Stop the server before starting another example.

## Try a reporting workflow

Use synthetic data in a trusted local environment. Anyone with network access can manage instances. Each instance has its own clock. Advancing one lets you check a delayed receipt immediately.

From the repository root, choose either stable Rust or Docker with Linux containers. Stop the foreground server with Ctrl+C before changing examples.

```sh
cargo run --locked -- --config examples/reporting-workflow.yaml
```

```sh
docker build --tag bis:1.5.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:1.5.0 --config /etc/bis/workflow.yaml
```

In another terminal at the repository root, run these commands against a fresh server. Use `curl.exe` in Windows PowerShell. Submit the same synthetic trade three times to exercise three independent outcomes.

```sh
curl -i -X POST http://127.0.0.1:8080/admin/v1/instances
curl -i --data-binary "@examples/report.json" http://127.0.0.1:8080/instances/1/reports
curl -i --data-binary "@examples/report.json" "http://127.0.0.1:8080/instances/1/reports?outcome=reject"
curl -i --data-binary "@examples/report.json" "http://127.0.0.1:8080/instances/1/reports?outcome=hold"
curl -i http://127.0.0.1:8080/instances/1/reports/1
curl -i --data-binary "@examples/advance.json" http://127.0.0.1:8080/admin/v1/instances/1/controls
curl -i http://127.0.0.1:8080/instances/1/reports
curl -i http://127.0.0.1:8080/instances/1/reports/2
curl -i --data-binary "@examples/release.json" http://127.0.0.1:8080/admin/v1/instances/1/controls
curl -i http://127.0.0.1:8080/instances/1/reports/3
curl -i http://127.0.0.1:8080/admin/v1/instances/1/interactions
```

| Checkpoint | Expected result |
| --- | --- |
| Creation and three submissions | Four 201 responses. The instance ID is 1 and the references are `"1"`, `"2"` and `"3"`. |
| First individual poll | Both receipts are pending. |
| [Advance 15 seconds](examples/advance.json) and fetch the batch | Technical acceptance at 5 seconds for all three. At 15 seconds the validation results are `ACCEPTED`, `REJECTED` and `PENDING` respectively. |
| Poll report 2 | `correction_required` is true. |
| [Manually release report 3](examples/release.json) and poll it | Both receipts are accepted. History shows six applied events including the manual release. |

The [workflow YAML](examples/reporting-workflow.yaml) uses virtual time. Set `clock: real` to let time pass automatically. See [schema 3](docs/configuration.md#schema-3) for counter conditions and optional local webhooks. The reporting scenarios make no outbound calls. The optional webhook template calls a local receiver only when run and triggered.

## Try isolated reporting instances

Use synthetic data on a trusted local machine. The following local workflow runs without authentication. It can reset and delete any instance in the process. Stop the foreground server with Ctrl+C.

Choose **one** startup option from the repository root. For standalone use stable Rust and Cargo.

```sh
cargo run --locked -- --config examples/reporting-stateful.yaml
```

For Docker use Linux containers. The build includes all examples.

```sh
docker build --tag bis:1.5.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:1.5.0 --config /etc/bis/stateful.yaml
```

In another terminal at the repository root, run these requests against a fresh server. Use `curl.exe` in Windows PowerShell. The first two calls return IDs 1 and 2. In automation use the returned `base_path` and report `reference` instead of assuming those numbers.

```sh
curl -i -X POST http://127.0.0.1:8080/admin/v1/instances
curl -i -X POST http://127.0.0.1:8080/admin/v1/instances
curl -i -H "Content-Type: application/json" --data-binary "@examples/report.json" http://127.0.0.1:8080/instances/1/reports
curl -i http://127.0.0.1:8080/instances/1/reports/1
curl -i http://127.0.0.1:8080/instances/2/reports/1
curl -i -X POST http://127.0.0.1:8080/admin/v1/instances/1/reset
curl -i http://127.0.0.1:8080/instances/1/reports/1
curl -i http://127.0.0.1:8080/instances/1/reports/sample
curl -i http://127.0.0.1:8080/admin/v1/instances/1/interactions
curl -i -X DELETE http://127.0.0.1:8080/admin/v1/instances/1
```

Submission returns 201 and `{"reference":"1"}`. Instance 1 returns the submitted trade with both receipts pending. Instance 2 returns 404 for the same key. Reset removes the submission and restores the accepted `sample` record. History still shows `submit` and `poll` across generations 0 and 1. Deletion returns 204 and discards instance 1 and its history.

New receipts stay pending until the scenario explicitly writes different data. Use the [workflow example](#try-a-reporting-workflow) for scheduled transitions. See the [management API](docs/management-api.md) and [schema 2 actions](docs/configuration.md#schema-2).

## Run the static reporting example

Choose one of the following options from the repository root. Both serve [the reporting scenario](examples/reporting.yaml) at `http://127.0.0.1:8080`. Stop the foreground process with Ctrl+C.

### Docker

Use Docker with Linux containers. The build includes the example and compiles Rust inside Docker.

```sh
docker build --tag bis:1.5.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:1.5.0
```

The image listens on `0.0.0.0:8080` inside the container. Use the published host address above for requests. To use host port 9090, change the mapping to `127.0.0.1:9090:8080`.

To supply your own scenario without rebuilding, save a [schema 1, 2 or 3 YAML file](docs/configuration.md) as `local/scenario.yaml`. Run the following in PowerShell or Bash with the container stopped.

```sh
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 --mount "type=bind,source=${PWD}/local/scenario.yaml,target=/etc/bis/scenario.yaml,readonly" bis:1.5.0
```

Use a file readable by container UID 10001. Restart after editing it. The default server has no authentication. Keep the port on loopback and use synthetic data.

### Standalone

With stable Rust and Cargo installed, run the following command.

```sh
cargo run --locked -- --config examples/reporting.yaml
```

The service listens on `127.0.0.1:8080`. Add `--port 0` to select an available port and use the printed address. To build a standalone binary, run `cargo build --locked --release` and use `target/release/bis` (`bis.exe` on Windows) with the same arguments.

### Exercise either server

In another terminal, try these requests with curl. Use `curl.exe` on Windows PowerShell. Run them from the repository root so curl can read the sample payload.

```sh
curl -i -H "Content-Type: application/json" --data-binary "@examples/report.json" http://127.0.0.1:8080/reports
curl -i http://127.0.0.1:8080/reports/R-001
curl -i "http://127.0.0.1:8080/reports/R-001?outcome=accepted"
curl -i "http://127.0.0.1:8080/reports/R-001?outcome=rejected"
curl -i -H "X-Test-Case: outage" "http://127.0.0.1:8080/reports/R-001?outcome=accepted"
```

| Request | Expected result |
| --- | --- |
| Submit [the synthetic report](examples/report.json) | 201 with reference `R-001`. Other valid JSON returns 422. |
| Poll without a selector | 200 with both receipts pending. |
| Poll with `outcome=accepted` | 200 with both accepted. |
| Poll with `outcome=rejected` | 200 with technical acceptance and validation rejection. |
| Poll with the outage header | 503 even if the query asks for acceptance. |

[The scenario](examples/reporting.yaml) is stateless. Polling before submission works. Repeating an identical poll never advances the receipt. The selectors are test inputs, and the payloads are invented.

## Developer checks

Use `cargo xtask context` for a source overview and `cargo xtask impact` to preview affected checks. Run `cargo xtask verify affected` for local edits. From the source checkout run `cargo xtask verify quick` for formatting and compilation, or `cargo xtask verify feature projects` for portable reporting tests. See [engineering checks](docs/engineering.md) for compact reports, targeted retries and full verification.

## References

- [Configuration and HTTP behavior](docs/configuration.md)
- [Architecture decisions](docs/architecture.md) and [v1.0 acceptance plan](docs/v1.0-design.md)
- [Business rules](docs/business-rules.md) and [v1.2 design](docs/v1.2-design.md)
- [Messaging guide](docs/messaging.md) and [v1.1 design](docs/v1.1-design.md)
- [Portable projects](docs/projects.md) and [v1.5 design](docs/v1.5-design.md)
- [Sandboxed scripts](docs/scripting.md) and [v1.4 design](docs/v1.4-design.md)
- [Built-in transformations](docs/transformations.md) and [v1.3 design](docs/v1.3-design.md)
- [Product specification](PROJECT_SPEC.md), [product roadmap](docs/roadmap.md) and [engineering strategy](ENGINEERING_STRATEGY.md)
- [Next milestones](docs/roadmap.md#shared-transformation-contract) start with one additional protocol in v1.6.
- [BIS Agent Skills](https://github.com/PokeThatWizard/bis-agent-skills) owns the [independent AI roadmap](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/docs/roadmap.md). The [original studies and replay materials](docs/ai-roadmap.md#historical-studies-in-bis) remain in this project. MCP and Code Mode remain proposals.
- [Contribution and release workflow](docs/contributing.md) and [Rust Engineer instructions](AGENTS.md)
- [Changelog](CHANGELOG.md) and [v1.5.0 release notes](docs/releases/v1.5.0.md)

Licensed under the [MIT License](LICENSE).
