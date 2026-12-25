"""Create, inspect and replay a synthetic project with a separately trusted pin."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import urllib.request
import zipfile

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else root / ("bis.exe" if sys.platform == "win32" else "bis")
pin = "fees@1:06102c2c0d7bea63a6bd2723bbfa633c8b2bf59b721dc30ef2e50beb242a7e39"


def run(*args, reject=False):
    result = subprocess.run([binary, *args], capture_output=True, timeout=20)
    if reject == (result.returncode == 0):
        raise SystemExit(f"Unexpected result from {args[0]}: {result.stderr!r}")
    return result.stderr if reject else result.stdout


with tempfile.TemporaryDirectory() as folder:
    base = Path(folder)
    source = base / "reports"
    package = base / "reports.bisproj"
    copy = base / "copy.bisproj"
    run("init", source)
    run("init", source, reject=True)
    (source / "private.txt").write_text("excluded", encoding="utf-8")
    run("validate", source)
    info = json.loads(run("inspect", source))
    assert info["required_transforms"] == [pin]
    run("package", source, "--output", package)
    run("package", source, "--output", package, reject=True)
    run("package", source, "--output", copy)
    assert package.read_bytes() == copy.read_bytes()
    with zipfile.ZipFile(package) as archive:
        manifest = json.loads(archive.read("bis.lock"))["files"]
        assert archive.namelist() == sorted([*manifest, "bis.lock"])
        assert "private.txt" not in manifest
        for path, digest in manifest.items():
            assert hashlib.sha256(archive.read(path)).hexdigest() == digest
    assert info == json.loads(run("inspect", package))
    run("test", package, reject=True)
    run("run", package, "--allow-transform", "fees@1", reject=True)
    local = run("test", source, "--allow-transform", pin)
    assert local == run("test", package, "--allow-transform", pin)
    steps = json.loads(local)["results"][0]["steps"]
    assert [s["status"] for s in steps] == [201] * 3 + [200] * 7
    assert steps[0]["json_sha256"] == "228571e2cbf147bfbf2f21fb8e03fac29f1a9d3107d827abaebd08c004452f45"
    process = subprocess.Popen([binary, "run", package, "--allow-transform", pin, "--port", "0"],
                               stdout=subprocess.PIPE, text=True)
    try:
        line = process.stdout.readline()
        assert line.startswith("Listening on http://127.0.0.1:")
        url = line.split()[-1]
        with urllib.request.urlopen(url + "/admin/v1/instances", data=b"{}", timeout=5) as response:
            assert json.load(response)["id"] == 1
        data = (source / "fixtures/holiday.json").read_bytes()
        request = urllib.request.Request(url + "/instances/1/reports", data=data,
                                         headers={"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=5) as response:
            assert json.load(response)["quote"] == {"accepted": True, "fee": "0", "reason": "WAIVED"}
    finally:
        process.terminate()
        process.wait(timeout=12)
    plan = source / "tests/reporting.yaml"
    plan.write_text(plan.read_text().replace("STANDARD", "OTHER"), encoding="utf-8")
    assert b"bis.lock" in run("validate", source, reject=True)
    run("lock", source)
    assert b"step 1" in run("test", source, "--allow-transform", pin, reject=True)
    print("Portable project verified", hashlib.sha256(package.read_bytes()).hexdigest())
