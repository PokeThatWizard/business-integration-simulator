# Business Integration Simulator

Business Integration Simulator v0.1.0 lets you test an integrator against a local HTTP service without external credentials. Run `bis` directly or in Docker to serve static responses from a YAML scenario and log the selected rule.

## Run the reporting example

Choose one of the following options from the repository root. Both serve [the reporting scenario](examples/reporting.yaml) at `http://127.0.0.1:8080`. Stop the foreground process with Ctrl+C.

### Docker

Use Docker with Linux containers. The build includes the example and compiles Rust inside Docker.

```sh
docker build --tag bis:0.1.0 .
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 bis:0.1.0
```

The image listens on `0.0.0.0:8080` inside the container. Use the published host address above for requests. To use host port 9090, change the mapping to `127.0.0.1:9090:8080`.

To supply your own scenario without rebuilding, save a [schema 1 YAML file](docs/configuration.md) as `local/scenario.yaml`. Run the following in PowerShell or Bash with the container stopped.

```sh
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 --mount "type=bind,source=${PWD}/local/scenario.yaml,target=/etc/bis/scenario.yaml,readonly" bis:0.1.0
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

[The scenario](examples/reporting.yaml) is stateless. Polling before submission works. Repeating an identical poll never advances the receipt. The selectors are test inputs, and the payloads are invented. Instance state, automatic transitions, and management APIs are future work.

## References

- [Configuration and HTTP behavior](docs/configuration.md)
- [Architecture decisions](docs/architecture.md) and [v0.1 acceptance evidence](docs/v0.1-design.md)
- [Product specification](PROJECT_SPEC.md) and [engineering strategy](ENGINEERING_STRATEGY.md)
- [Contribution and release workflow](docs/contributing.md) and [Rust Engineer instructions](AGENTS.md)
- [Changelog](CHANGELOG.md) and [v0.1.0 release notes](docs/releases/v0.1.0.md)

Licensed under the [MIT License](LICENSE).
