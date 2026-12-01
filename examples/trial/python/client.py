import os
import time

from bowero import Client


endpoint = os.environ.get("BOWERO_ENDPOINT", "http://127.0.0.1:7788")
client = Client.connect(endpoint, os.environ["BOWERO_CONTROL_TOKEN"])
client.start()

deadline = time.monotonic() + 20
delivered = False
while time.monotonic() < deadline:
    status = client.status()
    if status["sinks"]["database"]["delivered"] >= 3:
        delivered = True
        break
    time.sleep(0.1)

if not delivered:
    raise RuntimeError("timed out waiting for three delivered records")

page = client.records(limit=10)
for record in page["records"]:
    print(record["id"])

client.stop()
