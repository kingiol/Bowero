import type { EmbeddedRuntime } from "./embedded.js";

export type Phase = "stopped" | "starting" | "running" | "degraded" | "stopping" | "failed";

export interface SourceStatus {
  last_accepted_at: string | null;
  error_code: string | null;
  filtered: number;
}

export interface SinkStatus {
  pending: number;
  delivered: number;
  needs_attention: number;
  error_code: string | null;
  attention_delivery_id: string | null;
}

export interface Status {
  pipeline_id: string;
  phase: Phase;
  sources: Record<string, SourceStatus>;
  sinks: Record<string, SinkStatus>;
}

export interface RequestOptions {
  signal?: AbortSignal;
  timeoutMs?: number;
}

export interface DataRecord {
  version: number;
  id: string;
  pipeline_id: string;
  source: { plugin: string; instance_id: string; external_id: string };
  kind: "event" | "resource" | "snapshot" | "change";
  data_type: string;
  occurred_at?: string;
  ingested_at: string;
  payload: unknown;
  attributes: Record<string, unknown>;
  raw?: unknown;
}

export interface RecordPage {
  records: DataRecord[];
  next_cursor: string | null;
}

export declare class APIError extends Error {
  readonly status: number;
  readonly code: string;
  constructor(status: number, code: string, message: string);
}

export declare class Client {
  /** Create a client for a loopback HTTP endpoint or an HTTPS gateway. */
  static connect(endpoint: string, token: string): Client;
  /** Load a Pipeline in this process. Call start() to run it. */
  static open(options: { config: string; stateDir: string; recordsSink?: string }): Promise<EmbeddedRuntime>;
  constructor(endpoint: string, token: string, connection?: { mode?: "local" | "remote" });
  status(options?: RequestOptions): Promise<Status>;
  start(options?: RequestOptions): Promise<void>;
  stop(options?: RequestOptions): Promise<void>;
  records(options?: RequestOptions & { cursor?: string; limit?: number }): Promise<RecordPage>;
}
