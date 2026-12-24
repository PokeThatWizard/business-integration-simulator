"""Independent P1-P6 checks. No imports from the author or BIS."""
import argparse
import http.client
import json
from pathlib import Path
import subprocess
from threading import Timer

API = "/admin/v1/instances"


def check(ok, *message):
    if not ok:
        raise AssertionError(message)


def review(port):
    counts = {"management": 0, "simulation": 0}

    def call(path, body=None, expected=200, *, method=None):
        category = "management" if path.startswith(API) else "simulation"
        counts[category] += 1
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
        try:
            payload = None if body is None else json.dumps(body)
            conn.request(method or ("GET" if body is None else "POST"), path, payload,
                         {"Content-Type": "application/json"})
            response = conn.getresponse()
            result = json.loads(response.read())
            check(response.status == expected, path, expected, response.status, result)
            if expected >= 400:
                check(isinstance(result.get("error"), str), path, "error body")
            return result
        finally:
            conn.close()

    def create():
        data = call(API, {}, 201)
        check(data["generation"] == data["interactions"] == 0, "dirty start")
        check(data["workflow"]["clock"] == "virtual", "clock")
        print("new instance", data["id"], "generation 0 cursor 0")
        return API + "/" + str(data["id"]), data["base_path"] + "/proofs"

    def submit(base, job, art, qty, mode=""):
        order = {"artwork": art, "quantity": qty}
        path = base + ("?inspection=" + mode if mode else "")
        check(call(path, order, 202) == {"job": job}, "P1", job)
        return base + "/" + job, job, order

    def observe(record, phase):
        url, job, order = record
        check(call(url) == {"job": job, "order": order, "phase": phase}, url, order, phase)

    def advance(admin, delta, target):
        state = call(admin + "/controls", {"advance_ms": delta})
        check(state["workflow"]["now_ms"] == target, "clock", target)

    a, first = create()
    b, second = create()
    check(a != b and first != second, "isolation")
    call(first + "/87", expected=404)
    one = submit(first, "1", "cedar", 1)
    other = submit(second, "1", "elm", 9, "clean")
    observe(one, "QUEUED")
    observe(one, "QUEUED")
    advance(a, 800, 800)
    two = submit(first, "2", "birch", 50, "smudge")
    before = call(a)
    for qty in (0, 51):
        call(first, {"artwork": "pine", "quantity": qty}, 422)
        after = call(a)
        check(before["workflow"] == after["workflow"] and before["records"] == after["records"],
              "P5 invalid submission changed state", qty)
    last = 800
    for target, job, phase in [
        (1249, one, "QUEUED"), (1250, one, "CHECKING"),
        (2049, two, "QUEUED"), (2050, two, "CHECKING"),
        (3999, one, "CHECKING"), (4000, one, "READY"),
        (4799, two, "CHECKING"), (4800, two, "REWORK"),
        (4800, one, "READY"), (4890, two, "REWORK"),
    ]:
        if target > last:
            advance(a, target - last, target)
        observe(job, phase)
        last = target
    three = submit(first, "3", "ash", 4, "smudge")
    observe(three, "QUEUED")
    check(call(a)["workflow"]["pending"] > 0, "P6 pending work")
    previous = call(b)
    reset = call(a + "/reset", method="POST")
    print("reset", reset["id"], "generation", reset["generation"], "cursor", reset["interactions"])
    check(reset["generation"] == 1 and reset["records"] == 0
          and reset["workflow"] == {"clock": "virtual", "now_ms": 0, "pending": 0}, "P6 reset")
    fresh = submit(first, "1", "maple", 11)
    advance(a, 4100, 4100)
    observe(fresh, "READY")
    call(first + "/3", expected=404)
    check(call(b) == previous and previous["workflow"]["now_ms"] == 0, "P6 isolation")
    observe(other, "QUEUED")
    advance(b, 6000, 6000)
    observe(other, "READY")
    print("P1-P6 observations passed", counts)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("config", type=Path)
    parser.add_argument("--openapi", type=Path)
    args = parser.parse_args()
    command = [args.binary.resolve(), "--config", args.config.resolve(), "--strict", "--port", "0"]
    if args.openapi:
        command.extend(["--openapi", args.openapi.resolve()])
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          text=True) as proc:
        deadline = Timer(30, proc.kill)
        deadline.start()
        try:
            line = proc.stdout.readline().strip()
            prefix = "Listening on http://127.0.0.1:"
            check(line.startswith(prefix), "startup failed")
            review(int(line[len(prefix):]))
        finally:
            deadline.cancel()
            deadline.join()
            if proc.poll() is None:
                proc.kill()


if __name__ == "__main__":
    main()
