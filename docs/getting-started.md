# First reporting simulation

Use synthetic data on a trusted machine. The simplest run starts a private, in-memory server, submits one report, checks two receipts and shuts down. It needs no external provider, account or running database.

## From a download

1. Download a Windows x86-64 ZIP or Linux x86-64 GNU tarball and verify the checksum using the [download instructions](../README.md#download-a-binary).
2. Extract the archive and open a terminal beside `REVISION`. Run the following with Python 3.11 or later. On Linux, substitute `python3` if needed.

```sh
python examples/first_run.py
```

The [example](../examples/first_run.py) calls `--validate`, chooses an available loopback port and starts the [reporting scenario](../examples/reporting-workflow.yaml). It creates an instance, submits the report and polls it once. Both receipts are pending. It advances virtual time by 15,000 ms and checks both receipts again. Expect these lines alongside the server diagnostics.

```text
Report 1 at 0 ms - PENDING
Report 1 at 15000 ms - ACCEPTED
Verified submission and two polls
```

The verification plan checks three HTTP attempts in order. The clock advance is a management operation. Internal events still occupy sequence numbers. To see the failure case, follow the [lost acknowledgement walkthrough](verification.md).

## From source or Docker

From a source checkout run `cargo build --locked --release` and `python examples/first_run.py target/release/bis`. Append `.exe` on Windows. The server itself requires no Python installation. To explore manually with Docker, use the [dashboard walkthrough](../README.md#try-the-dashboard) and the [submission and polling commands](../README.md#try-a-reporting-workflow).

## Next steps

- Save scenarios and recover pending receipts with a [local workspace](workspace.md).
- Read the [compatibility policy and upgrade procedure](compatibility.md) before opening an existing database.
- For remote access, start with the [deployment checklist](operations.md#deployment-checklist) and [shared access guide](shared.md).
