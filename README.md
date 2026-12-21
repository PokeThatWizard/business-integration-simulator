# Business Integration Simulator

Business Integration Simulator v0.4.0 lets you test an integrator against a local HTTP service without external credentials. Import a request contract, run a [timed workflow](#try-a-reporting-workflow), use [isolated records](#try-isolated-reporting-instances) or keep [static responses](#run-the-static-reporting-example). All examples run with Rust or Docker.

## Try OpenAPI validation

Use synthetic data in a trusted environment. The management API has no authentication. Run from the repository root with stable Rust. The importer creates a **new file** with an embedded contract and editable rules. Keep your edited file and choose a new output name when importing again.

```sh
cargo run --locked -- --import-openapi examples/reporting.openapi.yaml --output reporting.local.yaml
cargo run --locked -- --config reporting.local.yaml
```

Alternatively, use Docker with Linux containers. The build runs the same importer.

```sh
docker build --tag bis:0.4.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:0.4.0 --config /etc/bis/imported.json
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
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:0.4.0 --config /etc/bis/workflow.yaml --openapi /etc/bis/reporting.openapi.yaml --strict
```

Repeat the four requests above. The first submission returns 422 `contract_violation` with no matched rule. The second returns 201 with reference `"1"` and schedules the receipts. Omit `--strict` to continue the workflow on violations. See [supported OpenAPI features and limits](docs/openapi.md). Stop the server before starting another example.

## Try a reporting workflow

Use synthetic data in a trusted local environment. Anyone with network access can manage instances. Each instance has its own clock. Advancing one lets you check a delayed receipt immediately.

From the repository root, choose either stable Rust or Docker with Linux containers. Stop the foreground server with Ctrl+C before changing examples.

```sh
cargo run --locked -- --config examples/reporting-workflow.yaml
```

```sh
docker build --tag bis:0.4.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:0.4.0 --config /etc/bis/workflow.yaml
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

The [workflow YAML](examples/reporting-workflow.yaml) uses virtual time. Set `clock: real` to let time pass automatically. See [schema 3](docs/configuration.md#schema-3) for counter conditions and optional local webhooks. The bundled scenarios make no outbound calls.

## Try isolated reporting instances

Use synthetic data on a trusted local machine. The management API has no authentication. It can reset and delete any instance in the process. Stop the foreground server with Ctrl+C.

Choose **one** startup option from the repository root. For standalone use stable Rust and Cargo.

```sh
cargo run --locked -- --config examples/reporting-stateful.yaml
```

For Docker use Linux containers. The build includes all examples.

```sh
docker build --tag bis:0.4.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:0.4.0 --config /etc/bis/stateful.yaml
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
docker build --tag bis:0.4.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:0.4.0
```

The image listens on `0.0.0.0:8080` inside the container. Use the published host address above for requests. To use host port 9090, change the mapping to `127.0.0.1:9090:8080`.

To supply your own scenario without rebuilding, save a [schema 1, 2 or 3 YAML file](docs/configuration.md) as `local/scenario.yaml`. Run the following in PowerShell or Bash with the container stopped.

```sh
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 --mount "type=bind,source=${PWD}/local/scenario.yaml,target=/etc/bis/scenario.yaml,readonly" bis:0.4.0
```

Use a file readable by container UID 10001. Restart after editing it. The simulator has no authentication. Keep the port on loopback and use synthetic data.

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

## References

- [Configuration and HTTP behavior](docs/configuration.md)
- [Architecture decisions](docs/architecture.md) and [v0.4 acceptance evidence](docs/v0.4-design.md)
- [Product specification](PROJECT_SPEC.md), [roadmap](PROJECT_SPEC.md#planned-milestones) and [engineering strategy](ENGINEERING_STRATEGY.md)
- [Contribution and release workflow](docs/contributing.md) and [Rust Engineer instructions](AGENTS.md)
- [Changelog](CHANGELOG.md) and [v0.4.0 release notes](docs/releases/v0.4.0.md)

Licensed under the [MIT License](LICENSE).
