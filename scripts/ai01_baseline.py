"""Replay AI-01 against disposable BIS processes using direct HTTP only."""
import argparse
from collections import Counter
from contextlib import contextmanager
import hashlib
import http.client
import json
from pathlib import Path
import secrets
from statistics import median
import subprocess
import tempfile
from threading import Timer
from time import perf_counter

EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
API = "/admin/v1/instances"
REPORT = json.loads((EXAMPLES / "report.json").read_bytes())
PLAN = json.loads((EXAMPLES / "verify.json").read_bytes())


def require(condition, label):
    if not condition:
        raise RuntimeError(label)


@contextmanager
def server(binary, scenario, retention=256):
    keys = {role: secrets.token_hex(32) for role in ("admin", "tester", "viewer")}
    users = [dict(name=role, role=role, key_sha256=hashlib.sha256(key.encode()).hexdigest())
             for role, key in keys.items()]
    with tempfile.TemporaryDirectory() as folder:
        policy = Path(folder) / "policy.json"
        policy.write_text(json.dumps(dict(users=users, instances_per_user=2,
                                          requests_per_minute=600, instance_ttl_seconds=300)))
        args = [binary, "--config", EXAMPLES / scenario, "--port", "0", "--shared", policy,
                "--history-limit", str(retention)]
        with subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                              text=True) as proc:
            deadline = Timer(30, proc.kill)
            deadline.start()
            try:
                ready = proc.stdout.readline().strip()
                prefix = "Listening on http://127.0.0.1:"
                require(ready.startswith(prefix), "BIS startup failed")
                yield int(ready[len(prefix):]), keys["tester"], keys["viewer"]
            finally:
                deadline.cancel()
                deadline.join()
                if proc.poll() is None:
                    proc.kill()


class Client:
    def __init__(self, port, key, trace):
        self.port = port
        self.trace = trace
        self.headers = {"Content-Type": "application/json"}
        if key:
            self.headers["X-BIS-Key"] = key

    def call(self, method, path, body=None, status=200, fault=None):
        channel = "management" if path.startswith(API) else "traffic"
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        try:
            conn.request(method, path, None if body is None else json.dumps(body), self.headers)
            try:
                response = conn.getresponse()
                data = response.read()
            except (http.client.IncompleteRead, http.client.RemoteDisconnected,
                    ConnectionResetError, ConnectionAbortedError):
                if fault == "disconnect":
                    self.trace.append((channel, method, "disconnect"))
                    return
                raise
            require(fault != "disconnect", "first submission received a complete reply")
            require(response.status == status, (method, path, status, response.status))
            self.trace.append((channel, method, response.status))
            if fault == "malformed":
                require(data == b"{", "expected broken receipt")
            elif data:
                return json.loads(data)
        finally:
            conn.close()


def create(client, scenario):
    info = client.call("POST", API, {}, 201)
    require(info["scenario"] == scenario and info["generation"] == info["interactions"] == 0
            and info["workflow"]["clock"] == "virtual" and info["workflow"]["now_ms"] == 0
            and info["base_path"] == "/instances/" + str(info["id"]), "dirty start")
    client.trace.append(("start", info["id"], scenario, info.get("revision"),
                         info["generation"], info["interactions"]))
    return API + "/" + str(info["id"]), info["base_path"]


def advance(client, admin, delta, expected):
    state = client.call("POST", admin + "/controls", {"advance_ms": delta})
    require(state["workflow"]["now_ms"] == expected, "clock mismatch")


def submit_pair(traffic, base):
    for ref, suffix in (("1", ""), ("2", "?outcome=reject")):
        reply = traffic.call("POST", base + "/reports" + suffix, REPORT, 201)
        require(reply["reference"] == ref, "wrong reporting reference")


def receipts(traffic, base, now):
    reports = base + "/reports"
    expected = {}
    for ref in ("1", "2"):
        reply = traffic.call("GET", reports + "/" + ref)
        rejected = ref == "2" and now == 15000
        expected[ref] = dict(trade=REPORT, technical="ACCEPTED" if now >= 5000 else "PENDING",
                             validation=("REJECTED" if rejected else "ACCEPTED")
                             if now == 15000 else "PENDING")
        require(reply["report"] == expected[ref] and reply.get("correction_required", False)
                is rejected, ("individual receipt", ref, now))
    require(traffic.call("GET", reports) == expected, ("batch", now))


def reporting(owner, traffic, viewer, anonymous):
    admin, base = create(owner, "reporting-workflow")
    submit_pair(traffic, base)
    receipts(traffic, base, 0)
    advance(owner, admin, 5000, 5000)
    receipts(traffic, base, 5000)
    advance(owner, admin, 10000, 15000)
    receipts(traffic, base, 15000)
    history = owner.call("GET", admin + "/interactions")
    require([row["sequence"] for row in history] == list(range(1, 16)), "history gap")
    require([row["rule"] for row in history if row["method"] == "EVENT"]
            == ["technical", "technical", "accept", "reject"], "event order")


def isolation(owner, traffic, viewer, anonymous):
    a, first = create(owner, "reporting-workflow")
    b, second = create(owner, "reporting-workflow")
    require(a != b and first != second, "same instance")
    for admin, base in ((a, first), (b, second)):
        submit_pair(traffic, base)
        advance(owner, admin, 14999, 14999)
    reset = owner.call("POST", a + "/reset")
    require(reset["generation"] == 1 and reset["interactions"] == 4, "reset cursor")
    owner.trace.append(("reset", reset["id"], reset["generation"], reset["interactions"]))
    plan = {"expectations": [{"method": "POST", "route": "/reports", "count": 2}]}
    require(owner.call("POST", a + "/verify", plan)["passed"] is True, "old evidence")
    plan["after_sequence"] = reset["interactions"]
    plan["expectations"][0]["generation"] = reset["generation"]
    fresh = owner.call("POST", a + "/verify", plan)
    require(fresh["passed"] is False and fresh["reason"] == "missing_request", "stale pass")
    advance(owner, a, 15000, 15000)
    require(traffic.call("GET", first + "/reports") == {}, "stale work")
    advance(owner, b, 1, 15000)
    receipts(traffic, second, 15000)


def retries(owner, traffic, viewer, anonymous):
    admin, base = create(owner, "receipt-retries")
    traffic.call("POST", base + "/reports", fault="disconnect")
    state = owner.call("GET", admin)
    require(state["records"] == state["workflow"]["pending"] == 1, "lost commit")
    reply = traffic.call("POST", base + "/reports", status=201)
    require(reply["reference"] == "1", "retry changed reference")
    poll = base + "/institutions/ACME/reports/1"
    traffic.call("GET", poll, status=503)
    traffic.call("GET", poll, fault="malformed")
    advance(owner, admin, 5000, 5000)
    verify = admin + "/verify"
    missing = owner.call("POST", verify, PLAN)
    require(missing["passed"] is False and missing["reason"] == "missing_request"
            and missing["expectation"] == 5, "missing poll")
    receipt = traffic.call("GET", poll)
    require(receipt == dict(institution="ACME", reference="1", report={"technical": "ACCEPTED"}),
            "final receipt")
    history = owner.call("GET", admin + "/interactions")
    require(history[4]["method"] == "EVENT" and "ACME" not in json.dumps(history), "history")
    result = owner.call("POST", verify, PLAN)
    require(result["passed"] is True and result["matched"] == 5
            and result["through_sequence"] == 6, "five attempts")
    traffic.call("GET", poll)
    extra = owner.call("POST", verify, PLAN)
    require(extra["passed"] is False and extra["reason"] == "unexpected_request"
            and extra["actual"]["sequence"] == 7, "extra poll")


def incomplete(owner, traffic, viewer, anonymous):
    admin, base = create(owner, "receipt-retries")
    poll = base + "/institutions/ACME/reports/1"
    traffic.call("GET", poll, status=503)
    traffic.call("GET", poll, fault="malformed")
    error = owner.call("POST", admin + "/verify", PLAN, 409)
    require(error["error"] == "history_incomplete", "eviction")


def permissions(owner, traffic, viewer, anonymous):
    anonymous.call("POST", API, status=401)
    viewer.call("POST", API, status=403)
    admin, base = create(owner, "reporting-workflow")
    create(owner, "reporting-workflow")
    owner.call("POST", API, status=409)
    viewer.call("GET", admin, status=404)
    owner.call("PUT", admin + "/access", {"readers": ["viewer"]})
    viewer.call("GET", admin)
    viewer.call("POST", admin + "/controls", {"advance_ms": 1}, 403)
    viewer.call("GET", base + "/reports", status=403)
    viewer.call("DELETE", admin, status=403)
    owner.call("PUT", admin + "/access", {"readers": []})
    viewer.call("GET", admin, status=404)
    state = owner.call("GET", admin)
    require(state["interactions"] == state["workflow"]["now_ms"] == 0, "denied mutation")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--trace", action="store_true", help="print one bounded trace per case")
    args = parser.parse_args()
    binary = args.binary.resolve()
    print(subprocess.check_output([binary, "--version"], text=True).strip())
    for case in (reporting, isolation, retries, incomplete, permissions):
        scenario = "resilience.yaml" if case in (retries, incomplete) else "reporting-workflow.yaml"
        samples = []
        traces = []
        for _ in range(5):
            with server(binary, scenario, 1 if case == incomplete else 256) as (port, key, read):
                trace = []
                clients = [Client(port, k, trace) for k in (key, key, read, None)]
                start = perf_counter()
                case(*clients)
                samples.append(round((perf_counter() - start) * 1000, 3))
                traces.append(trace)
        require(all(t == traces[0] for t in traces), "request or identity trace changed")
        counts = Counter(t[0] for t in traces[0] if t[0] in ("management", "traffic"))
        print(case.__name__, dict(counts), "ms", samples, "median", median(samples))
        if args.trace:
            print(json.dumps(traces[0]))


if __name__ == "__main__":
    main()
