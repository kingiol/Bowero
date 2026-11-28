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

export declare class APIError extends Error {
  readonly status: number;
  readonly code: string;
  constructor(status: number, code: string, message: string);
}

export declare class Client {
  constructor(endpoint: string, token: string);
  status(options?: RequestOptions): Promise<Status>;
  start(options?: RequestOptions): Promise<void>;
  stop(options?: RequestOptions): Promise<void>;
}
