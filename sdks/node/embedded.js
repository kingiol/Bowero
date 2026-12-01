import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const sdkVersion = require("./package.json").version;

export class EmbeddedError extends Error {
  constructor(code, message) {
    super(message);
    this.name = "EmbeddedError";
    this.code = code;
  }
}

function unwrap(result) {
  const { value, error } = JSON.parse(result);
  if (error) throw new EmbeddedError(error.code, error.message);
  return value;
}

export class EmbeddedRuntime {
  #runtime;

  constructor(runtime) {
    this.#runtime = runtime;
  }

  static async open(config, stateDir, { recordsSink } = {}) {
    const packageName = `@bowero/embedded-${process.platform}-${process.arch}`;
    let addonPath;
    try {
      addonPath = require.resolve(packageName);
    } catch (cause) {
      if (cause.code !== "MODULE_NOT_FOUND") throw cause;
      throw new Error(`The embedded runtime for ${process.platform}-${process.arch} is unavailable. Install @bowero/sdk with optional dependencies on a supported platform.`, { cause });
    }
    const { version } = require(`${packageName}/package.json`);
    if (version !== sdkVersion) {
      throw new EmbeddedError("runtime_version_mismatch", `Expected ${packageName}@${sdkVersion}, found ${version}`);
    }
    const { NativeRuntime } = require(addonPath);
    try {
      return new EmbeddedRuntime(await NativeRuntime.open(config, stateDir, recordsSink));
    } catch (error) {
      if (error.message.startsWith('{"error":')) unwrap(error.message);
      throw error;
    }
  }

  async start({ once = false } = {}) {
    unwrap(await this.#runtime.start(once));
  }

  async stop() {
    unwrap(await this.#runtime.stop());
  }

  async status() {
    return unwrap(await this.#runtime.status());
  }

  async records({ cursor, limit = 50 } = {}) {
    if (!Number.isInteger(limit) || limit < 1 || limit > 100) {
      throw new EmbeddedError("invalid_config", "Record page limit must be an integer from 1 to 100");
    }
    return unwrap(await this.#runtime.records(cursor, limit));
  }

  async close() {
    unwrap(await this.#runtime.close());
  }
}
