# Shared workspaces

Use one BIS process with synthetic data. Shared mode is opt-in for schema 2, 3 or 4. See [AMQP access](messaging.md#connection-settings) for the loopback listener. It protects the management API and simulated requests. The [authentication scenario](../examples/authentication.yaml) separately exercises your client's handling of test credentials. You can run that scenario locally without enabling shared access.

Review the [deployment checklist](operations.md#deployment-checklist) before enabling remote access. The optional [metrics endpoint](operations.md#diagnostics) requires an administrator key in shared mode.

## First launch

From the repository root in PowerShell, create a private policy under the ignored `local` directory. From a release archive use `.\bis.exe` in place of `cargo run --locked --`.

```powershell
New-Item -ItemType Directory -Force local | Out-Null
$key = cargo run --locked -- --init-shared local/shared.json
cargo run --locked -- --config examples/authentication.yaml --dashboard --shared local/shared.json
```

The first command that invokes BIS writes a new policy and returns a random administrator key once. It refuses to overwrite a file. Keep the key in a secret manager. To sign in at [the dashboard](http://127.0.0.1:8080/dashboard), copy the key before starting the server. The page holds it in memory. Reload, sign out or navigate to another page to discard the key. Opening the designer requires another sign-in.

The listener serves plain HTTP. Use a dedicated origin, a private network and a trusted reverse proxy with TLS for remote use. Bind to loopback or restrict the container network so clients cannot bypass the proxy. Reject unexpected hosts, limit connections, request sizes and slow clients at the proxy. Disable caching and redact `X-BIS-Key`, `Authorization`, mock credentials and request bodies from logs. Keep the policy, writable volume, backups and any receiver credentials under operator control. Use synthetic data only.

For Docker Compose, create the same policy first. Stop the foreground server before reusing its port. The [Compose file](../compose.shared.yaml) mounts a read-only policy and uses a named SQLite volume, a 128 MiB database cap and one day of interaction retention. UID 10001 must be able to read the file. Restrict its host permissions. Set `BIS_IMAGE=bis:1.0.0` for a local build or use the default public version. Set `BIS_PORT` to change the host port.

```sh
docker compose -f compose.shared.yaml up -d
curl -i http://127.0.0.1:8080/readyz
docker compose -f compose.shared.yaml down
```

Both `GET /healthz` and `GET /readyz` on managed servers return 204 after initialization. They indicate a live, initialized process. They do not probe external receivers or available disk space. Probes and enabled static dashboard assets are public. Protected requests require exactly one `X-BIS-Key` header. The simulator removes it before matching. There is no cookie or query-string credential.

## Mock authentication walkthrough

Use the administrator key from setup or a tester's key in PowerShell. Run the server in a separate terminal. This example starts a fresh instance, requests a token with synthetic Basic credentials for `demo:demo`, submits a report and fast-forwards to expiry. A 401 from the scenario has code `invalid_token`. A 401 from BIS has code `invalid_key` and never consumes a simulated request.

```powershell
$origin = 'http://127.0.0.1:8080'
$access = @{ 'X-BIS-Key' = $key }
$api = "$origin/admin/v1/instances"
$instance = Invoke-RestMethod $api -Method Post -Headers $access
$base = $origin + $instance.base_path
$token = Invoke-RestMethod "$base/oauth/token" -Method Post -Headers ($access + @{ Authorization = 'Basic ZGVtbzpkZW1v' })
$auth = $access + @{ Authorization = "Bearer $($token.access_token)" }
Invoke-RestMethod "$base/reports" -Method Post -Headers $auth
Invoke-RestMethod "$api/$($instance.id)/controls" -Method Post -Headers $access -ContentType application/json -Body '{"advance_ms":5000}'
Invoke-WebRequest "$base/reports" -Method Post -Headers $auth -SkipHttpErrorCheck | Select-Object StatusCode
$next = Invoke-RestMethod "$base/oauth/refresh" -Method Post -Headers $access -ContentType application/json -Body '{"refresh_token":"demo-refresh"}'
Invoke-RestMethod "$base/reports" -Method Post -Headers ($access + @{ Authorization = "Bearer $($next.access_token)" })
```

Use PowerShell 7 for `-SkipHttpErrorCheck`. The mock also accepts `X-API-Key: demo-key` and returns 403 for `Authorization: Bearer demo-reader`. Initial issue requires the idle state. Refresh is allowed after expiry and returns a different fixed token valid for another five virtual seconds. Reset to replay the original flow. These values model one synthetic session per instance. No real OAuth exchange or token validation takes place.

## Account policy

Use `bis --generate-key` for each additional account. Give the user the returned `key` securely. Add only its `key_sha256` to the file. To rotate a key, replace the digest. To revoke access, remove the user and restart. Recreate the container after replacing a bind-mounted file. Keep names stable and never recycle a name since ownership and reader grants reference it. Administrators can remove orphaned instances. Keep a working administrator during rotation.

```json
{
  "users": [
    {"name":"ops","role":"admin","key_sha256":"<64 lowercase hex characters>"},
    {"name":"qa","role":"tester","key_sha256":"<another generated digest>"}
  ],
  "instances_per_user":4,
  "requests_per_minute":600,
  "instance_ttl_seconds":86400,
  "destinations":[]
}
```

The example shows placeholders. Use generated 256-bit random keys. The digest covers the ASCII hex key as supplied. Passwords and user-chosen phrases are unsuitable. The JSON file must fit 1 MiB. Names use 1–48 ASCII letters, digits, underscores or hyphens. Supply 1–64 unique accounts with distinct digests, including an admin. Unknown fields fail startup.

| Role | Scope |
| --- | --- |
| Viewer | List visible instances and inspect granted instances, including full dashboard snapshots, history exports and verification. |
| Tester | Viewer privileges plus creation from startup or published catalog revisions, simulation, controls, sharing, reset and deletion of own instances. |
| Developer | Tester privileges plus designer operations and management of all shared scenario definitions. |
| Admin | Manage all instances and definitions. Review the roster and audit log. Account changes remain file-based. |

Authenticated users can list the catalog when enabled. Treat developers as trusted publishers. All simulated methods require write access, including GET. Hidden instances return 404. Forbidden operations on visible resources return 403. The [management API](management-api.md) also supports the following.

| Request under `/admin/v1/` | Behavior |
| --- | --- |
| `GET session` | User, role and limits. Admins also see user names and roles. Local mode returns `{"shared":false}`. |
| `GET audit` | Admin only. Latest 256 authentication failures and completed protected requests in process memory, oldest first. Includes timestamp, actor when known, operation, optional instance ID and HTTP status. No raw paths, headers or bodies. This diagnostic history clears on restart. |
| `PUT instances/1/access` | Owner or admin replaces readers with `{"readers":["qa"]}`. An empty list revokes all grants. Readers can see records and the reader list. |
| `POST instances/1/redeliver` | Queue the latest retained failed HTTPS notice once, without reapplying the event. Returns 202 or 409 when unavailable. |

Each account gets 1–32 active instances within the existing global 32, 1–60,000 requests per fixed 60-second window starting at the first protected request and eight concurrent handlers. Excess creation returns 409. Excess traffic returns 429. Shared body reads time out after 30 seconds. Set a lifetime of 1–2,592,000 seconds from creation. The UTC expiry in `access.expires_ms` survives restart and reset. The server checks expiry on access and sweeps each second. Plan for a reliable system clock. Expiry deletes the instance and its history. Use the existing [storage and retention limits](workspace.md) for additional bounds. Use a fresh database for shared mode. Switching between local and shared access on an existing database fails startup.

## HTTPS webhooks

Replace the loopback URL in [webhook.yaml](../examples/webhook.yaml) with `webhook: "destination:receipts"`. Add an entry like this to `destinations`, replacing the documentation address and name with a receiver you control.

```json
{
  "name":"receipts",
  "url":"https://receiver.example:443/notify",
  "address":"192.0.2.10",
  "attempts":3,
  "timeout_ms":2000,
  "backoff_ms":250,
  "bearer_env":"BIS_RECEIVER_TOKEN",
  "payload":{"reference":"$key","event":"$event","generation":"$generation"}
}
```

The operator approves up to 32 unique destinations. Only approve trusted IPs. The socket connects to the literal address without DNS or a proxy. The HTTPS URL fixes the verified hostname, explicit port and absolute path. Credentials, queries, fragments and redirects are unsupported. The default trust store uses WebPKI roots. Optional `ca_der` names a local file containing one DER trust anchor, replacing public roots for that receiver. Optional `bearer_env` names an environment variable containing the receiver token. Never put secrets in scenario files or payloads. Missing credentials and invalid policies prevent startup.

An omitted or empty payload sends the standard [notice](configuration.md#local-webhooks). A custom map accepts up to 16 named fields. Values are literal strings up to 256 bytes or whole-field references `$instance_id`, `$generation`, `$event`, `$key`, `$time_ms`. Numeric references stay numeric. Use only synthetic keys. Enabling `--catalog-webhooks` lets developers reference any approved receiver and testers trigger those scenarios. Keep it off unless intended. Shared mode rejects plain HTTP. Named destinations need shared mode. Recovery checks both current and pinned definitions.

Trigger the example with `{"trigger":"notify","key":"sample"}` at `POST /admin/v1/instances/1/controls`. Filter history by `WEBHOOK`. Each attempt has 100–10,000 ms through response headers. Retry transport failures, timeouts, 408, 429 and 5xx up to 1–5 total attempts. The real-time wait starts at 10–5,000 ms and doubles after each retryable failure. It does not depend on virtual time. A 2xx succeeds. Other responses stop immediately. History shows `webhook_retry`, `webhook_exhausted`, `webhook_rejected` or `delivered`. Queue overflow is recorded separately. A failed terminal notice can be retried from the dashboard. The most recent failure replaces the prior one. Queued work and manual retry state are in memory. Reset, deletion, expiry and restart discard them. Receivers must tolerate duplicates and already transmitted requests.
