# Messaging with AMQP 0-9-1

BIS v1.1 embeds a local broker. [Schema 5](business-rules.md) also supports this topology with optional messaging and calculated values. Use [schema 4](../examples/reporting-messaging.yaml) to share an instance between HTTP and AMQP. The default CLI opens only HTTP. Queue inspection and workflow publications also work without enabling the socket.

## Try a rejection

From the extracted archive in PowerShell, install the example client in a temporary environment. The temporary server inherits the disposable password from this shell. Keep it out of scenario files and shell history.

```powershell
python -m venv .venv
.venv/Scripts/python.exe -m pip install pika==1.3.2
$env:BIS_AMQP_PASSWORD = [guid]::NewGuid().ToString("N")
$server = Start-Process -FilePath .\bis.exe -ArgumentList '--config examples/reporting-messaging.yaml --dashboard --amqp-port 5672' -PassThru -WindowStyle Hidden
try {
    Invoke-RestMethod http://127.0.0.1:8080/readyz -MaximumRetryCount 5 -RetryIntervalSec 1
    .venv/Scripts/python.exe examples/messaging.py
    Read-Host "Inspect the dashboard and press Enter to finish"
} finally {
    if (!$server.HasExited) { Stop-Process -Id $server.Id }
    Remove-Item Env:BIS_AMQP_PASSWORD
}
```

On Linux use two terminals from the extracted directory, sharing the disposable password through your local environment. For a source checkout substitute `cargo run --locked --` for `./bis`.

```sh
./bis --config examples/reporting-messaging.yaml --dashboard --amqp-port 5672
# In the client terminal
python3 -m venv .venv
.venv/bin/python -m pip install pika==1.3.2
.venv/bin/python examples/messaging.py
```

The [client](../examples/messaging.py) creates an instance, opens its numeric ID as the AMQP virtual host, submits to exchange `submissions` with key `reject` and advances the clock. Technical acceptance arrives at 5,000 ms and validation rejection at 15,000 ms. It acknowledges both reporting copies and verifies two independent audit copies. Inspect **Message queues** at [the dashboard](http://127.0.0.1:8080/dashboard). Try **Duplicate** on an audit copy and check that the expected count of two now fails.

## Connection settings

- Use `--amqp-port PORT` for IPv4 loopback only. Port 0 chooses a free port. Read the separate AMQP address before the existing HTTP readiness line. HTTP `--bind` has no effect on AMQP.
- Use SASL PLAIN with username `bis`. The local password is the 16–128 byte `BIS_AMQP_PASSWORD`. In [shared mode](shared.md), use the owner's or administrator's simulator key as the password instead. Connections consume an account slot and commands consume its rate budget. Readers can inspect and verify via HTTP. Consumption changes state and requires write access.
- Create an instance with `POST /admin/v1/instances` before connecting. For ID 1, use virtual host `1`. Connect again after reset. Reset removes dynamic resources, restores configured topology and invalidates outstanding work. Deletion or expiry also invalidates the session. Previously transmitted bytes cannot be recalled.
- Plain local TCP only. Keep credentials and synthetic payloads on a trusted host. The Docker image includes `/etc/bis/messaging.yaml`. AMQP clients in Docker must share the BIS container's network namespace to reach its loopback interface. Publishing a host port alone cannot reach this listener. HTTP management still uses the normal Docker port.
- The [shared workspace protections](shared.md) apply to management routes. Anyone with local unauthenticated HTTP access can manage instances and inspect payload previews even when the AMQP socket has a password.

## Schema 4

Extend [schema 3](configuration.md#schema-3) with a required `messaging` map. Keep `initial_data`, `workflow` and HTTP `routes`. See the [complete example](../examples/reporting-messaging.yaml).

| Field | Contract |
| --- | --- |
| `exchanges` | Map of names to `{type: direct}` or `{type: fanout}`. Optional `durable` defaults to false. The default exchange is implicit. |
| `queues` | Map of names to settings. Optional `capacity` is 1–256 active copies, default 64. Optional `durable` defaults to false. |
| `bindings` | List of `{exchange, queue, key}` mappings. Key defaults to empty. Direct uses exact equality. Fanout ignores the key. An exchange sends at most one copy to each destination. |
| `handlers` | One exclusive JSON handler per input queue, with 1–16 ordered managed actions. Use generate_id, retrieve, list, store or schedule. Use `${message.body}`, `${message.correlation_id}` and earlier variables. A handler cannot respond or publish synchronously. Invalid input or a failed handler retains a failed copy without partially applying the actions. |
| `max_attempts` | 1–32 attempts per queue copy including its first delivery, default 3. |
| `retry_ms` | 0–86,400,000 instance milliseconds, default 0. Delays use the scenario clock. |

Use `publish` on an event or as an HTTP action before the final response. Supply a configured named `exchange`, a `json` value, optional literal routing `key` and optional string `correlation_id`. Event values can use whole references `${event.key}` and `${record.field}` for top-level fields after applying the update. HTTP actions use existing managed references. The correlation must resolve to a string. BIS generates a stable message ID within the instance generation.

Publishing to an input queue commits admission first. Its handler runs in a separate transaction. A publisher confirm cannot prove business success. A full required destination or missing route in a scenario publication fails the entire associated transition. A failed scheduled job is consumed and recorded. A failed SQLite checkpoint instead restores the previous state. Receipt redelivery never repeats the record update.

## Inspect and control

Use the following paths under `/admin/v1/instances/{id}`. The [dashboard](management-api.md#dashboard-inspection) uses the same generation and copy identities. Refresh to see changes. Commands use JSON. The examples below are separate request bodies.

- `GET /messages` returns the generation, clock, topology, consumers, retry policy and current copies. Each copy includes a stable event and copy ID, queue, attempt, correlation, due time, state, optional owner session, reason and a lossy UTF-8 preview of the first 512 bytes.
- `POST /messages` requires the current generation. Copy commands also require the observed ID and attempt. A stale target returns 409. Drop a non-outstanding copy, delay a ready or delayed copy, duplicate into a fresh copy or force redelivery within the attempt limit. Forced redelivery of an outstanding copy disconnects its session and requeues other outstanding deliveries. Drop dead letters to release capacity.
- `POST /verify-messages` checks current queue state, independently of HTTP request verification. Supply generation, queue, state and expected count. Optionally filter by attempt and correlation_id. The result includes `passed`, `actual` and `expected`. A stale generation fails with 409. A count of zero cannot establish successful application processing. The interaction history retains bounded AMQP observations. HTTP sequence verification skips those observations and still reports gaps in retained history.

```json
{"generation":0,"command":{"copy":{"id":1,"attempt":0,"action":{"delay":{"ms":500}}}}}
```

Use the strings `"duplicate"`, `"redeliver"` or `"drop"` in place of the delay object. Other command variants include `{"disconnect":{"session":1}}`, `{"queue":{"name":"extra","definition":{}}}`, `{"exchange":{"name":"extra","definition":{"type":"direct"}}}` and `{"bind":{"binding":{"exchange":"receipts","queue":"extra"}}}`. Use `unbind` to remove a dynamic binding. Configured bindings cannot be removed.

```json
{"generation":0,"queue":"audit","state":"ready","count":2,"correlation_id":"demo-42"}
```

## Delivery and recovery

Ready copies are FIFO and consumers with available credit take turns. Outstanding manual deliveries return to the front on disconnect. Explicit requeue also uses the retry policy. Rejection without requeue and exhausted attempts move the copy to `dead`. Automatic acknowledgement can lose a message when a connection breaks. Retry after a lost publisher confirm can create a new event. Correlation does not suppress duplicates.

Use `--database FILE` for durable queues or exchanges. Recovery restores dynamic durable topology, bindings between durable endpoints and persistent messages on durable queues including outstanding attempts. Scenario publications are persistent. Client messages require delivery mode 2. Live sessions and transient deliveries disappear. Configured resources are recreated. The bundled example deliberately uses transient resources. For durable receipts set `durable: true` on both output queues and the receipts exchange before creating a new database. Follow the [backup and migration procedure](compatibility.md).

## Tested subset and limits

The [native comparison](../experiments/amqp/README.md) runs Pika 1.3.2 and RabbitMQ.Client 7.2.0 against RabbitMQ 4.2.4 and BIS. It covers direct routing, durable declarations, confirms, manual acknowledgements, explicit requeue, reconnect, properties and incompatible exchange redeclaration. The [lifecycle checks](../experiments/amqp/lifecycle.py) exercise the reporting flow, competing consumers, independent audit copies, mandatory returns, storage and access.

- Up to 64 concurrent connections, one channel and one active consumer per connection. Heartbeats use elapsed time. The server offers 30 seconds, accepts up to 30, and applies a 120-second idle read limit when disabled. Handshake and command I/O have ten-second timeouts. Frames negotiate between 4,096 and 131,072 bytes. Bodies are limited to 1 MiB.
- Per instance allow 32 named exchanges, 32 queues, 128 bindings and 256 total retained copies, including dead letters. Payloads, headers and routing metadata count toward a 4 MiB budget across copies. Names use 1–128 ASCII letters, digits, dot, underscore or hyphen and cannot start with `amq.`. Routing keys and correlation IDs are limited to 255 bytes.
- Default exchange routing uses the queue name. Use direct or fanout, named queues, passive checks, bind and unbind, publish, mandatory return, confirms, consume, cancel, ack, reject and nack. Set per-consumer prefetch before subscribing, up to 256. Zero uses the instance limit.
- Unsupported features include topic routing, transactions, server-named or exclusive queues, auto-delete, queue deletion, polling with basic.get, arbitrary declaration arguments, expiry, TLS, broker administration and clustering. Unsupported methods can close a channel. Invalid frames, authorization failures or unsupported content can terminate the connection. Test your client's options before relying on compatibility.
