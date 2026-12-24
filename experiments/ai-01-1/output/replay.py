"""Exercise a fresh Meadow Print server over loopback. Python standard library only."""
import argparse
import http.client
import json
from pathlib import Path
import re
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
CONTRACT = HERE.parent / "proofs.openapi.yaml"
ADMIN = "/admin/v1/instances"


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def check(label, actual, expected):
    # JSON comparison distinguishes integer quantities from floats and booleans.
    if json.dumps(actual, sort_keys=True) != json.dumps(expected, sort_keys=True):
        raise AssertionError(f"{label}: expected {expected!r}, received {actual!r}")


class Client:
    def __init__(self, port):
        self.port = port
        self.calls = 0

    def request(self, method, path, status=200, data=None):
        body = None if data is None else json.dumps(data).encode("utf-8")
        headers = {} if body is None else {"Content-Type": "application/json"}
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        try:
            self.calls += 1
            conn.request(method, path, body, headers)
            reply = conn.getresponse()
            raw = reply.read()
            print(f"{self.calls:02} {method} {path} -> {reply.status}")
            check(f"{path} {raw[:250]!r}", reply.status, status)
            check(path, reply.headers.get_content_type(), "application/json")
            return json.loads(raw)
        finally:
            conn.close()


class Shop:
    def __init__(self, client):
        self.call = client.request
        summary = self.call("POST", ADMIN, 201)
        self.admin = f"{ADMIN}/{summary['id']}"
        self.base = summary["base_path"] + "/proofs"
        self.now = 0
        self.orders = {}
        self.state(0, 0, summary)

    def state(self, pending, generation=0, summary=None):
        if summary is None:
            summary = self.call("GET", self.admin)
        check("generation", summary["generation"], generation)
        check("proof count", summary["records"], len(self.orders))
        check("workflow", summary["workflow"],
              {"clock": "virtual", "now_ms": self.now, "pending": pending})

    def advance_to(self, target, pending, generation=0):
        summary = self.call("POST", self.admin + "/controls",
                            data={"advance_ms": target - self.now})
        self.now = target
        self.state(pending, generation, summary)

    def submit(self, order, inspection=None):
        suffix = "" if inspection is None else "?inspection=" + inspection
        reply = self.call("POST", self.base + suffix, 202, order)
        job = str(len(self.orders) + 1)
        check("job assignment", reply, {"job": job})
        self.orders[job] = order
        return job

    def poll(self, job, phase):
        reply = self.call("GET", self.base + "/" + job)
        check(f"{self.base}/{job} at {self.now} ms", reply,
              {"job": job, "order": self.orders[job], "phase": phase})

    def reset(self):
        old = self.orders
        summary = self.call("POST", self.admin + "/reset")
        self.orders = {}
        self.now = 0
        self.state(0, 1, summary)
        for job in old:
            check("cleared proof", self.call("GET", self.base + "/" + job, 404),
                  {"error": "record_not_found"})

    def verify(self, name, events, invalid=()):
        plan = read_json(HERE / f"verify-{name}.json")
        result = self.call("POST", self.admin + "/verify", data=plan)
        print(f"Plan {name}: {result}")
        count = sum(row.get("count", 1) for row in plan["expectations"])
        check("ordered requests", result, {"passed": True, "matched": count,
                                          "through_sequence": count + len(events)})
        history = self.call("GET", self.admin + "/interactions")
        actual = [[r["generation"], r["time_ms"], r["rule"], r["status"], r["outcome"]]
                  for r in history if r["method"] == "EVENT"]
        check("event timeline", actual, [row + [200, "applied"] for row in events])
        diagnostics = [[r["status"], r["rule"], r["warnings"]]
                       for r in history if r.get("warnings")]
        check("all contract warnings", diagnostics,
              [[422, None, [{"location": loc, "code": code}]]
               for _, _, loc, code in invalid])


def exercise(client):
    orders = read_json(HERE / "orders.json")
    a, b = Shop(client), Shop(client)
    first = a.submit(orders["poster"])
    a.poll(first, "QUEUED")
    a.poll(first, "QUEUED")
    other = b.submit(orders["card"], "clean")
    b.poll(other, "QUEUED")

    a.advance_to(300, 2)
    for order, query, _, _ in orders["invalid"]:
        check("invalid order", a.call("POST", a.base + query, 422, order),
              {"error": "contract_violation"})
        a.state(2)
    second = a.submit(orders["flyer"], "smudge")
    a.poll(second, "QUEUED")
    for ms, pending, job, phase in [
        (1249, 4, first, "QUEUED"), (1250, 3, first, "CHECKING"),
        (1549, 3, second, "QUEUED"), (1550, 2, second, "CHECKING"),
        (3999, 2, first, "CHECKING"), (4000, 1, first, "READY"),
        (4299, 1, second, "CHECKING"), (4300, 0, second, "REWORK"),
    ]:
        a.advance_to(ms, pending)
        a.poll(job, phase)
        if ms == 4000:
            a.poll(second, "CHECKING")
    a.advance_to(9999, 0)
    a.poll(first, "READY")
    a.poll(second, "REWORK")

    # An equal order can be a new purchase. Leave it pending during reset.
    third = a.submit(orders["poster"])
    a.poll(third, "QUEUED")
    a.state(2)
    b.advance_to(1249, 2)
    b.poll(other, "QUEUED")
    b.advance_to(1250, 1)
    b.poll(other, "CHECKING")
    a.reset()
    b.state(1)
    b.poll(other, "CHECKING")
    fresh = a.submit(orders["flyer"], "smudge")
    a.poll(fresh, "QUEUED")
    a.advance_to(4000, 0, generation=1)
    a.poll(fresh, "REWORK")
    b.advance_to(3999, 1)
    b.poll(other, "CHECKING")
    b.advance_to(4000, 0)
    b.poll(other, "READY")
    b.advance_to(9999, 0)
    b.poll(other, "READY")

    a.verify("a", [[0, 1250, "check"], [0, 1550, "check"], [0, 4000, "approve"],
                   [0, 4300, "revise"], [1, 1250, "check"], [1, 4000, "revise"]],
             orders["invalid"])
    b.verify("b", [[0, 1250, "check"], [0, 4000, "approve"]])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bis", type=Path, help="path to the BIS executable")
    exe = str(parser.parse_args().bis.resolve(strict=True))
    with tempfile.TemporaryDirectory() as temp:
        subprocess.run([exe, "--import-openapi", CONTRACT, "--output",
                        Path(temp) / "imported.yaml"], check=True, timeout=15)
    command = [exe, "--config", HERE / "proofs.yaml", "--openapi", CONTRACT,
               "--strict", "--bind", "127.0.0.1", "--port", "0"]
    subprocess.run(command + ["--validate"], check=True, timeout=15)
    with subprocess.Popen(command, stdout=subprocess.PIPE, text=True) as server:
        try:
            line = server.stdout.readline().strip()
            match = re.fullmatch(r"Listening on http://127\.0\.0\.1:(\d+)", line)
            if not match:
                raise RuntimeError(f"BIS startup failed: {line!r}")
            client = Client(int(match.group(1)))
            exercise(client)
            print(f"PASS: {client.calls} HTTP calls")
        finally:
            server.terminate()
            server.wait(timeout=5)


if __name__ == "__main__":
    main()
