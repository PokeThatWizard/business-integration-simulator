# Native AMQP proof for BIS v1.1

This isolated experiment tests the [first messaging milestone](../../docs/v1.1-design.md#first-proof-with-a-native-client). The original proof remains isolated. The release executable now runs the same client traces through the instance-owned adapter. Use only disposable local data.

## Production binary

After the setup below, build the release executable from the repository root with `cargo build --release --locked`. From this experiment directory run the following. Omit the .exe suffix on Linux and use the virtual environment's bin/python.

```powershell
../../local/amqp-venv/Scripts/python.exe compare.py --bis ../../target/release/bis.exe
../../local/amqp-venv/Scripts/python.exe lifecycle.py ../../target/release/bis.exe -v
```

The first command compares the actual application with RabbitMQ. Use `--only candidate` to skip Docker. The second runs the [reporting, persistence, reset and access checks](lifecycle.py). Connection settings select each fresh instance by numeric virtual host. The proof-only constraints described below apply to the standalone listener. See the [production limits](../../docs/messaging.md#tested-subset-and-limits).

## Reproduce

From the repository root, use Rust with a C compiler, Python 3.11 or later, .NET SDK 10 and a Linux Docker engine. Commands below use PowerShell. On Linux, replace `Scripts/python.exe` with `bin/python`.

```powershell
python -m venv local/amqp-venv
local/amqp-venv/Scripts/python.exe -m pip install pika==1.3.2
Set-Location experiments/amqp
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
dotnet restore dotnet/Probe.csproj --locked-mode
dotnet build dotnet/Probe.csproj --no-restore
../../local/amqp-venv/Scripts/python.exe compare.py
../../local/amqp-venv/Scripts/python.exe boundaries.py -v
```

[compare.py](compare.py) pins RabbitMQ 4.2.4 Alpine by image digest and starts a fresh container per client on a random loopback port. It stops each container afterward. Each candidate run starts a separate Rust process with a fresh temporary database. The harness supplies a random disposable password. Use `--only candidate` for replay without Docker or `--only reference` to check the reference alone. After dependency setup, neither runtime nor the production regression suite needs the proof tools.

## Observations

On Windows with Rust 1.100.1, Python 3.14 and .NET SDK 10.0.401, [Pika 1.3.2](probe.py) and [RabbitMQ.Client 7.2.0](dotnet/Program.cs) each produced the following trace on both servers. The comparison checks the full trace against a fixed expectation and rejects a deliberately wrong correlation ID. Numeric flags are the observed redelivery bit. Receipt labels are synthetic body bytes and message IDs.

```text
confirmed technical
received technical trade-42 technical 0 events receipt
received technical trade-42 technical 1 events receipt
confirmed validation
received validation trade-42 validation 0 events receipt
received validation trade-42 validation 1 events receipt
remaining 0 0
conflict 406
```

The first session closes before acknowledgement. The second acknowledges the recovered receipt, negatively acknowledges validation with requeue, then settles the second attempt. A fresh connection observes zero ready messages and consumers. Redeclaring the direct exchange as fanout produces a channel error. The same client code runs against both endpoints.

[Boundary checks](boundaries.py) cover rejected credentials and virtual host, unsupported transactions, an unknown delivery tag with a command already in flight, channel reuse, a stalled handshake, prefetch one, a fragmented 1 MiB body and an empty body. The Rust suite passed on Windows and in Linux Docker. It covers byte-at-a-time frame assembly, invalid channel, malformed length and terminator, truncation, queue and attempt bounds and SQLite reopen across delivery and acknowledgement.

## Decision and limits

Keep [amq-protocol 10.9.0](https://docs.rs/amq-protocol/10.9.0/amq_protocol/) as the codec candidate. Its BSD-2-Clause package builds with default features disabled. Both server handshake directions and property round-trips worked. It still brings TCP and URI dependencies. Review that cost and negotiated limits before adding it to the application. Pika required both publisher confirms and `basic.nack` to be advertised. Both clients exercised requeue.

The [listener](src/main.rs) binds only to IPv4 loopback. It processes one connection at a time with a ten-second session deadline, one channel, one virtual host, one named durable direct exchange, one binding, one durable queue and one manual consumer. Heartbeats are disabled in this proof. [Frames](src/wire.rs) are limited to 131,072 bytes. Only persistent publications with a matching binding and confirms enabled are exercised. The [temporary queue](src/store.rs) holds up to 16 messages. A third failed attempt leaves the head blocked for inspection. This experiment lacks dead-letter handling, instance management, fanout, concurrent consumers, workflow integration and general protocol error handling.

Use the trace as a regression when the instance-owned queue model replaces the proof store. Never point the experiment at a BIS workspace.
