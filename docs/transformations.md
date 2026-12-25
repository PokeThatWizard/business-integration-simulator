# Built-in transformations

Use an [expression](business-rules.md) for ordinary arithmetic or comparisons. A transformation handles a reusable conversion with a fixed input format and result type. BIS ships three contracts in its [Rust registry](../src/transforms.rs). Only the operator can enable them.

## Try both reference versions

From an extracted archive, run `python examples/transforms.py` with Python 3.11+. From a source build, append `target/release/bis` or `target/release/bis.exe`. The [script](../examples/transforms.py) runs two temporary scenarios, checks their independent expected results and stops both servers.

For an interactive run use the [reporting example](../examples/reporting-references.yaml).

```sh
./bis --list-transforms
./bis --config examples/reporting-references.yaml --allow-transform fixed_reference@1 --validate
./bis --config examples/reporting-references.yaml --allow-transform fixed_reference@1 --dashboard
```

With Docker, use the bundled file. Override the image's server entry point for the standalone listing command.

```sh
docker run --rm --entrypoint bis ghcr.io/pokethatwizard/business-integration-simulator:1.5.0 --list-transforms
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 ghcr.io/pokethatwizard/business-integration-simulator:1.5.0 --config /etc/bis/references.yaml --allow-transform fixed_reference@1 --dashboard
```

1. Create an instance at [the dashboard](http://127.0.0.1:8080/dashboard) or POST `{}` to `/admin/v1/instances`. These paths assume the first instance in a fresh workspace.
2. POST `{"reference":"BG2026122500012345"}` as JSON to `/instances/1/reports`. Expect 201 and `{"id":"1","decoded":{"country":"BG","date":"2026-12-25","sequence":12345}}`.
3. POST `{"advance_ms":5000}` to `/admin/v1/instances/1/controls`. GET `/instances/1/reports/1` returns the decoded fields and `validation: ACCEPTED`. The `reporting` queue receives a receipt. The same JSON can enter through the [local AMQP listener](messaging.md#connection-settings) on exchange `submissions` with routing key `submit`.
4. Try `FR2026122500012345`. It parses successfully. The example's rule accepts only BG, so advancing another 5,000 ms commits a rejection. An impossible date like `BG2026022900012345` fails during submission with HTTP 422 and creates no report or job.

## Contracts

| Exact ID | ASCII string input | Result |
| --- | --- | --- |
| `date_ymd@1` | Eight digits `YYYYMMDD` | ISO date string `YYYY-MM-DD` |
| `fixed_reference@1` | 18 bytes `CCYYYYMMDDNNNNNNNN` | Object with `country`, ISO `date` and integer `sequence` between 0 and 99999999 |
| `fixed_reference@2` | Same 18 bytes | Same object with eight-digit string `sequence`, for example `"00012345"` |

CC means two uppercase ASCII letters. BIS does not check membership in a country list. Dates must exist in the Gregorian calendar, years 0001–9999. Each N is an ASCII digit. No trimming, case folding, number conversion on input or timezone lookup occurs. Quote numeric-looking date inputs in YAML.

## Declare and invoke

Approval starts empty. Repeat `--allow-transform` once for each exact ID required by the workspace. Unknown IDs, version ranges and duplicate flags fail. To use the following schema 5 fragments start BIS with `--allow-transform fixed_reference@2 --allow-transform date_ymd@1`.

```yaml
transforms:
  decode: fixed_reference@2
  normalize: date_ymd@1
```

Use aliases in scenario expressions, including a derive action or a whole JSON value.

```yaml
actions:
  - derive: { as: parsed, expr: { transform: [decode, { get: [body, reference] }] } }
  - respond:
      status: 200
      json:
        sequence: { $expr: { get: [vars, parsed, sequence] } }
        filing_date: { $expr: { transform: [normalize, "20240229"] } }
```

Omit `transforms` or declare 1–32 aliases. Each alias is 1–64 ASCII letters, digits, hyphens or underscores. Use a constant alias and exactly one input expression. Validation checks declarations, alias references, literal inputs and statically incompatible types even in skipped branches. Computed inputs are checked when the call executes. Read-only history assertions cannot invoke scenario transformations.

The [designer](designer.md) lists approved contracts and exports the declarations. It cannot grant permissions. Rust callers can inspect `TransformPolicy::bundled()`, construct a policy with `TransformPolicy::new`, and pass it to `Workspace::open_with_transforms`, `Workspace::validate_with_transforms` or `update_openapi_with_transforms`.

## Failures and upgrades

Calls share [expression budgets](business-rules.md#searches-and-failure-boundaries). A non-string input produces `transform_input_type`, malformed content produces `invalid_transform_input` and an implementation violating its result contract produces `invalid_transform_output` (HTTP 500). A failed evaluation discards staged effects for the affected transition. The existing diagnostic and delivery rules still apply. The conversion sees only its argument. It cannot access state, time, randomness, files or the network.

An ID pins a contract and its behavior. Changes to accepted formats or result semantics require a new version. Keep old versions available under the [1.x compatibility policy](compatibility.md). To migrate a catalog scenario, approve both versions, save a new revision and test it in a new instance. Existing instances retain their original definitions, including through reset and SQLite recovery. Keep approvals for the startup scenario, saved definitions and live instances on restart and when verifying backups. Approval is never granted by a checkpoint. Missing approval blocks recovery before serving. Offline `--validate` checks the supplied scenario without opening SQLite.

See the [acceptance plan](v1.3-design.md), [HTTP checks](../tests/support/transforms.rs) and [native client checks](../experiments/amqp/lifecycle.py). [User scripts](scripting.md) share the alias mechanism and require separate file registration. WebAssembly remains on the [roadmap](roadmap.md).
