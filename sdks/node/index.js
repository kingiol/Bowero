import { isIP } from "node:net";
import { EmbeddedRuntime } from "./embedded.js";

export class APIError extends Error {
  constructor(status, code, message) {
    super(message);
    this.name = "APIError";
    this.status = status;
    this.code = code;
  }
}

export class Client {
  #endpoint;
  #token;

  static connect(endpoint, token) {
    const mode = new URL(endpoint).protocol === "https:" ? "remote" : "local";
    return new this(endpoint, token, { mode });
  }

  static open({ config, stateDir, recordsSink }) {
    return EmbeddedRuntime.open(config, stateDir, { recordsSink });
  }

  constructor(endpoint, token, { mode = "local" } = {}) {
    const url = new URL(endpoint);
    const ip = url.hostname;
    const loopback = ip === "[::1]" || (isIP(ip) === 4 && ip.startsWith("127."));
    const atOrigin = url.pathname === "/" && !url.search && !url.hash && !url.username && !url.password;
    if (mode === "local" && (!atOrigin || !loopback || url.protocol !== "http:")) {
      throw new TypeError("Bowero requires a loopback HTTP endpoint");
    }
    if (mode === "remote" && (!atOrigin || url.protocol !== "https:")) {
      throw new TypeError("Bowero requires an HTTPS service origin");
    }
    if (mode !== "local" && mode !== "remote") {
      throw new TypeError("Bowero requires a local or remote connection mode");
    }
    if (typeof token !== "string" || !token.trim() || /[\r\n]/.test(token)) {
      throw new TypeError("Bowero requires a valid control token");
    }
    this.#endpoint = url.origin;
    this.#token = token;
  }

  status(options) {
    return this.#request("GET", "/v1/status", options);
  }

  start(options) {
    return this.#request("POST", "/v1/pipeline/start", options);
  }

  stop(options) {
    return this.#request("POST", "/v1/pipeline/stop", options);
  }

  records({ cursor, limit, ...options } = {}) {
    const query = new URLSearchParams();
    if (cursor !== undefined) query.set("cursor", cursor);
    if (limit !== undefined) query.set("limit", limit);
    const path = query.size ? "/v1/records?" + query : "/v1/records";
    return this.#request("GET", path, options);
  }

  async #request(method, path, options) {
    const deadline = AbortSignal.timeout(options?.timeoutMs ?? 10_000);
    const signal = options?.signal ? AbortSignal.any([deadline, options.signal]) : deadline;
    const response = await fetch(this.#endpoint + path, {
      method, signal, redirect: "error",
      headers: { Authorization: "Bearer " + this.#token, Accept: "application/json" },
    });
    if (response.status !== 200 && (method === "GET" || response.status !== 202)) {
      const body = await response.json().catch(() => null);
      throw new APIError(
        response.status,
        typeof body?.code === "string" ? body.code : "invalid_response",
        typeof body?.message === "string" ? body.message : "Unexpected response from the runtime",
      );
    }
    if (method === "GET") {
      return response.json();
    }
    await response.body?.cancel();
  }
}
