/**
 * Productions: multi-scene videos from an idea to a posted render. The server runs each stage;
 * this module reads a production, sends what a person does to it, and answers the questions the
 * screens ask (which stage is next, which take a shot shows, how the timeline plays).
 *
 * Shapes mirror `looptake_core::production` as `GET /productions/{id}` writes it.
 */
import { count } from './analytics';
import { API_V1, apiRequest, newIdempotencyKey } from './api';
import { formatCost } from './cost';

export const PRODUCTION_PATHS = {
  templates: `${API_V1}/productions/templates`,
  list: `${API_V1}/productions`,
  one: (id: string) => `${API_V1}/productions/${encodeURIComponent(id)}`,
  run: (id: string, stage: StageId) => `${API_V1}/productions/${encodeURIComponent(id)}/stages/${stage}/run`,
  approve: (id: string, stage: StageId) => `${API_V1}/productions/${encodeURIComponent(id)}/stages/${stage}/approve`,
  cancel: (id: string) => `${API_V1}/productions/${encodeURIComponent(id)}/cancel`,
  takes: (id: string) => `${API_V1}/productions/${encodeURIComponent(id)}/takes`,
  pick: (id: string, take: string) => `${API_V1}/productions/${encodeURIComponent(id)}/takes/${encodeURIComponent(take)}/pick`,
  timeline: (id: string) => `${API_V1}/productions/${encodeURIComponent(id)}/timeline`,
  export: (id: string) => `${API_V1}/productions/${encodeURIComponent(id)}/export`,
  publish: (id: string) => `${API_V1}/productions/${encodeURIComponent(id)}/publish`,
  series: `${API_V1}/series`,
  oneSeries: (id: string) => `${API_V1}/series/${encodeURIComponent(id)}`,
} as const;

/** How often a board reads a production while a stage runs, and while it waits. */
export const POLL_RUNNING_MS = 2000;
export const POLL_IDLE_MS = 10000;

export const STAGES = ['brief', 'script', 'cast', 'storyboard', 'shots', 'sound', 'edit', 'render', 'review', 'publish'] as const;
export type StageId = (typeof STAGES)[number];

export const STAGE_LABELS: Record<StageId, string> = {
  brief: 'Brief',
  script: 'Script',
  cast: 'Cast',
  storyboard: 'Storyboard',
  shots: 'Shots',
  sound: 'Sound',
  edit: 'Edit',
  render: 'Render',
  review: 'Review',
  publish: 'Publish',
};

/** Stages that start paid takes. */
export const PAID_STAGES: readonly StageId[] = ['cast', 'storyboard', 'shots', 'sound'];

/** The stages whose only cost is a language-model call: its price is known when it has run. */
export const MODEL_CALL_STAGES: readonly StageId[] = ['script', 'review'];

export type StageStatus = 'waiting' | 'queued' | 'running' | 'approval' | 'done' | 'failed' | 'stale';
export type ProductionStatus = 'idle' | 'running' | 'approval' | 'failed' | 'done' | 'published';
export type Gate = 'auto' | 'approve';
export type Aspect = '9:16' | '16:9' | '1:1' | '4:5';
export type Purpose = 'sheet' | 'frame' | 'video' | 'voice' | 'music';
export type TakeStatus = 'waiting' | 'running' | 'succeeded' | 'failed' | 'skipped';
export type TransitionKind = 'cut' | 'fade' | 'whip' | 'match';

export interface StageState {
  stage: StageId;
  status: StageStatus;
  gate: Gate;
  notes?: string | null;
  error?: string | null;
  runs: number;
  estimateUsd: number;
}

export interface CastMember {
  element: string;
  kind: 'character' | 'location' | 'prop' | 'product' | 'voice';
  name: string;
  description: string;
  imageUrl?: string | null;
  voice?: string | null;
  sheet?: string | null;
}

export interface Line {
  id: string;
  /** A cast Element id; null is the narrator. */
  speaker: string | null;
  text: string;
  direction?: string | null;
}

export interface Scene {
  id: string;
  heading: string;
  summary: string;
  beats: string[];
  lines: Line[];
}

export interface Script {
  logline: string;
  scenes: Scene[];
}

export interface Shot {
  id: string;
  scene: string;
  description: string;
  camera?: string | null;
  seconds: number;
  cast: string[];
  lines: string[];
  framePrompt: string;
  videoPrompt: string;
  imageModel: string;
  videoModel: string;
  frame?: string | null;
  take?: string | null;
}

export interface Take {
  id: string;
  purpose: Purpose;
  owner: string;
  model: string;
  prompt: string;
  estimateUsd: number;
  status: TakeStatus;
  runId: string | null;
  itemId: string | null;
  url: string | null;
  seconds: number | null;
  error: string | null;
}

export interface Clip {
  shot: string;
  src: string;
  inMs: number;
  outMs: number;
  speed: number;
  holdMs: number;
  transition: { kind: TransitionKind; ms: number };
  still: boolean;
}

export interface VoiceClip {
  line: string;
  src: string;
  atMs: number;
  ms: number;
  text: string;
  gainDb: number;
}

export interface Overlay {
  kind: 'title' | 'lowerThird';
  text: string;
  detail?: string | null;
  atMs: number;
  ms: number;
}

export interface Timeline {
  aspect: Aspect;
  clips: Clip[];
  captions: { enabled: boolean; style: 'karaoke' | 'block' };
  overlays: Overlay[];
  voice: VoiceClip[];
  music?: { src: string; gainDb: number; duckDb: number } | null;
  sfx: { cue: string; atMs: number; gainDb: number }[];
}

export interface Check {
  kind: string;
  passed: boolean;
  detail: string;
  shot?: string | null;
  atMs?: number | null;
}

export interface Production {
  id: string;
  workspaceId: string;
  seriesId: string | null;
  episode: number | null;
  title: string;
  template: string;
  status: ProductionStatus;
  revision: number;
  brief: { idea: string; script?: string | null; referenceUrl?: string | null };
  settings: {
    aspect: Aspect;
    seconds: number;
    language: string;
    look?: string | null;
    camera?: string | null;
    captions: boolean;
    music: boolean;
    draft: boolean;
    models: { image: string; video: string; speech: string; music: string };
  };
  stages: StageState[];
  cast: CastMember[];
  script: Script | null;
  storyboard: { shots: Shot[] } | null;
  sound: { voiceModel: string; voices: Record<string, string>; lines: Record<string, string>; music?: { model: string; prompt: string; take?: string | null } | null } | null;
  timeline: Timeline | null;
  output: { videoUrl: string; posterUrl?: string | null; durationMs: number; contentHash: string; srtUrl?: string | null; vttUrl?: string | null } | null;
  review: { checks: Check[]; fixes: { action: string; shot?: string | null; reason: string }[] } | null;
  postId: string | null;
  takes: Take[];
  estimateUsd: number;
  createdAt: string;
  updatedAt: string;
}

export interface ProductionSummary {
  id: string;
  title: string;
  template: string;
  status: ProductionStatus;
  seriesId: string | null;
  episode: number | null;
  aspect: Aspect;
  stages: { stage: StageId; status: StageStatus }[];
  posterUrl: string | null;
  videoUrl: string | null;
  estimateUsd: number;
  updatedAt: string;
}

export interface Template {
  id: string;
  name: string;
  summary: string;
  aspect: Aspect;
  seconds: { min: number; max: number; default: number };
}

export interface Series {
  id: string;
  title: string;
  bible: { premise: string; tone: string; runningJokes: string[]; rules: string[]; episodes: { number: number; title: string; summary: string }[] };
}

export interface NewProduction {
  title: string;
  template: string;
  idea: string;
  script?: string;
  referenceUrl?: string;
  aspect?: Aspect;
  seconds?: number;
  look?: string;
  cast?: string[];
  seriesId?: string;
  draft?: boolean;
}

export const listTemplates = (signal?: AbortSignal) => apiRequest<Template[]>('GET', PRODUCTION_PATHS.templates, { signal });
export const listProductions = (signal?: AbortSignal) => apiRequest<ProductionSummary[]>('GET', PRODUCTION_PATHS.list, { signal });
export const listSeries = (signal?: AbortSignal) => apiRequest<Series[]>('GET', PRODUCTION_PATHS.series, { signal });
export const getProduction = (id: string, signal?: AbortSignal) => apiRequest<Production>('GET', PRODUCTION_PATHS.one(id), { signal });

export async function createProduction(body: NewProduction): Promise<Production> {
  const made = await apiRequest<Production>('POST', PRODUCTION_PATHS.list, { body, idempotencyKey: newIdempotencyKey() ?? undefined });
  count('make', { with: 'production' });
  return made;
}

export const createSeries = (title: string, premise: string) =>
  apiRequest<Series>('POST', PRODUCTION_PATHS.series, { body: { title, bible: { premise } } });

export const runStage = (id: string, stage: StageId, notes?: string) =>
  apiRequest<Production>('POST', PRODUCTION_PATHS.run(id, stage), { body: notes ? { notes } : {} });

export const approveStage = (id: string, stage: StageId) => apiRequest<Production>('POST', PRODUCTION_PATHS.approve(id, stage), { body: {} });

export const cancelStage = (id: string) => apiRequest<Production>('POST', PRODUCTION_PATHS.cancel(id), { body: {} });

export const retake = (id: string, owner: string, purpose: Purpose, prompt?: string) =>
  apiRequest<Production>('POST', PRODUCTION_PATHS.takes(id), { body: prompt ? { owner, purpose, prompt } : { owner, purpose } });

export const pickTake = (id: string, take: string) => apiRequest<Production>('POST', PRODUCTION_PATHS.pick(id, take), { body: {} });

export const patchProduction = (production: Production, change: Record<string, unknown>) =>
  apiRequest<Production>('PATCH', PRODUCTION_PATHS.one(production.id), { body: { revision: production.revision, ...change } });

export const saveTimeline = (production: Production, timeline: Timeline) =>
  apiRequest<Production>('PATCH', PRODUCTION_PATHS.timeline(production.id), { body: { revision: production.revision, timeline } });

export const publishProduction = (id: string, body: { accounts: string[]; caption: string; hashtags?: string[]; at?: string }) =>
  apiRequest<Production>('POST', PRODUCTION_PATHS.publish(id), { body });

/** The stage a person acts on next: the one waiting for approval, running, failed, or the first not done. */
export function currentStage(production: Production): StageState | null {
  const order = ['approval', 'running', 'queued', 'failed'] as const;
  for (const status of order) {
    const found = production.stages.find((stage) => stage.status === status);
    if (found) return found;
  }
  return production.stages.find((stage) => stage.status !== 'done' && stage.stage !== 'publish') ?? null;
}

/** Whether every stage before `stage` is done, so it can run. */
export function canRun(production: Production, stage: StageId): boolean {
  const index = STAGES.indexOf(stage);
  if (production.stages.some((state) => state.status === 'queued' || state.status === 'running')) return false;
  return production.stages.slice(0, index).every((state) => state.status === 'done');
}

/** The take with this id. */
export function takeOf(production: Production, id: string | null | undefined): Take | null {
  if (!id) return null;
  return production.takes.find((take) => take.id === id) ?? null;
}

/** Every take of one owner and purpose, newest first. */
export function takesOf(production: Production, owner: string, purpose: Purpose): Take[] {
  return production.takes.filter((take) => take.owner === owner && take.purpose === purpose).reverse();
}

/** Total length of a timeline, in ms: each clip's trimmed length at its speed, plus its hold. */
export function clipMs(clip: Clip): number {
  return Math.floor(((clip.outMs - clip.inMs) * 100) / Math.max(1, clip.speed)) + clip.holdMs;
}

export function timelineMs(timeline: Timeline): number {
  return timeline.clips.reduce((sum, clip) => sum + clipMs(clip), 0);
}

/** Where each clip starts. */
export function clipStarts(timeline: Timeline): number[] {
  let at = 0;
  return timeline.clips.map((clip) => {
    const start = at;
    at += clipMs(clip);
    return start;
  });
}

/** The clip playing at `ms`, and how far into its source. */
export function clipAt(timeline: Timeline, ms: number): { index: number; sourceMs: number } | null {
  const starts = clipStarts(timeline);
  for (let index = timeline.clips.length - 1; index >= 0; index -= 1) {
    if (starts[index] <= ms) {
      const clip = timeline.clips[index];
      const into = Math.min(ms - starts[index], clip.outMs - clip.inMs);
      return { index, sourceMs: clip.inMs + into };
    }
  }
  return null;
}

/** A provider price as a person reads it: credits in the cloud, USD with billing off. */
export function usd(amount: number): string {
  return formatCost(amount);
}
