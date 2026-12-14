/**
 * Plans: Brief cards that chain up to eight Lab steps, where a step takes the output of earlier
 * ones, and that may end in a post. The planner prices a plan and never runs it. Run sends it to
 * `POST /lab/chains`; the server runs the steps one after another, stops at the first failed step,
 * and keeps going when the tab is closed. `GET /lab/chains/{id}` reads where it is.
 *
 * The readers drop what the Lab cannot show or send back. A plan with one unreadable step is no
 * plan, because its steps name each other by number.
 *
 * Reads no other Lab module at run time: `director.ts` reads plan cards through this one, and
 * `lab.ts` imports `director.ts`.
 */
import { API_V1, ApiError, apiRequest } from './api';
import { formatStamp } from './posts';
import type { PlatformId } from '../data/platforms';

/** The most steps a plan has. Mirrors `looptake_core::chain::MAX_STEPS`. */
export const PLAN_MAX_STEPS = 8;

/** How often the Brief reads a running chain. */
export const CHAIN_POLL_MS = 5000;

/** Next to `LAB_PATHS`, on the same prefix. */
export const CHAIN_PATHS = {
  chains: `${API_V1}/lab/chains`,
  chain: (id: string) => `${API_V1}/lab/chains/${encodeURIComponent(id)}`,
} as const;

/** What a step makes. */
export type StepOutput = 'video' | 'image' | 'audio' | 'post';

/** What a finished step's file is. */
export type ResultKind = 'video' | 'image' | 'audio';

/** What the planner based a plan on: a trend, or one of the team's posts. */
export interface PlanSource {
  kind: 'trend' | 'post';
  id: string;
  /** Plain words from the server: "Trend on TikTok: #desksetup". */
  label: string;
}

export interface PostAccount {
  id: string;
  /** The account's ViceVox network, such as `tiktok`, or null when the plan does not name it. */
  network: string | null;
  handle: string;
}

/** The post a post step makes. */
export interface PlanPost {
  accounts: PostAccount[];
  /** RFC 3339. A video that is ready later posts when it is ready. */
  at: string;
  timezone: string;
  caption: string;
  hashtags: string[];
  /** It waits for a reviewer instead of being scheduled. */
  approval: boolean;
}

/** What a step is, in a plan and in the chain that runs it. */
export interface StepShape {
  /** 1-based. */
  number: number;
  /** A Lab run kind, or `post`. */
  tool: string;
  /** Plain words from the server: "Reframe to 9:16". */
  title: string;
  /** The steps it takes its inputs from, each before it. */
  from: number[];
  output: StepOutput;
  /** A catalog id; null for clip tools and the post. */
  model: string | null;
  seconds: number | null;
  /** Its quote in USD, markup included. Clip tools and the post cost 0. */
  estimateUsd: number;
  post: PlanPost | null;
}

export interface PlanStep extends StepShape {
  /** Opaque: sent back unchanged in `POST /lab/chains`. */
  settings: Record<string, unknown>;
}

/** A card that runs a chain of steps: `POST /lab/chains`. */
export interface PlanAction {
  type: 'plan';
  title: string;
  sources: PlanSource[];
  steps: PlanStep[];
  /** The steps' total. */
  estimateUsd: number;
  maxSteps: number;
}

export type ChainStatus = 'running' | 'succeeded' | 'failed';

export type StepStatus = 'waiting' | 'running' | 'succeeded' | 'failed' | 'skipped';

export interface StepResult {
  url: string;
  kind: ResultKind;
  seconds: number | null;
}

export interface ChainStep extends StepShape {
  status: StepStatus;
  runId: string | null;
  itemId: string | null;
  postId: string | null;
  result: StepResult | null;
  error: string | null;
}

/** A plan that Run started. */
export interface Chain {
  id: string;
  workspaceId: string | null;
  title: string;
  status: ChainStatus;
  failedStep: number | null;
  /** "Step 2 failed: the provider refused the prompt." */
  error: string | null;
  estimateUsd: number;
  sources: PlanSource[];
  steps: ChainStep[];
  postId: string | null;
  maxSteps: number;
  createdAt: string;
  updatedAt: string;
  finishedAt: string | null;
}

/** The body of `POST /lab/chains`. */
export interface ChainBody {
  title: string;
  sources: { kind: PlanSource['kind']; id: string }[];
  steps: { tool: string; from: number[]; settings: Record<string, unknown> }[];
  workspaceId?: string;
}

// ── reading ─────────────────────────────────────────────────────────────────

type Entry = Record<string, unknown>;

const OUTPUTS: ReadonlySet<string> = new Set<StepOutput>(['video', 'image', 'audio', 'post']);
const RESULT_KINDS: ReadonlySet<string> = new Set<ResultKind>(['video', 'image', 'audio']);
/** Every account is a ViceVox account. */
const PLATFORMS: ReadonlySet<string> = new Set<PlatformId>(['vicevox']);
const CHAIN_STATUSES: ReadonlySet<string> = new Set<ChainStatus>(['running', 'succeeded', 'failed']);
const STEP_STATUSES: ReadonlySet<string> = new Set<StepStatus>(['waiting', 'running', 'succeeded', 'failed', 'skipped']);

const entryOf = (value: unknown): Entry | null =>
  typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Entry) : null;
const text = (value: unknown): string => (typeof value === 'string' ? value : '');
const textOrNull = (value: unknown): string | null => (typeof value === 'string' && value !== '' ? value : null);
const amount = (value: unknown): number | null =>
  typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null;
const count = (value: unknown): number | null => (Number.isInteger(value) && (value as number) > 0 ? (value as number) : null);

/** An http(s) URL, the only kind a result link may carry. */
function webUrl(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  try {
    const protocol = new URL(value).protocol;
    return protocol === 'https:' || protocol === 'http:' ? value : null;
  } catch {
    return null;
  }
}

function readSources(value: unknown): PlanSource[] {
  return (Array.isArray(value) ? value : []).flatMap((raw): PlanSource[] => {
    const entry = entryOf(raw);
    if (entry === null || (entry.kind !== 'trend' && entry.kind !== 'post')) return [];
    const id = text(entry.id);
    const label = text(entry.label).trim();
    return id === '' || label === '' ? [] : [{ kind: entry.kind, id, label }];
  });
}

function readPost(value: unknown): PlanPost | null {
  const entry = entryOf(value);
  if (entry === null) return null;
  const accounts = (Array.isArray(entry.accounts) ? entry.accounts : []).flatMap((raw): PostAccount[] => {
    const account = entryOf(raw);
    if (account === null || !PLATFORMS.has(text(account.platform))) return [];
    const id = text(account.id);
    const handle = text(account.handle);
    return id === '' || handle === '' ? [] : [{ id, network: textOrNull(account.vicevoxPlatform), handle }];
  });
  const at = text(entry.at);
  if (accounts.length === 0 || Number.isNaN(Date.parse(at))) return null;
  return {
    accounts,
    at,
    timezone: text(entry.timezone) || 'UTC',
    caption: text(entry.caption),
    hashtags: (Array.isArray(entry.hashtags) ? entry.hashtags : []).filter(
      (tag): tag is string => typeof tag === 'string' && tag !== '',
    ),
    approval: entry.approval === true,
  };
}

/**
 * The fields a plan step and a chain step share, or null when the step is not one the Lab can
 * show: a number out of order, an input that is not an earlier step, an unknown output, a price
 * that is not a price. A plan's post step must carry its post; a chain's may have lost it.
 */
function readStep(entry: Entry, index: number, needPost: boolean): StepShape | null {
  const number = index + 1;
  if (entry.number !== number) return null;
  const tool = text(entry.tool);
  const output = text(entry.output);
  const estimateUsd = amount(entry.estimateUsd);
  if (!/^[a-z][a-z0-9-]*$/.test(tool) || !OUTPUTS.has(output) || estimateUsd === null) return null;
  if ((tool === 'post') !== (output === 'post')) return null;
  if (!Array.isArray(entry.from)) return null;
  const from: number[] = [];
  for (const step of entry.from) {
    if (!Number.isInteger(step) || step < 1 || step >= number || from.includes(step)) return null;
    from.push(step);
  }
  const post = output === 'post' ? readPost(entry.post) : null;
  if (needPost && output === 'post' && post === null) return null;
  return {
    number,
    tool,
    title: text(entry.title).trim() || `Step ${number}`,
    from,
    output: output as StepOutput,
    model: textOrNull(entry.model),
    seconds: amount(entry.seconds),
    estimateUsd,
    post,
  };
}

/** Every entry read, or null when one of them is not readable. */
function readAll<T>(value: unknown, read: (entry: Entry, index: number) => T | null): T[] | null {
  if (!Array.isArray(value)) return null;
  const out: T[] = [];
  for (const [index, raw] of value.entries()) {
    const entry = entryOf(raw);
    const item = entry === null ? null : read(entry, index);
    if (item === null) return null;
    out.push(item);
  }
  return out;
}

const sumUsd = (steps: readonly StepShape[]): number =>
  steps.reduce((sum, step) => sum + Math.round(step.estimateUsd * 100), 0) / 100;

/** A plan card from the API, or null for one the Lab cannot show or run. */
export function toPlanAction(value: unknown): PlanAction | null {
  const entry = entryOf(value);
  if (entry === null || entry.type !== 'plan') return null;
  const maxSteps = count(entry.maxSteps) ?? PLAN_MAX_STEPS;
  const steps = readAll(entry.steps, (raw, index): PlanStep | null => {
    const step = readStep(raw, index, true);
    const settings = entryOf(raw.settings);
    return step === null || settings === null ? null : { ...step, settings };
  });
  if (steps === null || steps.length === 0 || steps.length > maxSteps) return null;
  return {
    type: 'plan',
    title: text(entry.title).trim() || 'Plan',
    sources: readSources(entry.sources),
    steps,
    estimateUsd: amount(entry.estimateUsd) ?? sumUsd(steps),
    maxSteps,
  };
}

function readResult(value: unknown): StepResult | null {
  const entry = entryOf(value);
  const url = webUrl(entry?.url);
  if (entry === null || url === null || !RESULT_KINDS.has(text(entry.kind))) return null;
  return { url, kind: entry.kind as ResultKind, seconds: amount(entry.seconds) };
}

/** A chain from the API, or null when it has no id or a step the Lab cannot show. */
export function toChain(value: unknown): Chain | null {
  const entry = entryOf(value);
  if (entry === null) return null;
  const id = text(entry.id);
  const status = text(entry.status);
  if (id === '' || !CHAIN_STATUSES.has(status)) return null;
  const steps = readAll(entry.steps, (raw, index): ChainStep | null => {
    const step = readStep(raw, index, false);
    const stepStatus = text(raw.status);
    if (step === null || !STEP_STATUSES.has(stepStatus)) return null;
    return {
      ...step,
      status: stepStatus as StepStatus,
      runId: textOrNull(raw.runId),
      itemId: textOrNull(raw.itemId),
      postId: textOrNull(raw.postId),
      result: readResult(raw.result),
      error: textOrNull(raw.error),
    };
  });
  if (steps === null || steps.length === 0) return null;
  const failedStep = count(entry.failedStep);
  return {
    id,
    workspaceId: textOrNull(entry.workspaceId),
    title: text(entry.title).trim() || 'Plan',
    status: status as ChainStatus,
    failedStep: failedStep !== null && failedStep <= steps.length ? failedStep : null,
    error: textOrNull(entry.error),
    estimateUsd: amount(entry.estimateUsd) ?? sumUsd(steps),
    sources: readSources(entry.sources),
    steps,
    postId: textOrNull(entry.postId),
    maxSteps: count(entry.maxSteps) ?? PLAN_MAX_STEPS,
    createdAt: text(entry.createdAt),
    updatedAt: text(entry.updatedAt),
    finishedAt: textOrNull(entry.finishedAt),
  };
}

// ── writing ─────────────────────────────────────────────────────────────────

/** The body of `POST /lab/chains` for a plan card. */
export function chainBody(plan: PlanAction, workspaceId: string | null): ChainBody {
  return {
    title: plan.title,
    sources: plan.sources.map(({ kind, id }) => ({ kind, id })),
    steps: plan.steps.map(({ tool, from, settings }) => ({ tool, from, settings })),
    ...(workspaceId ? { workspaceId } : {}),
  };
}

/** True when Run makes a post: a scheduled one, or one that waits for approval. */
export function planHasPost(plan: PlanAction): boolean {
  return plan.steps.some((step) => step.output === 'post');
}

/** `2`, `2 and 3`, `1, 2 and 3`. */
function numberList(numbers: readonly number[]): string {
  if (numbers.length < 2) return numbers.join('');
  return `${numbers.slice(0, -1).join(', ')} and ${numbers.at(-1)}`;
}

/** "Uses step 1", "Uses steps 1 and 2", or null for a step that takes no earlier output. */
export function usesLine(from: readonly number[]): string | null {
  if (from.length === 0) return null;
  return `Uses ${from.length === 1 ? 'step' : 'steps'} ${numberList(from)}`;
}

/** When a post publishes, in the zone it was planned in: `31 Oct 2026, 18:00 CET`. */
export function postWhen(post: PlanPost): string {
  return formatStamp(post.at, post.timezone) ?? post.at;
}

/** One plain sentence: which step runs, why the chain stopped, or when its post goes out. */
export function chainSummary(chain: Chain): string {
  const total = chain.steps.length;
  if (chain.status === 'failed') {
    const failed = chain.failedStep === null ? null : chain.steps[chain.failedStep - 1];
    return chain.error ?? failed?.error ?? (failed ? `Step ${failed.number} failed.` : 'The plan stopped.');
  }
  if (chain.status === 'succeeded') {
    const post = chain.steps.find((step) => step.output === 'post')?.post ?? null;
    if (post !== null) {
      return post.approval
        ? `Done. The post for ${postWhen(post)} waits for approval.`
        : `Done. The post is scheduled for ${postWhen(post)}.`;
    }
    return total === 1 ? 'Done.' : `Done. All ${total} steps finished.`;
  }
  const running = chain.steps.filter((step) => step.status === 'running').map((step) => step.number);
  if (running.length > 0) return `Running ${running.length === 1 ? 'step' : 'steps'} ${numberList(running)} of ${total}.`;
  const next = chain.steps.find((step) => step.status === 'waiting');
  return next ? `Starting step ${next.number} of ${total}.` : 'Starting.';
}

// ── requests ────────────────────────────────────────────────────────────────

function accepted(data: unknown): Chain {
  const chain = toChain(data);
  if (chain === null) throw new ApiError('internal_error', 'The plan answer carried no chain.');
  return chain;
}

/** `POST /lab/chains`: 202 with the chain. 400 names the step, 402 means the holds do not fit. */
export async function startChain(body: ChainBody, idempotencyKey?: string): Promise<Chain> {
  const data = await apiRequest<unknown>('POST', CHAIN_PATHS.chains, {
    body,
    idempotencyKey,
    idempotent: idempotencyKey === undefined,
  });
  return accepted(data);
}

export async function fetchChain(id: string, signal?: AbortSignal): Promise<Chain> {
  return accepted(await apiRequest<unknown>('GET', CHAIN_PATHS.chain(id), { signal }));
}
