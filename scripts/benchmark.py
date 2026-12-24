"""Replay a fixed reporting workload against a release binary. Run from repository root."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import http.client
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from math import ceil
from pathlib import Path
import platform
from queue import Queue
from statistics import median
import subprocess
import tempfile
import threading
import time

CLOCK = time.perf_counter
API = "/admin/v1/instances"
REPORT = Path("examples/report.json").read_bytes()
SCENARIO = "examples/reporting-workflow.yaml"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def peak_mib(pid):
    if platform.system() == "Windows":
        size = subprocess.check_output(
            ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
             f"(Get-Process -Id {int(pid)}).PeakWorkingSet64"], text=True)
        return int(size) / 1048576
    status = Path(f"/proc/{pid}/status").read_text().splitlines()
    return int(next(line for line in status if line.startswith("VmHWM:")).split()[1]) / 1024


@contextmanager
def server(binary, scenario, database=None):
    command = [binary, "--config", scenario, "--port", "0"]
    if database:
        command += ["--database", str(database)]
    proc = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    try:
        line = proc.stdout.readline().strip()
        require(line.startswith("Listening on http://127.0.0.1:"), "startup failed")
        yield proc, int(line.rsplit(":", 1)[1])
    finally:
        proc.kill()
        proc.wait()
        proc.stdout.close()


def request(conn, method, path, body=b"", status=200):
    start = CLOCK()
    conn.request(method, path, body)
    response = conn.getresponse()
    data = response.read()
    end = CLOCK()
    require(response.status == status, (path, response.status, data[:128]))
    return json.loads(data), (end - start) * 1000


def percentiles(values):
    ordered = sorted(values)
    return [round(ordered[ceil(len(ordered) * p / 100) - 1], 3) for p in (50, 95, 99)]


def reporting(binary, directory, clients, persistent, cycles):
    database = directory / "workspace.sqlite" if persistent else None
    with server(binary, SCENARIO, database) as (proc, port):
        started = []
        barrier = threading.Barrier(clients + 1, action=lambda: started.append(CLOCK()), timeout=30)

        def client(_):
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
            samples = {k: [] for k in ("submit", "poll", "batch", "advance", "reset")}
            try:
                info, _ = request(conn, "POST", API, status=201)
                instance = API + "/" + str(info["id"])
                path = info["base_path"] + "/reports"
                barrier.wait()
                for cycle in range(cycles):
                    def run(kind, method, url, data=b"", status=200):
                        result, elapsed = request(conn, method, url, data, status)
                        samples[kind].append(elapsed)
                        return result

                    for ref, suffix in (("1", ""), ("2", "?outcome=reject")):
                        result = run("submit", "POST", path + suffix, REPORT, 201)
                        require(result["reference"] == ref, "wrong reference")
                    for advance, technical, validation in (
                            (5000, "ACCEPTED", "PENDING"), (10000, "ACCEPTED", "ACCEPTED")):
                        state = run("advance", "POST", instance + "/controls",
                                    json.dumps({"advance_ms": advance}).encode())
                        require(state["workflow"]["now_ms"] == (5000 if advance == 5000 else 15000),
                                "wrong virtual clock")
                        first = run("poll", "GET", path + "/1")["report"]
                        second = run("poll", "GET", path + "/2")["report"]
                        require(first["technical"] == second["technical"] == technical, "technical")
                        require(first["validation"] == validation, "acceptance")
                        require(second["validation"] == ("PENDING" if advance == 5000 else "REJECTED"),
                                "rejection")
                        batch = run("batch", "GET", path)
                        require(batch == {"1": first, "2": second}, "batch mismatch")
                    reset = run("reset", "POST", instance + "/reset")
                    require(reset["generation"] == cycle + 1 and reset["records"] == 0, "reset")
                return samples
            finally:
                conn.close()

        with ThreadPoolExecutor(max_workers=clients) as workers:
            jobs = [workers.submit(client, i) for i in range(clients)]
            barrier.wait()
            rows = [job.result() for job in jobs]
            duration = CLOCK() - started[0]
        grouped = {kind: [v for row in rows for v in row[kind]] for kind in rows[0]}
        samples = sum(grouped.values(), [])
        return dict(requests=len(samples), seconds=duration, rps=len(samples) / duration,
                    peak_mib=peak_mib(proc.pid), db_mib=database.stat().st_size / 1048576 if database else 0,
                    latency=percentiles(samples), **{k: percentiles(v) for k, v in grouped.items()})


def callbacks(binary, directory, cycles):
    arrivals = Queue()

    class Receiver(BaseHTTPRequestHandler):
        def do_POST(self):
            data = self.rfile.read(int(self.headers["Content-Length"]))
            arrivals.put((CLOCK(), json.loads(data)))
            self.send_response_only(204)
            self.end_headers()

    with HTTPServer(("127.0.0.1", 0), Receiver) as httpd:
        scenario = directory / "callback.yaml"
        source = Path("examples/webhook.yaml").read_text()
        scenario.write_text(source.replace(":8123/", f":{httpd.server_port}/"))
        thread = threading.Thread(target=httpd.serve_forever, daemon=True)
        thread.start()
        try:
            with server(binary, str(scenario)) as (proc, port):
                conn = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
                request(conn, "POST", API, status=201)
                values = []
                started = CLOCK()
                for _ in range(cycles):
                    start = CLOCK()
                    request(conn, "POST", API + "/1/controls", b'{"trigger":"notify","key":"sample"}')
                    arrived, data = arrivals.get(timeout=10)
                    require(data["event"] == "notify" and data["key"] == "sample", "notice")
                    values.append((arrived - start) * 1000)
                duration = CLOCK() - started
                conn.close()
                return dict(requests=cycles, seconds=duration, latency=percentiles(values),
                            peak_mib=peak_mib(proc.pid))
        finally:
            httpd.shutdown()
            thread.join()


# Reference host budgets based on the v0.9 medians, allowing for OS noise.
def check_budget(name, row):
    minimum_rps, maximum_p99_ms = {
        "memory1": (2500, 2), "memory4": (3500, 5),
        "sqlite1": (250, 12), "sqlite4": (250, 40), "callback": (0, 5),
    }[name]
    require(row.get("rps", 0) >= minimum_rps, (name, "throughput"))
    require(row["latency"][2] <= maximum_p99_ms, (name, "p99"))
    require(row["peak_mib"] <= 32 and row.get("db_mib", 0) <= 1, (name, "resources"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--cycles", type=int, default=30)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    require(args.runs > 0 and args.cycles > 0, "positive counts required")
    if args.check:
        require(args.runs == 3 and args.cycles == 30, "use the reference workload for budgets")
    binary = str(args.binary.resolve())
    print(subprocess.check_output([binary, "--version"], text=True).strip(),
          platform.platform(), platform.processor(), "report bytes", len(REPORT))
    cases = {"memory1": (1, False), "memory4": (4, False),
             "sqlite1": (1, True), "sqlite4": (4, True), "callback": None}
    for name, case in cases.items():
        rows = []
        for _ in range(args.runs):
            with tempfile.TemporaryDirectory() as tmp:
                row = (reporting(binary, Path(tmp), *case, args.cycles) if case
                       else callbacks(binary, Path(tmp), args.cycles))
                rows.append(row)
        summary = {}
        for key in rows[0]:
            values = [r[key] for r in rows]
            summary[key] = ([round(median(v), 3) for v in zip(*values)]
                            if isinstance(values[0], list) else round(median(values), 3))
        print(name, json.dumps(summary), flush=True)
        if args.check:
            check_budget(name, summary)


if __name__ == "__main__":
    main()
