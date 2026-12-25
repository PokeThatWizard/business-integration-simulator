using RabbitMQ.Client;
using RabbitMQ.Client.Events;
using RabbitMQ.Client.Exceptions;
using System.Text;

var factory = new ConnectionFactory
{
    HostName = "127.0.0.1",
    Port = int.Parse(Environment.GetEnvironmentVariable("PROBE_PORT")!),
    VirtualHost = Environment.GetEnvironmentVariable("PROBE_VHOST") ?? "proof",
    UserName = "bis",
    Password = Environment.GetEnvironmentVariable("PROBE_PASSWORD")!,
    RequestedHeartbeat = TimeSpan.Zero,
    AutomaticRecoveryEnabled = false,
};
var options = new CreateChannelOptions(true, true);

static async Task Publish(IChannel channel, string name)
{
    var properties = new BasicProperties { MessageId = name, CorrelationId = "trade-42", Persistent = true };
    await channel.BasicPublishAsync("events", "receipt", true, properties, Encoding.UTF8.GetBytes(name));
    Console.WriteLine($"confirmed {name}");
}

static async Task Receive(IChannel channel, bool settle, bool requeue = false)
{
    await channel.BasicQosAsync(0, 1, false);
    var received = new TaskCompletionSource<ulong>(TaskCreationOptions.RunContinuationsAsynchronously);
    var consumer = new AsyncEventingBasicConsumer(channel);
    consumer.ReceivedAsync += async (_, delivery) =>
    {
        var p = delivery.BasicProperties;
        var body = Encoding.UTF8.GetString(delivery.Body.Span);
        Console.WriteLine($"received {p.MessageId} {p.CorrelationId} {body} {(delivery.Redelivered ? 1 : 0)} {delivery.Exchange} {delivery.RoutingKey}");
        if (requeue)
        {
            requeue = false;
            await channel.BasicNackAsync(delivery.DeliveryTag, false, true);
        }
        else
        {
            received.SetResult(delivery.DeliveryTag);
        }
    };
    var tag = await channel.BasicConsumeAsync("reports", false, consumer);
    var deliveryTag = await received.Task.WaitAsync(TimeSpan.FromSeconds(5));
    if (settle)
    {
        await channel.BasicAckAsync(deliveryTag, false);
        await channel.BasicCancelAsync(tag);
    }
}

await using (var connection = await factory.CreateConnectionAsync())
await using (var ch = await connection.CreateChannelAsync(options))
{
    await ch.ExchangeDeclareAsync("events", ExchangeType.Direct, durable: true);
    await ch.QueueDeclareAsync("reports", true, false, false);
    await ch.QueueBindAsync("reports", "events", "receipt");
    await Publish(ch, "technical");
    await Receive(ch, false);
}

await using (var connection = await factory.CreateConnectionAsync())
await using (var ch = await connection.CreateChannelAsync(options))
{
    await Receive(ch, true);
    await Publish(ch, "validation");
    await Receive(ch, true, requeue: true);
}

await using (var connection = await factory.CreateConnectionAsync())
await using (var ch = await connection.CreateChannelAsync())
{
    var status = await ch.QueueDeclarePassiveAsync("reports");
    Console.WriteLine($"remaining {status.MessageCount} {status.ConsumerCount}");
    try
    {
        await ch.ExchangeDeclareAsync("events", ExchangeType.Fanout, durable: true);
        throw new Exception("incompatible redeclaration succeeded");
    }
    catch (OperationInterruptedException error) when (error.ShutdownReason is not null)
    {
        Console.WriteLine($"conflict {error.ShutdownReason.ReplyCode}");
    }
}
