"""Run from this directory after building the probes. Only the reference uses Docker."""
import argparse
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager

IMAGE = "rabbitmq:4.2.4-alpine@sha256:83522278ca69414e4895b3ea3c0f943c63ad316c063f9cda9c32fd42fe800f47"
EXPECTED = """confirmed technical
received technical trade-42 technical 0 events receipt
received technical trade-42 technical 1 events receipt
confirmed validation
received validation trade-42 validation 0 events receipt
received validation trade-42 validation 1 events receipt
remaining 0 0
conflict 406"""
CLIENTS = {
    "pika": [sys.executable, "probe.py"],
    "dotnet": ["dotnet", "dotnet/bin/Debug/net10.0/Probe.dll"],
}


def docker(*args, env=None):
    return subprocess.check_output(["docker", *args], env=env, text=True, timeout=90).strip()


@contextmanager
def reference(env):
    container = docker(
        "run", "--rm", "-d", "-p", "127.0.0.1::5672",
        "-e", "RABBITMQ_DEFAULT_USER=bis", "-e", "RABBITMQ_DEFAULT_VHOST=proof",
        "-e", "RABBITMQ_DEFAULT_PASS", IMAGE,
        env={**os.environ, "RABBITMQ_DEFAULT_PASS": env["PROBE_PASSWORD"]},
    )
    try:
        for _ in range(60):
            if "started TCP listener" in docker("logs", container):
                yield docker("port", container, "5672/tcp").rsplit(":", 1)[1]
                return
            time.sleep(0.5)
        raise TimeoutError("RabbitMQ listener did not start")
    finally:
        docker("stop", "-t", "5", container)


@contextmanager
def candidate(env):
    suffix = ".exe" if os.name == "nt" else ""
    with tempfile.TemporaryDirectory() as work:
        process = subprocess.Popen(
            [f"target/debug/bis-amqp-proof{suffix}", str(Path(work) / "run.sqlite")],
            stdout=subprocess.PIPE, text=True, env=env,
        )
        try:
            yield str(int(process.stdout.readline()))
        finally:
            process.terminate()
            process.wait(timeout=10)
            process.stdout.close()


def check(trace):
    if trace != EXPECTED:
        raise ValueError(f"unexpected trace:\n{trace}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--only", choices=["reference", "candidate"])
    parser.add_argument("--bis", type=Path, help="exercise the actual BIS executable instead of the standalone proof")
    args = parser.parse_args()
    try:
        check(EXPECTED.replace("trade-42", "wrong", 1))
    except ValueError:
        pass
    else:
        raise AssertionError("incorrect correlation passed")
    for name, client in CLIENTS.items():
        for server in (reference, candidate):
            if args.only and args.only != server.__name__:
                continue
            env = dict(os.environ, PROBE_PASSWORD=secrets.token_hex(24))
            print(name, server.__name__, flush=True)
            if args.bis and server is candidate:
                from application import simulator
                with simulator(args.bis, env["PROBE_PASSWORD"]) as app:
                    instance = app.request("/admin/v1/instances", {})["id"]
                    trace = subprocess.check_output(client, env=dict(env, PROBE_PORT=str(app.port), PROBE_VHOST=str(instance)), text=True, timeout=25).strip()
                    print(trace, flush=True)
                    check(trace)
                continue
            with server(env) as port:
                trace = subprocess.check_output(
                    client, env=dict(env, PROBE_PORT=port), text=True, timeout=25,
                ).strip()
                print(trace, flush=True)
                check(trace)


if __name__ == "__main__":
    main()
