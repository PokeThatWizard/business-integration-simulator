# Writing a client script

A script is a small, typed program in a UTF-8 file. BIS compiles it at startup and calls it as a [schema 5 transformation](transformations.md). Use one for client-specific decisions that change independently of the executable. Keep routes, records, clocks, deliveries and approvals outside the script.

## Run the fee schedule

From an extracted archive, run `python examples/fees.py` with Python 3.11+. From a source build, append `target/release/bis` or `target/release/bis.exe`. The [walkthrough](../examples/fees.py) checks two sets of fixture pairs and exercises four submissions on a private HTTP port.

The following commands use only BIS. Check the [first script](../examples/fees-v1.bis) and [fixtures](../examples/fees-v1.yaml), then run the [scenario](../examples/reporting-fees.yaml).

```sh
./bis --check-script examples/fees-v1.bis --fixtures examples/fees-v1.yaml
./bis --config examples/reporting-fees.yaml --script examples/fees-v1.bis --validate
./bis --config examples/reporting-fees.yaml --script examples/fees-v1.bis --dashboard
```

For Docker on Linux amd64 the image includes both script versions and fixture files. Mount your own files read-only.

```sh
docker run --rm --read-only ghcr.io/pokethatwizard/business-integration-simulator:1.5.0 --check-script /etc/bis/fees-v1.bis --fixtures /etc/bis/fees-v1.yaml
docker run --rm --init --read-only -p 127.0.0.1:8080:8080 ghcr.io/pokethatwizard/business-integration-simulator:1.5.0 --config /etc/bis/fees.yaml --script /etc/bis/fees-v1.bis --dashboard
```

Create an instance at [the dashboard](http://127.0.0.1:8080/dashboard) or POST `{}` to `/admin/v1/instances`. For the first instance in a fresh workspace, POST the following JSON to `/instances/1/reports`.

```json
{"amount":"100","currency":"EUR","submitted":"2026-12-24"}
```

Expect HTTP 201 and `{"id":"1","quote":{"accepted":true,"fee":"1","reason":"STANDARD"}}`. POST `{"advance_ms":5000}` to `/admin/v1/instances/1/controls`. GET `/instances/1/reports/1` returns the quote and `validation: ACCEPTED`. With the [AMQP listener](messaging.md#connection-settings) enabled, publish the same JSON to exchange `submissions` with routing key `submit`. Read the receipt from queue `reporting`.

| Currency and submission | Amount | Expected fee in v1 | Expected outcome |
| --- | --- | --- | --- |
| EUR on Dec 24, 2026 | 100 | 1 | STANDARD |
| EUR on Dec 25, 2026 | 100 | 0 | WAIVED |
| USD on Dec 25, 2026 | 125.25 | 2.5 | STANDARD, ties round to even |
| GBP on Dec 24, 2026 | 100 | 0 | Rejected with UNSUPPORTED_CURRENCY |

## Write and test a rule

This complete example sets a fee to zero for a preferred client.

```text
script discount@1
input amount decimal
input preferred boolean
let rate = if(preferred, 0, 0.02)
output fee decimal = round(mul(amount, rate), 2)
```

Save as `discount-v1.bis`. Save these independent test cases as `discount.yaml`.

```yaml
- input: { amount: "50", preferred: false }
  expected: { fee: "1" }
- input: { amount: "50", preferred: true }
  expected: { fee: "0" }
```

Run `bis --check-script discount-v1.bis --fixtures discount.yaml`. The JSON report includes `passed: 2`, input and output types and the full `id`. Without fixtures the command prints just the contract. Supply 1–128 pairs as a YAML or JSON list within 1 MiB. BIS stops on the first failure. A compile error identifies its source line. A calculation failure identifies the fixture number and statement line. An expectation mismatch identifies the fixture. The command exits before opening a listener or database.

Copy the report's complete `id` into the scenario's `transforms` mapping under a local alias such as `pricing`. Register the matching file with `--script discount-v1.bis`. Here is the corresponding action for a request whose body matches the input fields.

```yaml
- derive: { as: quote, expr: { transform: [pricing, { get: [body] }] } }
```

Use `{get: [body, trade]}` instead if the object is nested. Access the result through `{get: [vars, quote, fee]}`. A script takes one object with exactly its declared keys and returns an object containing only its output fields. Extra keys, nulls and implicit conversions fail. History assertions cannot call scripts.

## Language

Write one statement per line. Blank lines and lines beginning with `#` after trimming are ignored. Start with `script name@version` using a positive 32-bit version with no leading zeroes. Names begin with an ASCII letter and contain up to 48 ASCII letters, digits or underscores. The words `true` and `false` are reserved. Built-in names are reserved for bundled transformations.

Declare one or more `input name type` lines first. Each subsequent `let name = expression` or `output name type = expression` binds a new immutable name. Later statements may read it. At least one output is required. Branches must have the same type. Earlier declarations cannot be reassigned or shadowed.

| Type | In a script | In a JSON request or result |
| --- | --- | --- |
| `decimal` | Exact numeric literals like `0.015` | Quoted decimal string, up to 12 integer and 6 fractional digits |
| `string` | Double-quoted JSON string | UTF-8 string of up to 256 bytes |
| `boolean` | `true` or `false` | Boolean |
| `date` | Declared ISO date field | Gregorian date string `YYYY-MM-DD`, years 0001 through 9999 |

- `if(condition, yes, no)` evaluates just the selected branch. `all(a,b)` and `any(a,b)` short-circuit. `not(a)` negates a Boolean.
- `eq(a,b)` and `ne(a,b)` compare strings, dates or Booleans of the same type. A date can also be compared with a valid ISO string literal. Decimal comparisons use `dec_eq(a,b)` or `dec_lt(a,b)`.
- `add`, `sub`, `mul` and `div` take two decimals. `round(value, places)` requires a literal number of places from 0 to 6. [BIS decimal rules](business-rules.md) apply at each step. An inexact product fails before a surrounding round can run.

## Pinning and isolation

Register up to 16 files with separate `--script FILE` flags. With single-file startup, `--script` grants operator approval for the reviewed source. During project import, BIS registers sources privately to check compatibility. Execution still requires separate local approval. The [designer](designer.md) lists approved interfaces and pins. The JSON download contains the scenario alone. [Portable projects](projects.md) include declared sources and require independent approval at execution. Copy the script separately under the suggested filename or change the launch command to its actual path.

The pin is `name@version:` followed by the lowercase SHA-256 digest of the UTF-8 source with CRLF normalized to LF. Comments and the final newline count. A digest identifies content and grants no permission. Files are read once. Changes on disk have no effect on a running process.

For an upgrade, check [v2](../examples/fees-v2.bis) against [its fixtures](../examples/fees-v2.yaml). Register both versions, replace the pin in a new revision and launch a new instance. EUR 100 on Dec 24 now costs 1.5. Older instances keep their original result. Preserve the files for every saved and active revision with your backups. Missing or edited files block recovery. Two different sources cannot register under the same name and version. Offline scenario validation leaves SQLite unopened.

Scripts run in-process with a restricted grammar. No host calls, files, network, randomness, clock, instance access, loops, imports, recursion or calls to other transformations are available. Each call gets fresh scalar bindings. Limits are 16 KiB per source file, 32 bindings including inputs and outputs, depth 12 and 256 expression nodes across a script. Execution also spends the shared [transaction budget](business-rules.md#searches-and-failure-boundaries). These limits bound work and value sizes without an OS memory quota or wall-clock timer.

An invalid argument produces `invalid_script_input`. Arithmetic errors retain codes such as `decimal_inexact`, exhausted evaluation returns `expression_limit` and a runtime result contract violation produces `invalid_script_output`. A failed transition discards staged effects. A business rejection is a valid result. See the [design comparison](v1.4-design.md) and [regressions](../tests/support/scripts.rs).
