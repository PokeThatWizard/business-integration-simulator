"""Run a private reporting simulation and verify all three HTTP attempts."""
import json
from pathlib import Path
import subprocess
import sys
import urllib.request

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else root / ("bis.exe" if sys.platform == "win32" else "bis")
scenario = root / "examples/reporting-workflow.yaml"
subprocess.run([binary, "--config", scenario, "--validate"], check=True)
process = subprocess.Popen([binary, "--config", scenario, "--port", "0"], stdout=subprocess.PIPE, text=True)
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
    reference = call(reports, {"trade": "T-001", "parties": 2}, 201)["reference"]
    for elapsed, expected in [(0, "PENDING"), (15000, "ACCEPTED")]:
        if elapsed:
            call(admin + "/controls", {"advance_ms": elapsed})
        report = call(f"{reports}/{reference}")["report"]
        if report["technical"] != expected or report["validation"] != expected:
            raise SystemExit("Unexpected receipt state")
        print(f"Report {reference} at {elapsed} ms - {expected}")
    result = call(admin + "/verify", {"expectations": [
        {"method": "POST", "route": "/reports", "status": 201},
        {"method": "GET", "route": "/reports/{id}", "status": 200, "count": 2}
    ]})
    if result.get("passed") is not True or result["matched"] != 3:
        raise SystemExit(f"Verification failed: {result}")
    print("Verified submission and two polls")
finally:
    process.terminate()
    process.wait(timeout=12)
