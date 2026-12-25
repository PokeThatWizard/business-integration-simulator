"""Check the same synthetic reference against both pinned parser versions."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import urllib.request

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else root / ("bis.exe" if sys.platform == "win32" else "bis")
source = (root / "examples/reporting-references.yaml").read_text(encoding="utf-8")


def check(path, version, sequence):
    command = [binary, "--config", path, "--allow-transform", f"fixed_reference@{version}"]
    subprocess.run(command + ["--validate"], check=True)
    with subprocess.Popen(command + ["--port", "0"], stdout=subprocess.PIPE, text=True) as process:
        try:
            replay(process, version, sequence)
        finally:
            process.terminate()
            process.wait(timeout=12)


def replay(process, version, sequence):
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
    expected = dict(country="BG", date="2026-12-25", sequence=sequence)
    result = call(reports, {"reference": "BG2026122500012345"}, 201)
    if result != {"id": "1", "decoded": expected}:
        raise SystemExit(f"Unexpected result {result}")
    call(admin + "/controls", {"advance_ms": 5000})
    if call(reports + "/1") != {"decoded": expected, "validation": "ACCEPTED"}:
        raise SystemExit("Unexpected validation")
    print(f"fixed_reference@{version} -> {json.dumps(expected)}")


with tempfile.TemporaryDirectory() as directory:
    scenario = Path(directory) / "scenario.yaml"
    for version, sequence in [(1, 12345), (2, "00012345")]:
        scenario.write_text(source.replace("fixed_reference@1", f"fixed_reference@{version}"), encoding="utf-8")
        check(scenario, version, sequence)
