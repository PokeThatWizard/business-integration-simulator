"""Check both scripts and run the fee schedule over HTTP on a private server."""
import json
from pathlib import Path
import subprocess
import sys
import urllib.request

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else root / ("bis.exe" if sys.platform == "win32" else "bis")
examples = root / "examples"
for version in (1, 2):
    script = examples / f"fees-v{version}.bis"
    result = subprocess.check_output([binary, "--check-script", script, "--fixtures", script.with_suffix(".yaml")])
    checked = json.loads(result)
    if checked["passed"] != 4:
        raise SystemExit("Missing fee fixtures")
    print(f'{checked["id"]} passed four fixtures')

command = [binary, "--config", examples / "reporting-fees.yaml", "--script", examples / "fees-v1.bis"]
subprocess.run(command + ["--validate"], check=True)
process = subprocess.Popen(command + ["--port", "0"], stdout=subprocess.PIPE, text=True)
try:
    line = process.stdout.readline().strip()
    if not line.startswith("Listening on http://127.0.0.1:"):
        raise SystemExit("Server did not start")
    origin = line.split()[-1]

    def call(path, body=None, expected=200):
        payload = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(origin + path, data=payload, headers={"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=10) as response:
            if response.status != expected:
                raise SystemExit(f"Unexpected status {response.status}")
            return json.load(response)

    api = "/admin/v1/instances"
    instance = call(api, {}, 201)
    admin = f"{api}/{instance['id']}"
    reports = instance["base_path"] + "/reports"
    cases = [("EUR", 24, "1", "STANDARD"), ("EUR", 25, "0", "WAIVED"),
             ("USD", 25, "2", "STANDARD"), ("GBP", 24, "0", "UNSUPPORTED_CURRENCY")]
    for number, (currency, day, fee, reason) in enumerate(cases, 1):
        data = dict(currency=currency, submitted=f"2026-12-{day}", amount="100")
        quote = dict(accepted=currency != "GBP", fee=fee, reason=reason)
        if call(reports, data, 201) != dict(id=str(number), quote=quote):
            raise SystemExit("Unexpected fee calculation")
        call(admin + "/controls", {"advance_ms": 5000})
        status = "ACCEPTED" if quote["accepted"] else "REJECTED"
        if call(f"{reports}/{number}") != dict(quote=quote, validation=status):
            raise SystemExit("Unexpected validation result")
        print(f"{currency} {data['submitted']} - {status}, fee {fee}, {reason}")
finally:
    process.terminate()
    process.wait(timeout=12)
