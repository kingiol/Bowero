import type { RecordPage, Status } from "./index.js";

export declare class EmbeddedError extends Error {
  readonly code: string;
  constructor(code: string, message: string);
}

export declare class EmbeddedRuntime {
  private constructor();
  static open(config: string, stateDir: string, options?: { recordsSink?: string }): Promise<EmbeddedRuntime>;
  start(options?: { once?: boolean }): Promise<void>;
  stop(): Promise<void>;
  status(): Promise<Status>;
  records(options?: { cursor?: string; limit?: number }): Promise<RecordPage>;
  close(): Promise<void>;
}
