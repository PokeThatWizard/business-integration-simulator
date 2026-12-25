"""Submit a synthetic report and read both receipts from a running local BIS."""
import json
import os
import time
from urllib.request import Request, urlopen

import pika

origin = "http://127.0.0.1:8080"
admin = "/admin/v1/instances"


def post(path, value):
    req = Request(origin + path, json.dumps(value).encode(), {"Content-Type": "application/json"})
    with urlopen(req, timeout=5) as response:
        return json.load(response)


instance = post(admin, {})["id"]
params = pika.ConnectionParameters(
    host="127.0.0.1", port=5672, virtual_host=str(instance), heartbeat=10,
    credentials=pika.PlainCredentials("bis", os.environ["BIS_AMQP_PASSWORD"]),
    stack_timeout=10, socket_timeout=5,
)
with pika.BlockingConnection(params) as connection:
    channel = connection.channel()
    channel.confirm_delivery()
    channel.basic_qos(prefetch_count=1)
    received = []
    channel.basic_consume("reporting", lambda *args: received.append(args))
    channel.basic_publish("submissions", "reject", b'{"trade":"sample"}',
                          pika.BasicProperties(correlation_id="demo-42"), mandatory=True)
    for delay, stage, result in [(5000, "technical", "ACCEPTED"), (10000, "validation", "REJECTED")]:
        post(f"{admin}/{instance}/controls", {"advance_ms": delay})
        deadline = time.monotonic() + 5
        while not received and time.monotonic() < deadline:
            connection.process_data_events(time_limit=0.1)
        if not received:
            raise TimeoutError(stage)
        _, delivery, properties, body = received.pop(0)
        expected = {"reference": "1", "stage": stage, "result": result}
        if json.loads(body) != expected or properties.correlation_id != "demo-42":
            raise ValueError("unexpected receipt")
        channel.basic_ack(delivery.delivery_tag)
        print(properties.message_id, body.decode())
    channel.queue_declare("reporting", passive=True)
check = post(f"{admin}/{instance}/verify-messages", {
    "generation": 0, "queue": "audit", "state": "ready", "count": 2})
if not check["passed"]:
    raise ValueError("audit copy count")
print(f"Verified instance {instance}. Inspect its two audit copies at {origin}/dashboard.")
