"""Drive the packaged BIS binary over public interfaces. Run from experiments/amqp."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import tempfile
from urllib.request import Request, urlopen


class App:
    def __init__(self, process):
        amqp = process.stdout.readline().strip()
        http = process.stdout.readline().strip()
        if not amqp.startswith("AMQP listening on 127.0.0.1:") or not http.startswith("Listening on http://127.0.0.1:"):
            raise RuntimeError("unexpected readiness output")
        self.port = int(amqp.rsplit(":", 1)[1])
        self.origin = http.split()[-1]

    def request(self, path, data=None, key=None, method=None):
        headers = {"Content-Type": "application/json"}
        if key:
            headers["X-BIS-Key"] = key
        body = json.dumps(data).encode() if data is not None else None
        with urlopen(Request(self.origin + path, body, headers, method=method), timeout=5) as response:
            return json.load(response)


@contextmanager
def simulator(binary, password, database=None, config="../../examples/reporting-messaging.yaml", extra=()):
    with tempfile.TemporaryDirectory() as work:
        args = [str(binary.resolve()), "--port", "0", "--amqp-port", "0", "--config", str(config), "--dashboard"]
        if database is not False:
            args.extend(["--database", str(database or Path(work) / "run.sqlite")])
        process = subprocess.Popen(
            args + list(extra), env=dict(os.environ, BIS_AMQP_PASSWORD=password),
            stdout=subprocess.PIPE, text=True,
        )
        try:
            yield App(process)
        finally:
            process.terminate()
            process.wait(timeout=10)
            process.stdout.close()
