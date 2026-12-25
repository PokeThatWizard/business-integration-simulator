# Verify HTTP interactions

Use the [receipt retry scenario](../examples/resilience.yaml) to reproduce a lost acknowledgement, a delayed retry and two failed polls. The example uses a single synthetic report with reference `1`. Its retry rule always returns that reference. It does not implement a general idempotency service.

Add an optional `expr` to an HTTP expectation or enter its JSON in the dashboard's **Expression** field. For example `{"method":"POST","expr":{"lt":[{"get":["entry","status"]},400]}}` checks a retained response status. The [expression evaluator](business-rules.md#operations) reads only the redacted entry. A false result reports a mismatch with reason `expr`. A missing field returns 409 `insufficient_evidence`. Use `exists` to test absence. An explicit JSON null is present. Invalid operators or unavailable roots return 400. Type and budget errors return 422. History completeness and ordinary filters are checked first.

For a schema 4 or 5 queue assertion, use the [message verification endpoint](messaging.md#inspect-and-control). AMQP observations share the instance sequence but are excluded from HTTP expectations. Queue counts describe the current snapshot.

## Replay the example

From a clean source checkout use `cargo run --locked -- --config examples/resilience.yaml --dashboard`. With a downloaded binary use `./bis --config examples/resilience.yaml --dashboard` or `.\bis.exe` on Windows. The same template is available as **Receipt retries** in the [designer](http://127.0.0.1:8080/dashboard/designer). For Docker use the following command and run the client from a folder containing [examples/verify.json](../examples/verify.json).

```sh
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 ghcr.io/pokethatwizard/business-integration-simulator:1.0.0 --dashboard --config /etc/bis/resilience.yaml
```

Use one fresh server and run the commands below individually in Bash. If you used **Save & run**, skip instance creation and substitute its actual ID. The first report POST intentionally fails at the transport layer. Disable automatic retries for this walkthrough. Continue to the second POST even when curl reports a failed transfer.

```sh
base=http://127.0.0.1:8080
admin=$base/admin/v1/instances
reports=$base/instances/1/reports
poll=$base/instances/1/institutions/ACME/reports/1
curl -i -X POST "$admin"
curl -i -X POST "$reports"
curl -i -X POST "$reports"
curl -i "$poll"
curl -i "$poll"
curl -i -d '{"advance_ms":5000}' "$admin/1/controls"
curl -i "$poll"
curl -i --data-binary @examples/verify.json "$admin/1/verify"
```

| Call | Expected observation |
| --- | --- |
| First submission | The report and event commit. The connection closes without a complete response. |
| Retry | HTTP 201 after a 100 ms delay with reference `1`. |
| First poll | HTTP 503. |
| Second poll | HTTP 200 with a single opening brace. History records `response.body` and `invalid_json`. |
| Advance then poll | The event updates the receipt after 5000 virtual ms. The final poll returns technical status `ACCEPTED`. |
| Verify | HTTP 200 with `{"passed":true,"matched":5,"through_sequence":6}`. The event occupies sequence 5. |

Poll once more and rerun verification. Expect `unexpected_request` at sequence 7. Check before the final poll for a `missing_request` at expectation 5. Use the same endpoint without `--dashboard` in CI. Fail the test on any HTTP error or a false `passed` value. For example, with Bash and jq installed, run the following check on the successful sequence.

```sh
set -o pipefail
curl -fsS --data-binary @examples/verify.json "$admin/1/verify" | jq -e '.passed == true'
```

## Plan and result

`POST /admin/v1/instances/{id}/verify` accepts a JSON object with an ordered `expectations` array and optional `after_sequence`. Use a numeric cursor from a prior summary's `interactions` or verification's `through_sequence`. The default zero covers the instance since creation, including earlier generations. The cursor is exclusive. Reset preserves sequence numbers. To test a single generation, take a cursor at reset and optionally include `generation` in each row.

| Field per row | Meaning |
| --- | --- |
| `method` | Required HTTP method, exact case, up to 32 bytes. |
| `route` | Configured path pattern without the instance prefix or query. Use `/reports/{id}` for a captured reference. |
| `rule` | Selected rule name. |
| `status` | Recorded status. For a disconnect this is the configured status, with no promise the client saw it. |
| `outcome` | Recorded outcome such as `respond`, `fallback`, `delayed`, `disconnect`, `malformed_json` or a simulator error code. |
| `generation` | Numeric reset generation, starting at zero. |
| `count` | Consecutive repetitions of this row, default one. |

Omit other fields to ignore them. A plan with no rows asserts no HTTP calls. Each plan supports up to 128 rows and 1024 total repetitions. Unknown fields, nulls, nonpositive counts and malformed plans return 400 `invalid_assertions`. The normal 1 MiB request limit applies.

Verification checks complete history coverage before skipping internal event and callback rows. A cursor ahead of the instance or any missing entry due to expiry, clearing or eviction returns 409 `history_incomplete`. Choose a later checkpoint that still has complete coverage or replay in a fresh instance. An incomplete history cannot pass verification.

Results follow ascending commit order, independent of when replies reach the client. A mismatch returns HTTP 200 with `passed: false`, the number already matched, the last sequence inspected, a reason and the redacted actual entry or null. A conflicting field or missing request identifies its one-based expectation and occurrence. An extra request after the plan ends identifies the first surplus entry. Verification observes simulator HTTP attempts. It cannot prove delivery, the integrator's private state or its business outcome.

## Dashboard

Open **Verify request sequence** on an instance. Add one row per expected request, set optional filters and choose **Verify sequence**. The first difference appears below the rows. **Download plan** saves the same JSON accepted by the API. **Use displayed sequence** starts after the most recent interaction shown in the summary, so refresh before setting a new baseline. The table's text filter does not change verification. Plans are local to the current view. Switching instances clears them.
