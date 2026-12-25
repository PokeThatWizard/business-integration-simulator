"""Production transport and lifecycle checks. Run in experiments/amqp with Pika 1.3.2."""
from pathlib import Path
import json
import secrets
import subprocess
import sys
import tempfile
import time
import unittest
from urllib.error import HTTPError

import pika
from application import simulator

BINARY = Path(sys.argv.pop(1))
PASSWORD = secrets.token_hex(24)
ADMIN = "/admin/v1/instances"
ONE = ADMIN + "/1"


def connect(app, instance=1, key=PASSWORD):
    return pika.BlockingConnection(pika.ConnectionParameters(
        "127.0.0.1", app.port, str(instance), pika.PlainCredentials("bis", key),
        socket_timeout=5, stack_timeout=10, heartbeat=5))


def consume(ch, queue, auto=False):
    deliveries = []
    ch.basic_qos(prefetch_count=1)
    ch.basic_consume(queue, lambda *args: deliveries.append(args), auto_ack=auto)
    return deliveries


def take(ch, deliveries):
    end = time.monotonic() + 5
    while not deliveries and time.monotonic() < end:
        ch.connection.process_data_events(time_limit=0.1)
    if not deliveries:
        raise TimeoutError("missing delivery")
    return deliveries.pop(0)[1:]


class Messaging(unittest.TestCase):
    def test_script_fees(self):
        config = "../../examples/reporting-fees.yaml"
        with simulator(BINARY, PASSWORD, False, config, ["--script", "../../examples/fees-v1.bis"]) as app:
            for _ in range(2):
                app.request(ADMIN, {})
            with connect(app, 2) as client:
                ch = client.channel()
                ch.confirm_delivery()
                deliveries = consume(ch, "reporting")
                cases = [("EUR", 24, "1", "STANDARD"), ("EUR", 25, "0", "WAIVED"),
                         ("USD", 25, "2", "STANDARD"), ("GBP", 24, "0", "UNSUPPORTED_CURRENCY")]
                for number, (currency, day, fee, reason) in enumerate(cases, 1):
                    data = dict(currency=currency, submitted=f"2026-12-{day}", amount="100")
                    quote = dict(accepted=currency != "GBP", fee=fee, reason=reason)
                    result = "ACCEPTED" if quote["accepted"] else "REJECTED"
                    self.assertEqual(app.request("/instances/1/reports", data), dict(id=str(number), quote=quote))
                    ch.basic_publish("submissions", "submit", json.dumps(data).encode(), mandatory=True)
                    for instance in [1, 2]:
                        app.request(f"{ADMIN}/{instance}/controls", {"advance_ms": 5000})
                        self.assertEqual(app.request(f"/instances/{instance}/reports/{number}"),
                                         dict(quote=quote, validation=result))
                    method, props, body = take(ch, deliveries)
                    self.assertEqual(props.correlation_id, str(number))
                    self.assertEqual(json.loads(body), dict(id=str(number), quote=quote, result=result))
                    ch.basic_ack(method.delivery_tag)

    def test_script_recovery_with_new_rate(self):
        def pin(path):
            return json.loads(subprocess.check_output([BINARY, "--check-script", path]))["id"]

        first = "../../examples/fees-v1.bis"
        second = "../../examples/fees-v2.bis"
        text = Path("../../examples/reporting-fees.yaml").read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as work:
            config = Path(work) / "v2.yaml"
            config.write_text(text.replace(pin(first), pin(second)), encoding="utf-8")
            args = (BINARY, PASSWORD, Path(work) / "fees.sqlite", config, ["--script", second])
            data = dict(currency="EUR", submitted="2026-12-24", amount="100")
            with simulator(*args) as app:
                app.request(ADMIN, {})
                with connect(app) as client:
                    ch = client.channel()
                    ch.confirm_delivery()
                    bad = dict(data, amount="0.000001")
                    ch.basic_publish("submissions", "submit", json.dumps(bad).encode(), mandatory=True)
                    self.assertEqual(app.request("/instances/1/reports"), {})
                    self.assertEqual(app.request(ONE)["workflow"]["pending"], 0)
                    ch.basic_publish("submissions", "submit", json.dumps(data).encode(), mandatory=True)
                    self.assertEqual(app.request(ONE)["workflow"]["pending"], 1)
            with simulator(*args) as app:
                app.request(ONE + "/controls", {"advance_ms": 5000})
                expected = dict(accepted=True, fee="1.5", reason="STANDARD")
                self.assertEqual(app.request("/instances/1/reports/1")["quote"], expected)
                with connect(app) as client:
                    ch = client.channel()
                    method, _, body = take(ch, consume(ch, "reporting"))
                    self.assertEqual(json.loads(body), dict(id="1", quote=expected, result="ACCEPTED"))
                    ch.basic_ack(method.delivery_tag)

    def test_reference_conversion(self):
        config = "../../examples/reporting-references.yaml"
        with simulator(BINARY, PASSWORD, False, config, ["--allow-transform", "fixed_reference@1"]) as app:
            for _ in range(2):
                app.request(ADMIN, {})
            data = dict(reference="BG2026122500012345")
            expected = dict(country="BG", date="2026-12-25", sequence=12345)
            self.assertEqual(app.request("/instances/1/reports", data), dict(id="1", decoded=expected))
            with connect(app, 2) as client:
                ch = client.channel()
                ch.confirm_delivery()
                ch.basic_publish("submissions", "submit", json.dumps(data).encode(), mandatory=True)
                for instance in [1, 2]:
                    app.request(f"{ADMIN}/{instance}/controls", {"advance_ms": 5000})
                    self.assertEqual(app.request(f"/instances/{instance}/reports/1"),
                                     dict(decoded=expected, validation="ACCEPTED"))
                method, props, body = take(ch, consume(ch, "reporting"))
                self.assertEqual(props.correlation_id, "1")
                self.assertEqual(json.loads(body), dict(id="1", decoded=expected, result="ACCEPTED"))
                ch.basic_ack(method.delivery_tag)

    def test_business_rules(self):
        trade = json.loads(Path("../../examples/trade.json").read_text())
        config = "../../examples/reporting-rules.yaml"
        with simulator(BINARY, PASSWORD, False, config) as app:
            for _ in range(2):
                app.request(ADMIN, {})
            with connect(app, 2) as client:
                ch = client.channel()
                ch.confirm_delivery()
                for n, result in [(1, "REJECTED"), (2, "ACCEPTED")]:
                    if n == 2:
                        trade = dict(trade, trade_id="trade-43", parties=["A", "B"])
                    for _ in range(2):
                        ch.basic_publish("submissions", "submit", json.dumps(trade).encode(), mandatory=True)
                        self.assertEqual(app.request("/instances/1/reports", trade), {"reference": str(n)})
                    for delta in [5000, 10000]:
                        for instance in [1, 2]:
                            app.request(f"{ADMIN}/{instance}/controls", {"advance_ms": delta})
                        row = app.request(f"/instances/1/reports/{n}")
                        self.assertEqual(row, app.request(f"/instances/2/reports/{n}"))
                        self.assertEqual(row["report"]["amount"], "0.3")
                        self.assertEqual(row["report"]["technical"], "ACCEPTED")
                        self.assertEqual(row["report"]["validation"], "PENDING" if delta == 5000 else result)
                    self.assertEqual(row["correction_required"], n == 1)
                    self.assertEqual(row["report"]["checked_ms"], 15000 * n)
                self.assertEqual(len(app.request("/instances/2/reports")), 2)
                self.assertEqual(len(app.request(ONE + "/messages")["copies"]), 8)
                for instance in [1, 2]:
                    for queue in ["reporting", "audit"]:
                        with connect(app, instance) as consumer:
                            c = consumer.channel()
                            deliveries = consume(c, queue)
                            first = take(c, deliveries)
                            c.basic_ack(first[0].delivery_tag)
                            method, props, body = take(c, deliveries)
                            self.assertEqual(props.correlation_id, "TRADE-42")
                            self.assertEqual(json.loads(body), dict(reference="1", stage="validation",
                                result="REJECTED", reason="PARTY_COUNT_MISMATCH", amount="0.3"))
                            if queue == "reporting":
                                c.basic_ack(method.delivery_tag)
                        if queue == "audit":
                            with connect(app, instance) as retry:
                                r = retry.channel()
                                m, p, b = take(r, consume(r, queue))
                                self.assertTrue(m.redelivered)
                                self.assertEqual((props.message_id, body), (p.message_id, b))
                                r.basic_ack(m.delivery_tag)
                    events = [e for e in app.request(f"{ADMIN}/{instance}/interactions") if e["method"] == "EVENT"]
                    self.assertEqual([e["outcome"] for e in events], ["applied"] * 4)
                ch.basic_publish("submissions", "submit", b'{"trade_id":"trade-44","price":3,"quantity":"1"}')
                copies = app.request(ADMIN + "/2/messages")["copies"]
                self.assertTrue(any(x.get("reason") == "expression_type" for x in copies))
                self.assertEqual(len(app.request("/instances/2/reports")), 2)

    def test_handlers_and_fanout(self):
        with simulator(BINARY, PASSWORD, False) as app:
            app.request(ADMIN, {})
            app.request(ADMIN, {})
            with connect(app) as producer, connect(app) as worker, connect(app) as second:
                ch = producer.channel()
                ch.confirm_delivery()
                with self.assertRaises(pika.exceptions.UnroutableError):
                    ch.basic_publish("submissions", "unknown", b"{}", mandatory=True)
                ch.basic_publish("submissions", "unknown", b"{}")
                history = app.request(ONE + "/interactions")
                self.assertEqual([e["outcome"] for e in history].count("unroutable"), 2)
                self.assertEqual(app.request(ONE + "/messages")["copies"], [])
                w1, w2 = worker.channel(), second.channel()
                d1, d2 = consume(w1, "reporting"), consume(w2, "reporting")
                ch.basic_publish("submissions", "submit", b"broken")
                self.assertEqual(app.request(ONE + "/messages")["copies"][0]["reason"], "invalid_message_json")
                for key in ["submit", "reject"]:
                    ch.basic_publish("submissions", key, b'{"value":12}',
                                     pika.BasicProperties(correlation_id=key))
                reports = app.request("/instances/1/reports")
                self.assertEqual(sorted(reports), ["1", "2"])
                self.assertEqual(app.request("/instances/2/reports"), {})
                app.request(ONE + "/controls", {"advance_ms": 5000})
                for client, deliveries, key in [(w1, d1, "submit"), (w2, d2, "reject")]:
                    method, props, body = take(client, deliveries)
                    self.assertEqual(props.correlation_id, key)
                    self.assertEqual(json.loads(body)["stage"], "technical")
                    client.basic_ack(method.delivery_tag)
                with connect(app) as auditor:
                    a = auditor.channel()
                    original = take(a, consume(a, "audit"))
                with connect(app) as auditor:
                    a = auditor.channel()
                    audit = consume(a, "audit")
                    method, props, body = take(a, audit)
                    self.assertTrue(method.redelivered)
                    self.assertEqual((props.message_id, body), (original[1].message_id, original[2]))
                    a.basic_ack(method.delivery_tag)
                    method, _, _ = take(a, audit)
                    a.basic_reject(method.delivery_tag, requeue=False)
                    a.queue_declare("audit", passive=True)
                app.request(ONE + "/controls", {"advance_ms": 10000})
                self.assertTrue(app.request("/instances/1/reports/2")["correction_required"])
                self.assertEqual(json.loads(take(w2, d2)[2])["result"], "REJECTED")
                self.assertEqual(json.loads(take(w1, d1)[2])["result"], "ACCEPTED")
                self.assertEqual(app.request(ONE + "/verify-messages", {
                    "queue": "audit", "state": "dead", "generation": 0, "count": 1})["passed"], True)

    def test_persistent_and_transient_copies(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "database.sqlite"
            with simulator(BINARY, PASSWORD, path) as app:
                app.request(ADMIN, {})
                conn = connect(app)
                ch = conn.channel()
                ch.queue_declare("durable", durable=True)
                ch.confirm_delivery()
                for value in [b"settled", b"open", b"transient"]:
                    mode = 1 if value == b"transient" else 2
                    ch.basic_publish("", "durable", value, pika.BasicProperties(delivery_mode=mode))
                deliveries = consume(ch, "durable")
                first = take(ch, deliveries)
                ch.basic_ack(first[0].delivery_tag)
                self.assertEqual(take(ch, deliveries)[2], b"open")
                # Kill the server while delivery two is unacknowledged.
            try:
                conn.process_data_events(time_limit=1)
            except pika.exceptions.AMQPError:
                pass
            with simulator(BINARY, PASSWORD, path) as app, connect(app) as client:
                ch = client.channel()
                m, _, value = take(ch, consume(ch, "durable"))
                self.assertTrue(m.redelivered)
                self.assertEqual(value, b"open")
                ch.basic_ack(m.delivery_tag)
                self.assertEqual(ch.queue_declare("durable", passive=True).method.message_count, 0)
                self.assertEqual(app.request(ONE + "/messages")["copies"], [])
            with simulator(BINARY, PASSWORD, path) as app:
                self.assertEqual(app.request(ONE + "/messages")["copies"], [])

    def test_reset_and_attempt_limit(self):
        with simulator(BINARY, PASSWORD, False) as app:
            app.request(ADMIN, {})
            with connect(app) as client:
                with self.assertRaises(pika.exceptions.ChannelClosedByBroker):
                    client.channel().queue_declare("unavailable", durable=True)
                self.assertNotIn("unavailable", app.request(ONE + "/messages")["queues"])
                ch = client.channel()
                ch.confirm_delivery()
                ch.basic_publish("", "audit", b"redeliver")
                pending = consume(ch, "audit")
                for i in range(3):
                    method, _, _ = take(ch, pending)
                    self.assertEqual(method.redelivered, i != 0)
                    ch.basic_nack(method.delivery_tag, requeue=True)
                ch.queue_declare("audit", passive=True)
                copy = app.request(ONE + "/messages")["copies"][0]
                self.assertEqual((copy["attempt"], copy["state"]), (3, "dead"))
                ch.basic_publish("", "audit", b"outstanding")
                take(ch, pending)
                app.request(ONE + "/reset", method="POST")
                with self.assertRaises(pika.exceptions.AMQPError):
                    ch.queue_declare("audit", passive=True)
            self.assertEqual(app.request(ONE + "/messages")["copies"], [])

    def test_shared_access(self):
        import hashlib
        reader = secrets.token_hex(32)
        owner = secrets.token_hex(32)
        users = [{"role": role, "name": role, "key_sha256": hashlib.sha256(key.encode()).hexdigest()}
                 for role, key in [("admin", owner), ("viewer", reader)]]
        with tempfile.TemporaryDirectory() as tmp:
            policy = Path(tmp) / "shared.json"
            policy.write_text(json.dumps(dict(users=users, instances_per_user=4,
                requests_per_minute=600, instance_ttl_seconds=60, destinations=[])))
            with simulator(BINARY, PASSWORD, False, extra=["--shared", str(policy)]) as app:
                app.request(ADMIN, {}, owner)
                with connect(app, key=owner) as client:
                    client.channel().queue_declare("reports")
                with self.assertRaises(pika.exceptions.AMQPError):
                    connect(app, key=reader)
                with self.assertRaises(HTTPError) as denied:
                    app.request(ONE + "/messages", None, reader)
                denied.exception.close()
                app.request(ONE + "/access", {"readers": ["viewer"]}, owner, method="PUT")
                self.assertIn("reports", app.request(ONE + "/messages", None, reader)["queues"])
                with self.assertRaises(HTTPError) as denied:
                    app.request(ONE + "/messages", {"generation": 0, "command": {
                        "queue": {"name": "blocked", "definition": {}}}}, reader)
                self.assertEqual(denied.exception.code, 403)
                denied.exception.close()


if __name__ == "__main__":
    unittest.main()
