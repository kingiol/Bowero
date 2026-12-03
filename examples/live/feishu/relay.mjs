import { createDecipheriv, createHash, timingSafeEqual } from "node:crypto";
import { createServer } from "node:http";

const required = (name) => {
  const value = process.env[name];
  if (!value?.trim()) throw new Error(`Set ${name}`);
  return value;
};

const encryptKey = required("BOWERO_FEISHU_ENCRYPT_KEY");
const verificationToken = required("BOWERO_FEISHU_VERIFICATION_TOKEN");
const chatId = required("BOWERO_FEISHU_CHAT_ID");
const webhookToken = required("BOWERO_WEBHOOK_TOKEN");
const port = Number(process.env.BOWERO_FEISHU_PORT ?? "7800");
const webhookPort = Number(process.env.BOWERO_FEISHU_WEBHOOK_PORT ?? "7799");
for (const value of [port, webhookPort]) {
  if (!Number.isInteger(value) || value < 1 || value > 65535) {
    throw new Error("Feishu relay and webhook ports must be between 1 and 65535");
  }
}
const webhook = `http://127.0.0.1:${webhookPort}/events`;
const decryptionKey = createHash("sha256").update(encryptKey).digest();

function equal(left, right) {
  if (typeof left !== "string") return false;
  const supplied = Buffer.from(left);
  const expected = Buffer.from(right);
  return supplied.length === expected.length && timingSafeEqual(supplied, expected);
}

function signed(request, body) {
  const timestamp = request.headers["x-lark-request-timestamp"];
  const nonce = request.headers["x-lark-request-nonce"];
  const signature = request.headers["x-lark-signature"];
  if (typeof timestamp !== "string" || typeof nonce !== "string") return false;
  const expected = createHash("sha256")
    .update(timestamp).update(nonce).update(encryptKey).update(body).digest("hex");
  return equal(signature, expected);
}

function decrypt(body) {
  const { encrypt } = JSON.parse(body);
  if (typeof encrypt !== "string") throw new Error("Expected an encrypted envelope");
  const bytes = Buffer.from(encrypt, "base64");
  const decipher = createDecipheriv("aes-256-cbc", decryptionKey, bytes.subarray(0, 16));
  return JSON.parse(Buffer.concat([decipher.update(bytes.subarray(16)), decipher.final()]));
}

const server = createServer(async (request, response) => {
  if (request.method !== "POST" || request.url !== "/feishu/events") {
    response.writeHead(404).end();
    return;
  }

  let data;
  let authenticated;
  try {
    const chunks = [];
    let length = 0;
    for await (const chunk of request.iterator({ destroyOnReturn: false })) {
      length += chunk.length;
      if (length > 1024 * 1024) {
        response.writeHead(413, { Connection: "close" }).end();
        return;
      }
      chunks.push(chunk);
    }
    const body = Buffer.concat(chunks);
    authenticated = signed(request, body);
    // Feishu sends the encrypted URL challenge without event signature headers.
    if (!authenticated && request.headers["x-lark-signature"] !== undefined) {
      response.writeHead(401).end();
      return;
    }
    data = decrypt(body);
  } catch {
    response.writeHead(authenticated ? 400 : 401).end();
    return;
  }

  if (data?.type === "url_verification") {
    if (!equal(data.token, verificationToken) || typeof data.challenge !== "string") {
      response.writeHead(401).end();
      return;
    }
    response.writeHead(200, { "Content-Type": "application/json" })
      .end(JSON.stringify({ challenge: data.challenge }));
    return;
  }
  if (!authenticated || !equal(data?.header?.token, verificationToken)) {
    response.writeHead(401).end();
    return;
  }

  const { header, event } = data;
  if (data.schema !== "2.0" || header.event_type !== "im.message.receive_v1" ||
      event?.message?.chat_type !== "group" || event.message.chat_id !== chatId) {
    response.writeHead(200).end();
    return;
  }
  if (typeof header.event_id !== "string" || !/^[A-Za-z0-9_-]{1,256}$/.test(header.event_id) ||
      typeof event.message.message_id !== "string" || !event.message.message_id) {
    response.writeHead(400).end();
    return;
  }

  try {
    const accepted = await fetch(webhook, {
      method: "POST",
      redirect: "error",
      headers: {
        Authorization: `Bearer ${webhookToken}`,
        "Content-Type": "application/json",
        "Idempotency-Key": `feishu:${header.event_id}`,
      },
      body: JSON.stringify({
        platform: "feishu",
        event_id: header.event_id,
        event_type: header.event_type,
        message: event.message,
        sender: event.sender,
      }),
      signal: AbortSignal.timeout(2200),
    });
    await accepted.body?.cancel();
    response.writeHead(accepted.status === 202 ? 200 : 503).end();
  } catch {
    response.writeHead(503).end();
  }
});
server.listen(port, "127.0.0.1");
