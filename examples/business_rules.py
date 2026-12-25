"""Verify exact amounts, duplicate handling, rejection and correction."""
import json
from pathlib import Path
import subprocess
import sys
import urllib.request

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else root / ("bis.exe" if sys.platform == "win32" else "bis")
scenario = root / "examples/reporting-rules.yaml"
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
    trade = json.loads((root / "examples/trade.json").read_text())
    for number, result in [(1, "REJECTED"), (2, "ACCEPTED")]:
        if number == 2:
            trade = dict(trade, trade_id="trade-43", parties=["A", "B"])
        created = call(reports, trade, 201)
        if created != {"reference": str(number)} or call(reports, trade) != created:
            raise SystemExit("A retry changed the reference")
        call(admin + "/controls", {"advance_ms": 5000})
        check = call(f"{reports}/{number}")["report"]
        if (check["technical"], check["validation"]) != ("ACCEPTED", "PENDING"):
            raise SystemExit("Unexpected technical receipt")
        call(admin + "/controls", {"advance_ms": 10000})
        poll = call(f"{reports}/{number}")
        row = poll["report"]
        reason = "PARTY_COUNT_MISMATCH" if number == 1 else None
        if (row["validation"], row["amount"], row["reason"], poll["correction_required"]) != (
                result, "0.3", reason, number == 1):
            raise SystemExit("Unexpected validation result")
        print(f"Report {number} at {row['checked_ms']} ms - {result}, amount {row['amount']}")
    for queue in ["audit", "reporting"]:
        check = call(admin + "/verify-messages", {
            "generation": 0, "queue": queue, "state": "ready", "count": 4})
        if not check["passed"]:
            raise SystemExit(f"Unexpected receipt count in {queue}")
    print("Verified retries and four receipts in each queue")
finally:
    process.terminate()
    process.wait(timeout=12)
