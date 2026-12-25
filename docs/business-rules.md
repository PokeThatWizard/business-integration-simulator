# Data-driven business rules

Use [schema 5](../examples/reporting-rules.yaml) when the outcome depends on calculations or comparisons between fields. It requires `initial_data` and a [workflow](configuration.md#schema-3). [Messaging](messaging.md) is optional. The same evaluator runs on the server for HTTP, message handlers, events and verification.

Use `{transform: [decode, {get: [body, reference]}]}` with a declared [transformation alias](transformations.md) in scenario expressions. A [script alias](scripting.md) takes an object with the declared scalar fields. History assertions cannot use these aliases.

## Run the reporting example

From an extracted archive with Python 3.11+ run the following command. The script starts its own loopback server and shuts it down.

```sh
python examples/business_rules.py
```

From source, build with `cargo build --locked --release` and pass `target/release/bis` or `target/release/bis.exe` to the script. To work interactively, run `./bis --config examples/reporting-rules.yaml --dashboard` or select **Data-driven reporting** in the [designer](designer.md). For Docker use `/etc/bis/rules.yaml`.

In a new instance, POST [trade.json](../examples/trade.json) to `/instances/1/reports`. Expect 201 and reference `"1"`. Resubmit the same ID to receive 200 and the original reference. Advance the clock by 5,000 ms and then by 10,000 ms. Poll `/instances/1/reports/1`. Technical acceptance remains visible, validation is rejected with `PARTY_COUNT_MISMATCH`, and `correction_required` is true. The declared count was two and the list contained one party.

Change the ID to `trade-43`, add a second party and resubmit. At 30,000 ms report 2 is accepted and report 1 remains rejected. Each queue holds four receipts. Both amounts are the exact string `"0.3"`. The example normalizes IDs by trimming and uppercasing. It treats matching IDs as retries even if other fields change. Use a new ID for corrections. This is an example policy.

For AMQP follow the [connection settings](messaging.md#connection-settings) with the schema 5 file. Publish the same JSON to exchange `submissions`, routing key `submit`. The first handler action skips duplicates. Both paths use the normalized ID for receipt correlation. Subscribe to `reporting` or `audit`. Each has its own copy. Redelivery repeats a committed receipt without rerunning the rule.

## Author an expression

An operator is a one-key mapping with a list of arguments. Use JSON scalars directly. Wrap a literal array or object in `{literal: [value]}`. Inside a template use an object containing only `$expr` for the computed value. Use direct expressions in `when.expr`, `derive.expr`, `skip_if` and verification rows. Expressions never execute code or re-evaluate inserted data.

```yaml
when:
  expr:
    all:
      - { exists: [body, parties] }
      - { eq: [{ get: [body, declared] }, { count: [{ get: [body, parties] }] }] }
actions:
  - derive:
      as: amount
      expr: { mul: [{ get: [body, price] }, { get: [body, quantity] }] }
  - respond:
      status: 200
      json:
        amount: "${vars.amount}"
        small: { $expr: { dec_lt: [{ get: [vars, amount] }, "1"] } }
```

A path starts with a root followed by field names or zero-based integer array indexes. Use `[body, parties, 0, name]` to select the first name. Path names are literal, including dots. A missing field or index fails with `expression_missing`. Use `exists` before an optional read. Null is present. Traversal through a scalar or use of the wrong index type fails with `expression_type`.

| Context | Available roots and behavior |
| --- | --- |
| HTTP conditions and actions | `body` and `path` with a declared parameter name. Action expressions can read earlier `vars`. Literal conditions run first. A false predicate continues in priority and declaration order. An error stops selection. |
| Incoming handler | `body`, `correlation` and earlier `vars`. Optional first action `skip_if` consumes the admitted message without writes if true. |
| Workflow event | `key` and `record`. Every field in `set` sees the same prior record. Receipt JSON and optional `webhook_data` see the staged update. |
| HTTP verification | `entry` contains one retained redacted HTTP interaction. No live clock, request body or collection access. See [verification](verification.md). |

Use `derive: { as: name, expr: ... }` to bind a value for later actions. Use computed fields in stored values, response JSON, publication JSON, event updates and loopback webhook data. Whole-value references retain their existing meaning. Literal rule bodies, `initial_data`, event equality guards and fallback responses stay literal. In a computed slot `{ $expr: { literal: [{ $expr: "data" }] } }` returns an object whose key is literally `$expr`.

## Operations

| Name | Arguments and result |
| --- | --- |
| `get`, `exists` | Path of 1–16 components. Return the value or a presence Boolean. |
| `count` | One array. Return its length. |
| `eq`, `ne` | Two values with exact JSON equality. Different non-null JSON types fail. Null can be compared with any value. |
| `lt`, `le`, `gt`, `ge` | Two unsigned 64-bit integers. |
| `if`, `not`, `all`, `any` | Boolean test and two alternatives, one Boolean, or 1–32 Booleans respectively. Only needed arguments run. Both branches are checked for valid syntax and references. |
| `trim`, `upper`, `lower`, `concat` | One string for whitespace trimming or Unicode case conversion. Concatenate 1–32 strings. |
| `add`, `sub`, `mul`, `div`, `dec_eq`, `dec_lt` | Two decimal strings. Return a decimal string or a Boolean comparison. |
| `round` | Decimal string and integer scale from 0 through 6. Round halfway cases to the even neighbor. |
| `now_ms`, `add_ms`, `utc_day` | Empty list for the current instance time, two unsigned millisecond values for checked addition, or one for the whole day number. Days start at multiples of 86,400,000 ms. |
| `find`, `unique` | Collection name, nonempty relative field path and expected value for `find`. Pass one array to `unique`. |

Use decimal strings throughout YAML, HTTP and AMQP. A leading minus sign is optional. Use 1–12 digits before the decimal point and 1–6 after it when present. Exponents, plus signs, whitespace and JSON numbers are invalid decimal operands. Results omit insignificant zeros and normalize negative zero. For example `{add: ["0.1", "0.2"]}` produces `"0.3"` and `{round: ["2.345", 2]}` produces `"2.34"`. Overflow, division by zero and results that require more than six fractional places fail. Explicit rounding cannot recover an already failed division.

Time values use integers only. The instance clock measures elapsed time. For a UTC day since 1970 supply Unix milliseconds, for example `{utc_day: [{add_ms: [1704067200000, {now_ms: []}]}]}`. Date strings, local time zones and host wall time are unavailable. A scheduled event reads its deadline even when one advance crosses several deadlines.

## Searches and failure boundaries

`{unique: [{find: [reports, [external], "TRADE-42"]}]}` returns null for no match, the key for one match or `ambiguous_match` for more. A search reads only the current instance, including earlier staged writes. All records must have the selected field. Keys are sorted lexicographically, so `"10"` precedes `"2"`. A partial scan never returns a result.

Each HTTP decision including all attempted predicates and the selected program shares a budget. A handler, event or verification plan has its own budget. Limit each expression to depth 16 and 1,024 nodes. A transition may evaluate 1,024 nodes, scan 2,048 rows and 8 MiB of stored JSON, produce 4 MiB of cumulative intermediate JSON and render 1 MiB of template JSON. Counts include repeated reads and selected subexpressions. Existing instance and per-record limits still apply. The webhook envelope can carry up to 16 KiB of derived `data` through a configured loopback webhook. Shared named destinations keep their operator-defined payload policy.

Evaluation errors return 422 or appear in event history and dead-letter reasons. Examples include `expression_limit`, `decimal_overflow`, `decimal_inexact` and `division_by_zero`. No staged ID, record, job or receipt escapes a failed transition. HTTP attempt counts and diagnostic history remain observable. An event failure consumes the job and preserves earlier commits. AMQP admission and handler execution are separate commits. A configured rejection commits normally.

See the [acceptance plan](v1.2-design.md), [HTTP regressions](../tests/support/rules.rs) and [native client checks](../experiments/amqp/lifecycle.py).
