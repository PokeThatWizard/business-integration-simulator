"""Candidate-only checks. Run after building the proof, with the pinned Pika client."""
import os
import secrets
import socket
import unittest

import pika

from compare import candidate


class Boundaries(unittest.TestCase):
    def setUp(self):
        self.password = secrets.token_hex(24)
        env = dict(os.environ, PROBE_PASSWORD=self.password)
        self.port = int(self.enterContext(candidate(env)))

    def connect(self, password=None, vhost="proof"):
        return pika.BlockingConnection(pika.ConnectionParameters(
            host="127.0.0.1", port=self.port, virtual_host=vhost, heartbeat=0,
            credentials=pika.PlainCredentials("bis", password or self.password),
            socket_timeout=5, stack_timeout=10,
        ))

    def test_stalled_peer_releases_slot(self):
        with socket.create_connection(("127.0.0.1", self.port), timeout=15) as peer:
            peer.sendall(b"AMQ")
            self.assertEqual(peer.recv(1), b"")
        with self.connect() as conn:
            self.assertTrue(conn.is_open)

    def test_access_and_unsupported_methods(self):
        for args in ({"password": "invalid"}, {"vhost": "missing"}):
            with self.assertRaises(pika.exceptions.AMQPConnectionError):
                with self.connect(**args):
                    self.fail("unexpected admission")
        with self.connect() as conn:
            channel = conn.channel()
            with self.assertRaises(pika.exceptions.ChannelClosedByBroker) as error:
                channel.tx_select()
            self.assertEqual(error.exception.reply_code, 540)
            channel = conn.channel()
            with self.assertRaises(pika.exceptions.ChannelClosedByBroker) as error:
                channel.basic_ack(17)
                channel.queue_declare("missing", passive=True)
            self.assertEqual(error.exception.reply_code, 406)
            self.assertTrue(conn.channel().is_open)

    def test_fragmented_body_and_credit(self):
        with self.connect() as conn:
            channel = conn.channel()
            channel.exchange_declare("events", "direct", durable=True)
            channel.queue_declare("reports", durable=True)
            channel.queue_bind("reports", "events", "receipt")
            channel.confirm_delivery()
            bodies = [b"a" * 1_048_576, b""]
            for body in bodies:
                channel.basic_publish("events", "receipt", body,
                                      pika.BasicProperties(delivery_mode=2), mandatory=True)
            channel.basic_qos(prefetch_count=1)
            received = []
            channel.basic_consume("reports", lambda _, m, p, b: received.append((m.delivery_tag, b)))
            for index, expected in enumerate(bodies):
                status = channel.queue_declare("reports", passive=True).method
                self.assertEqual(status.message_count, 1 - index)
                conn.process_data_events(time_limit=0.1)
                self.assertEqual(len(received), 1)
                tag, body = received.pop()
                self.assertEqual(body, expected)
                channel.basic_ack(tag)


if __name__ == "__main__":
    unittest.main()
