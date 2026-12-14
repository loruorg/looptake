import type { ApiErrorType, LabRun, LooptakeResources } from './endpoints.gen.js';

export * from './endpoints.gen.js';

export declare const VERSION: string;
export declare const DEFAULT_TIMEOUT_MS: number;
export declare const DEFAULT_MAX_RETRIES: number;
export declare const MAX_RETRY_AFTER_MS: number;
export declare const TERMINAL_RUN_STATUSES: readonly ['succeeded', 'failed'];

export interface ClientOptions {
  /** An API key (`lt_live_…`). Every endpoint needs one except `models.list`. */
  apiKey?: string;
  /** Default: `https://looptake.com/api/v1`. */
  baseUrl?: string;
  /** Default: the global `fetch`. */
  fetch?: typeof fetch;
  /** Per attempt. Default: 60 000. */
  timeoutMs?: number;
  /** Retries of a request that is safe to repeat. Default: 2. */
  maxRetries?: number;
}

export interface RequestOptions {
  /**
   * Sent as `Idempotency-Key`. Endpoints that use the plan or publish get a random key when this
   * is not set. The same key with the same body replays the first answer.
   */
  idempotencyKey?: string;
  signal?: AbortSignal;
  headers?: Record<string, string>;
  timeoutMs?: number;
  maxRetries?: number;
}

export interface Pagination {
  total: number;
  page: number;
  limit: number;
  pages: number;
  /** On `GET /lab/runs`: send it back as `cursor` for the next page. Null on the last. */
  nextCursor?: string | null;
}

/** What a paginated endpoint returns. */
export interface Page<T> {
  data: T;
  pagination: Pagination;
}

export interface WaitOptions {
  /** First delay between polls. Default: 2 000. */
  intervalMs?: number;
  /** Default: 15 000. */
  maxIntervalMs?: number;
  /** Default: 600 000. */
  timeoutMs?: number;
  signal?: AbortSignal;
  onPoll?: (run: LabRun) => void;
}

/** `error.type` from the API. */
export type ErrorType = ApiErrorType;

export declare class LooptakeError extends Error {
  readonly name: 'LooptakeError';
  readonly type: ErrorType;
  readonly status: number;
  /** From `Retry-After`, when the answer had one. */
  readonly retryAfterMs: number | null;
  /** The method that failed, such as `lab.runs.create`. */
  readonly endpoint: string;
  /** The parsed error body, or its text when it was not JSON. */
  readonly body: unknown;
}

export declare class LooptakeTimeoutError extends Error {
  readonly name: 'LooptakeTimeoutError';
  readonly run: LabRun;
}

export declare function retryAfterMs(value: string | null | undefined, now?: number): number | null;

export interface Looptake extends LooptakeResources {}

export declare class Looptake {
  constructor(options?: ClientOptions);
  /** Poll a lab run until it is `succeeded` or `failed`, then return it. */
  waitFor(run: string | { id: string; status?: string }, options?: WaitOptions): Promise<LabRun>;
}

export default Looptake;
