"""Exercise ordinary AMQP operations using only connection settings from the runner."""
import os

import pika


def connect():
    params = pika.ConnectionParameters(
        host="127.0.0.1", port=int(os.environ["PROBE_PORT"]), virtual_host=os.getenv("PROBE_VHOST", "proof"),
        credentials=pika.PlainCredentials("bis", os.environ["PROBE_PASSWORD"]),
        heartbeat=0, socket_timeout=5, stack_timeout=10,
    )
    return pika.BlockingConnection(params)


def publish(channel, name):
    channel.confirm_delivery()
    channel.basic_publish(
        exchange="events", routing_key="receipt", body=name.encode(),
        properties=pika.BasicProperties(message_id=name, correlation_id="trade-42", delivery_mode=2),
        mandatory=True,
    )
    print("confirmed", name)


def receive(channel, settle, requeue=False):
    channel.basic_qos(prefetch_count=1)
    deliveries = []
    tag = channel.basic_consume("reports", lambda *args: deliveries.append(args))
    for attempt in range(2 if requeue else 1):
        while not deliveries:
            channel.connection.process_data_events(time_limit=1)
        _, delivery, properties, body = deliveries.pop(0)
        print("received", properties.message_id, properties.correlation_id, body.decode(),
              int(delivery.redelivered), delivery.exchange, delivery.routing_key)
        if requeue and attempt == 0:
            channel.basic_nack(delivery.delivery_tag, requeue=True)
    if settle:
        channel.basic_ack(delivery.delivery_tag)
        channel.basic_cancel(tag)


with connect() as connection:
    ch = connection.channel()
    ch.exchange_declare("events", "direct", durable=True)
    ch.queue_declare("reports", durable=True)
    ch.queue_bind("reports", "events", "receipt")
    publish(ch, "technical")
    receive(ch, False)

with connect() as connection:
    ch = connection.channel()
    receive(ch, True)
    publish(ch, "validation")
    receive(ch, True, requeue=True)

with connect() as connection:
    ch = connection.channel()
    status = ch.queue_declare("reports", passive=True).method
    print("remaining", status.message_count, status.consumer_count)
    try:
        ch.exchange_declare("events", "fanout", durable=True)
    except pika.exceptions.ChannelClosedByBroker as error:
        print("conflict", error.reply_code)
    else:
        raise RuntimeError("incompatible redeclaration succeeded")
