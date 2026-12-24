# Reporting workload and release budgets

## Reproduce

From the repository root build with `cargo build --locked --release`. Run `python scripts/benchmark.py target/release/bis.exe --check` on Windows or `python3 scripts/benchmark.py target/release/bis --check` on Linux. Use Python 3.11+ and the local loopback interface. The [runner](../scripts/benchmark.py) uses the standard library, Windows PowerShell for peak working set and Linux procfs for peak RSS. Omit `--check` to gather a baseline on different hardware. Use `--runs 1 --cycles 2` for a correctness smoke test.

The reference measurement used Windows 11 build 26300, an AMD Ryzen 7 260 with 16 logical processors, about 31 GiB of RAM, Python 3.14 and the optimized x86-64 binary built with Rust 1.100.1. No other load was intentionally generated. Measurements include local HTTP and client costs. They describe this small synthetic workload on this host. They do not predict production capacity.

Each of three runs uses a fresh process, one persistent HTTP connection and one fresh instance per client. Exclude startup and instance creation. Each client repeats 30 cycles with the 31-byte Windows [report fixture](../examples/report.json). Each cycle submits two reports, advances to 5,000 and 15,000 virtual ms, polls both references and the batch at each step, then resets. Every result, reference, clock and generation is checked. One client sends 330 measured calls and four send 1,320. SQLite uses a new local file with default durability, history and limits. Logging and metrics flags are off.

Measure callback receipt separately using 30 serial manual triggers on [the loopback example](../examples/webhook.yaml). Measure until the receiver reads the body, excluding the subsequent status commit. This does not measure HTTPS or remote latency. Use nearest-rank percentiles within a run and report the median of each statistic across runs.

## Reference budgets

Set before measuring the candidate using the v0.9 Windows download as baseline. Require correct results in every run, median peak server memory at most 32 MiB and final database growth from an empty directory at most 1 MiB. The following thresholds allow for scheduling and disk variance. Use the same host class and workload before comparing. Run the budget check separately from shared CI runners.

| Workload | Minimum requests/s | Maximum p99 in ms | v0.9 baseline requests/s | v0.9 p99 in ms |
| --- | ---: | ---: | ---: | ---: |
| Memory, 1 | 2,500 | 2 | 5,865 | 0.315 |
| Memory, 4 | 3,500 | 5 | 8,504 | 1.174 |
| SQLite, 1 | 250 | 12 | 576 | 2.607 |
| SQLite, 4 | 250 | 40 | 629 | 9.580 |
| Callback | — | 5 | — | 0.797 |

## v1.0 candidate results

| Workload | Seconds | Requests/s | p50 ms | p95 ms | p99 ms | Peak MiB | DB MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Memory, 1 | 0.063 | 5,229 | 0.150 | 0.304 | 0.343 | 8.70 | 0 |
| Memory, 4 | 0.158 | 8,332 | 0.430 | 0.851 | 1.129 | 9.27 | 0 |
| SQLite, 1 | 0.626 | 527 | 1.841 | 2.738 | 3.156 | 10.52 | 0.117 |
| SQLite, 4 | 3.253 | 406 | 6.667 | 15.838 | 20.520 | 11.57 | 0.273 |
| Callback | 0.019 | — | 0.592 | 0.869 | 1.143 | 8.72 | 0 |

For four clients the p95 times for submission, individual polling, batch polling and advancing two scheduled receipts were 1.005, 0.713, 0.717 and 1.003 ms in memory, and 17.119, 15.753, 16.132 and 16.019 ms with SQLite. The runner prints separate distributions for these operations and reset.

The four-client SQLite run differed enough from baseline to repeat the comparison in alternating order. Throughputs were 598, 306 and 585 requests/s on v0.9 and 601, 594 and 399 on v1.0. The medians were close and both versions showed substantial variance. Keep the original result visible and investigate sustained changes with longer measurements before attributing them to the simulator.
