# Bowero Redis Streams Source

Set `BOWERO_REDIS_URL` to a Redis connection string. The Source creates the configured consumer group at the current end of the stream, reads pending entries before new entries, accepts each record into Runtime state and ACKs it only after durable acceptance.

```bash
export BOWERO_REDIS_URL='redis://127.0.0.1:6379/0'
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/redis
```

Use a dedicated group and consumer for each Source Instance. Redis redelivery after an interrupted acceptance is safe because Runtime deduplicates the stable stream entry ID and the Source ACK follows acceptance. This Source consumes entries from one stream and does not claim pending entries owned by another consumer.
