# Meadow Print proof jobs

P1-P6 passed in BIS 1.0.0. P7 remains open. **Every accepted submission creates a fresh job, including a retry after a timeout.** Operations must specify how to identify a retry, its scope and expiry, and how to handle changed order or inspection details. The contract has no retry identifier. Equal artwork and quantity can represent separate purchases.

## Replay

Keep this output directory beside `proofs.openapi.yaml` and `case.md`. From their directory run the following command using Python 3.9+ and the supplied BIS binary. The last argument can be an absolute path, quoted if it contains spaces.

```powershell
python output/replay.py .\bis.exe
```

On Unix use `python3 output/replay.py ./bis` with the corresponding executable. No third-party Python packages or file edits are needed. The script imports the original contract to a temporary file as a compatibility check, validates the hand-authored workflow with that same original contract, and starts a fresh in-memory process on an OS-selected loopback port. It creates two instances, sends synthetic requests from `orders.json`, checks responses and summaries, submits both ordered plans, checks event history and contract diagnostics, and stops its process. Failures exit nonzero. Expected success is `PASS: 69 HTTP calls`.

To run the simulator independently, use the following command. Keep both contract flags. BIS otherwise allows warnings to pass through in advisory mode.

```powershell
.\bis.exe --config output/proofs.yaml --openapi proofs.openapi.yaml --strict --bind 127.0.0.1 --port 8080
```

On that server, POST to `/admin/v1/instances` with no body. Prefix proof routes with the returned `base_path`. Send JSON requests as `application/json`. To advance that instance, POST a delta such as `{"advance_ms":1250}` to `/admin/v1/instances/{id}/controls`. POST to `/admin/v1/instances/{id}/reset` with no body to start over. Reset preserves interaction history.

## Evidence and limits

| Requirement | Automated evidence |
| --- | --- |
| P1, P2 | Accepted POSTs return exactly 202 and string jobs 1, 2, 3 in A. B starts at 1. Every successful GET checks all fields, including Unicode order data. All three missing jobs return 404 after reset. Exact order means JSON value equality. |
| P3, P4 | Repeated polls stay QUEUED. Each branch is checked at job ages 1249, 1250, 3999 and 4000 ms and later. Omitted and clean reach READY. Smudge reaches REWORK. |
| P5 | Quantities 1 and 50 pass. Quantities 0 and 51, invalid inspection, empty artwork, extra field and missing quantity each produce 422 with the expected diagnostic. Record count, virtual time and pending work remain unchanged. The next valid submission gets job 2. Response checks are enabled and unexpected warnings fail replay. |
| P6 | A's jobs start 300 ms apart. Both deadlines follow each job's start. Reset with another job queued clears A's work and clock, restarts at job 1 and leaves B checking at 1250 ms with its own deadline intact. Tests interleave active jobs deterministically without racing network threads. |
| P7 | Repeating the first order yields a separate job. No retry deduplication or timeout recovery is claimed. |

Verified on Windows with Python 3.14.3 and supplied revision `74fd2325c033189f2853898f0137271028918748`. Both full author runs passed on consecutive attempts (138 HTTP calls total). A separate startup probe made no HTTP calls. No import or configuration validation failures, human configuration changes or external services. One clarification requested for P7, with no business rule available. Each replay makes 38 proof requests and 31 management calls. `verify-a.json` matches 30 requests through sequence 36, `verify-b.json` matches 8 through sequence 10. The eight internal events are checked separately. This verifies the synthetic client and simulation only. Use small disposable runs within BIS limits, including 256 pending events per instance and two scheduled events per submission.
