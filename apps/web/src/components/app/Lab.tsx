/**
 * The Lab: one workspace for every image, video and audio model. The Director writes the prompt,
 * Looks and camera moves style it, Cast & Sets attach labeled references, and Compare runs it on up
 * to six models with each price shown before the press. Audio speaks text, changes a voice and
 * makes music; Edit a clip restyles, upscales, captions, remixes, swaps a face, dubs, re-syncs lips,
 * and makes a portrait talk. Clip tools trim, reframe, mute, retime, colour and join clips with no
 * model; Image tools remove a background, relight or expand a picture. Influencer builds a character
 * and renders its reference sheet. Product avatar makes a photo of a person with a product, then
 * makes that photo talk.
 *
 * The catalog is local data, so the model list, eligibility and every price render without the
 * API. Calls to the Lab API fail softly: a failed call says so beside the control that made it.
 * Running runs are polled every 4 s, backing off while nothing changes, and not at all while the
 * tab is hidden. The month's usage is re-read from the API, never computed here.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { API_V1, ApiError, apiRequest, field, newIdempotencyKey } from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import { CATALOG } from '../../data/catalog.gen';
import { CAMERA_MOVES } from '../../data/cameraMoves';
import { LOOKS } from '../../data/director';
import { RECIPES } from '../../data/recipes';
import type { Recipe } from '../../data/recipes';
import { SHOWCASE } from '../../data/showcase';
import type { CatalogModel } from '../../lib/catalog';
import { formatUsd } from '../../lib/catalog';
import type {
  BriefAction,
  BriefRecipeAction,
  BriefRunAction,
  ClipToolKind,
  DirectorKind,
  ImageFields,
  ImageToolKind,
  LookText,
  Prefill,
  RunKind,
  RunSettings,
  VideoFields,
} from '../../lib/director';
import {
  briefPrefill,
  briefRunBody,
  briefSettings,
  recipeRunBody,
  applyRecipe,
  castLabel,
  eligible,
  emptyImageFields,
  emptyVideoFields,
  estimateRun,
  fromShowcase,
  isClipTool,
  isImageTool,
  labLink,
  maxModelsFor,
  renderPrompt,
  renderRaw,
  seedOk,
  speechCharacters,
  tierFor,
  voiceFor,
} from '../../lib/director';
import type { Composed, LabItem, LabRun, Reference, RunRequest, SavedLook, SheetRequest, NewReference, ToolFields, Twist } from '../../lib/lab';
import {
  EMPTY_TOOLS,
  findTranscript,
  influencerBlocked,
  influencerSheet,
  keepSheet,
  sheetCount,
  isToolKind,
  toolBlocked,
  toolBody,
  toolSettings,
  advise,
  compose,
  deleteLook,
  deleteReference,
  finishItem,
  getRun,
  isActive,
  labErrorMessage,
  listLooks,
  listReferences,
  listRuns,
  lookFromImage,
  makeSheets,
  saveLook,
  saveReference,
  startRun,
} from '../../lib/lab';
import type { ClipFields, ImageToolFields } from '../../lib/clipTools';
import {
  EMPTY_CLIP,
  EMPTY_IMAGE_TOOL,
  clipToolBlocked,
  clipToolBody,
  clipToolTitle,
  imageToolBlocked,
  imageToolBody,
  imageToolTitle,
} from '../../lib/clipTools';
import Confirm from './Confirm.tsx';
import Brief from './lab/Brief';
import Director from './lab/Director';
import EditPanel, { EMPTY_EDIT, MAX_LIPSYNC_SECONDS, MAX_SOURCE_SECONDS, speechSeconds } from './lab/EditPanel';
import Recipes from './lab/Recipes';
import Effects from './lab/Effects';
import type { DirectorStyle } from './lab/CameraPicker';
import { EFFECTS } from '../../data/effects';
import { effectPrefill, withDirection } from '../../lib/presets';
import type { EditFields } from './lab/EditPanel';
import CaptionPanel from './lab/CaptionPanel';
import RemixPanel from './lab/RemixPanel';
import FaceSwapPanel from './lab/FaceSwapPanel';
import ResyncPanel from './lab/ResyncPanel';
import ProductAvatarPanel from './lab/ProductAvatarPanel';
import type { ProductState, ResyncFields } from '../../lib/lips';
import { EMPTY_RESYNC, MAX_LIPS_SECONDS, emptyProduct, productPlan, resyncBlocked, resyncBody, resyncSettings, speechTakes, withPhoto } from '../../lib/lips';
import ClipToolsPanel from './lab/ClipToolsPanel';
import ImageToolsPanel from './lab/ImageToolsPanel';
import InfluencerPanel, { emptyCast } from './lab/InfluencerPanel';
import type { CastSheet, CastState } from './lab/InfluencerPanel';
import AudioPanel, { MIN_LINES, emptyAudio, spokenLines } from './lab/AudioPanel';
import type { AudioFields } from './lab/AudioPanel';
import Looks from './lab/Looks';
import type { LooksState } from './lab/Looks';
import { useElements } from './elements/useElements';
import Cast from './lab/Cast';
import type { ReferencesState } from './lab/Cast';
import Models from './lab/Models';
import type { AdviceState } from './lab/Models';
import Settings, { hasSettings, takesSeed } from './lab/Settings';
import RunBar from './lab/RunBar';
import type { LabSource, SourceRole } from '../../lib/labSource';
import { SOURCE_EVENT, readSource } from '../../lib/labSource';
import { Compare, History } from './lab/Results';
import type { CellActions, HistoryState, RunMeta } from './lab/Results';
import type { Attached, AudioTask, EditTask, LabSettings, Mode, Place } from './lab/shared';
import {
  DEFAULT_SETTINGS,
  FACESWAP_LIVE,
  MODELS_BY_ID,
  defaultModelFor,
  isHttpsUrl,
  isVideoUrl,
  kindOf,
  languageName,
  localKey,
  placeOf,
  prefersReducedMotion,
  wholeSeconds,
} from './lab/shared';

/** The first poll, and the one after any change. */
const POLL_BASE_MS = 4_000;
/** The slowest a quiet run is polled, and the slowest after repeated failures. */
const POLL_MAX_MS = 20_000;
const POLL_ERROR_MAX_MS = 60_000;
const HISTORY_PAGE_SIZE = 10;
const NOTICE_MS = 6_000;

/** What the screen says after a file was put in a tool. */
const SOURCE_NOTICE: Record<SourceRole, string> = {
  firstFrame: 'The file is the first frame of the next video.',
  reference: 'The file is attached as a reference.',
  photo: 'The file is the portrait. Press Run when the rest is set.',
  face: 'The file is the face. Add the clip, then press Run.',
  character: 'The file is the character. Add the clip, then press Run.',
  source: 'The file is the source. Press Run when the rest is set.',
  audio: 'The file is the recording. Add the portrait, then press Run.',
  voice: 'The file is the voice to clone. Write the text, then press Run.',
  product: 'The file is the product. Add the portrait, then press Run.',
};

/** A recording sent to Lip re-sync waits for a clip, not a portrait. */
const RESYNC_AUDIO_NOTICE = 'The file is the new audio. Add the clip, then press Run.';

const MODES: readonly { readonly id: Mode; readonly label: string }[] = [
  { id: 'image', label: 'Image' },
  { id: 'video', label: 'Video' },
  { id: 'audio', label: 'Audio' },
  { id: 'edit', label: 'Edit a clip' },
  { id: 'cliptools', label: 'Clip tools' },
  { id: 'imagetools', label: 'Image tools' },
  { id: 'influencer', label: 'Influencer' },
  { id: 'product', label: 'Product avatar' },
];

/** Models the Lab runs. Transcription models only run inside voice change and dubbing. */
const LAB_MODEL_COUNT = CATALOG.models.filter((model) => model.kind !== 'transcription').length;

/** Run kinds whose takes are never finished: Finish is for image and video takes. */
const NO_FINISH: ReadonlySet<RunKind> = new Set<RunKind>([
  'speech',
  'voice',
  'music',
  'dub',
  'lipsync',
  'caption',
  'remix',
  'faceswap',
  'trim',
  'reframe',
  'sound',
  'speed',
  'grade',
  'join',
  'cutout',
  'relight',
  'expand',
  'resync',
]);

/** The BPM range the API takes. */
const BPM_MIN = 40;
const BPM_MAX = 240;

/** A positive whole number typed into a field, or undefined when there is none yet. */
function typedSeconds(text: string): number | undefined {
  const value = Number.parseInt(text, 10);
  return Number.isFinite(value) && value > 0 ? value : undefined;
}

/** The mode and task that run a model of this catalog kind, for `?model=` links. */
function placeFor(model: CatalogModel): Place | null {
  return model.kind === 'transcription' ? null : placeOf(model.kind);
}

/** The upscale model, for Finish on a video take that was not a draft. */
const UPSCALE = CATALOG.models.find((model) => model.kind === 'upscale') ?? null;

/** The role a reference plays when the person has not named one. */
const KIND_ROLE: Record<Attached['kind'], string> = {
  character: '',
  location: 'set',
  prop: 'prop',
  product: 'product',
  outfit: 'outfit',
  voice: 'voice',
  style: 'style',
  image: '',
};

function initialSelection(): Record<RunKind, string[]> {
  return {
    video: defaultModelFor('video'),
    image: defaultModelFor('image'),
    edit: defaultModelFor('edit'),
    upscale: defaultModelFor('upscale'),
    avatar: defaultModelFor('avatar'),
    speech: defaultModelFor('speech'),
    voice: defaultModelFor('voice'),
    music: defaultModelFor('music'),
    dub: defaultModelFor('dub'),
    lipsync: defaultModelFor('lipsync'),
    caption: defaultModelFor('caption'),
    remix: defaultModelFor('remix'),
    faceswap: defaultModelFor('faceswap'),
    trim: [],
    reframe: [],
    sound: [],
    speed: [],
    grade: [],
    join: [],
    cutout: defaultModelFor('cutout'),
    relight: defaultModelFor('relight'),
    expand: defaultModelFor('expand'),
    resync: defaultModelFor('resync'),
  };
}

/** The line a run is remembered by when it has no prompt of its own. */
function runTitle(body: RunRequest): string {
  if (isClipTool(body.kind)) return clipToolTitle(body);
  if (isImageTool(body.kind)) return imageToolTitle(body);
  if (body.prompt) return body.prompt;
  if (body.turns) return body.turns.map((turn) => `${turn.speaker}: ${turn.text}`).join('\n');
  if (body.kind === 'dub') return `Language swap into ${(body.languages ?? []).map(languageName).join(', ')}`;
  if (body.kind === 'voice') return 'Voice change';
  if (body.kind === 'lipsync') return 'Lipsync';
  if (body.kind === 'caption') return body.lines ? 'Captions from edited lines' : 'Captions';
  if (body.kind === 'remix') return 'Motion transfer';
  if (body.kind === 'faceswap') return 'Face swap';
  if (body.kind === 'resync') return 'Lip re-sync';
  return '';
}

/** A fresh answer laid over what the screen already knew, so a sparse poll never blanks a cell. */
function mergeRun(previous: LabRun | undefined, fresh: LabRun): LabRun {
  if (!previous) return fresh;
  return {
    ...fresh,
    kind: fresh.kind ?? previous.kind,
    prompt: fresh.prompt ?? previous.prompt,
    aspectRatio: fresh.aspectRatio ?? previous.aspectRatio,
    seconds: fresh.seconds ?? previous.seconds,
    createdAt: fresh.createdAt ?? previous.createdAt,
    draft: fresh.draft || previous.draft,
    items: fresh.items.length > 0 ? fresh.items : previous.items,
  };
}

/** What changes when a run moves on: each item's status and how many files it has. */
function signature(run: LabRun | undefined): string {
  if (!run) return '';
  return `${run.status}|${run.items.map((item) => `${item.status}:${item.outputs.length}`).join(',')}`;
}

/** True when focus is in a text control, where moving it would take the caret away. */
function typing(): boolean {
  const focused = document.activeElement;
  return (
    focused instanceof HTMLElement &&
    (focused.tagName === 'INPUT' || focused.tagName === 'TEXTAREA' || focused.tagName === 'SELECT' || focused.isContentEditable)
  );
}

function notLive(error: unknown): boolean {
  return error instanceof ApiError && error.type === 'not_found';
}

export default function Lab() {
  // ── what to make ─────────────────────────────────────────────────────────
  const [mode, setMode] = useState<Mode>('video');
  const [task, setTask] = useState<EditTask>('restyle');
  const [audioTask, setAudioTask] = useState<AudioTask>('speech');
  const [clipTask, setClipTask] = useState<ClipToolKind>('trim');
  const [imageTask, setImageTask] = useState<ImageToolKind>('cutout');
  const kind = kindOf(mode, task, audioTask, clipTask, imageTask);
  const directorKind = mode === 'image' ? 'image' : 'video';

  // ── the Director ─────────────────────────────────────────────────────────
  const [video, setVideo] = useState<VideoFields>(emptyVideoFields);
  const [image, setImage] = useState<ImageFields>(emptyImageFields);
  const [idea, setIdea] = useState('');
  const [twist, setTwist] = useState<Twist | null>(null);
  const [composing, setComposing] = useState(false);
  const [composeError, setComposeError] = useState<string | null>(null);
  const [moves, setMoves] = useState<string[]>([]);
  const [style, setStyle] = useState<DirectorStyle>({});
  const [effectId, setEffectId] = useState<string | null>(null);
  const [edit, setEdit] = useState<EditFields>(EMPTY_EDIT);
  const [audio, setAudio] = useState<AudioFields>(emptyAudio);
  const [tools, setTools] = useState<ToolFields>(EMPTY_TOOLS);
  const [clip, setClip] = useState<ClipFields>(EMPTY_CLIP);
  const [picture, setPicture] = useState<ImageToolFields>(EMPTY_IMAGE_TOOL);
  const [cast, setCast] = useState<CastState>(emptyCast);
  const [resync, setResync] = useState<ResyncFields>(EMPTY_RESYNC);
  const [product, setProduct] = useState<ProductState>(emptyProduct);
  const [promptMode, setPromptMode] = useState<'director' | 'raw'>('director');
  const [raw, setRaw] = useState('');
  const [rawAppend, setRawAppend] = useState(true);
  const [recipeId, setRecipeId] = useState<string | null>(null);
  const [recipeValues, setRecipeValues] = useState<Record<string, string>>({});
  /** What a deep link opened, said once at the top of the screen. */
  const [banner, setBanner] = useState<{ title: string; body: string } | null>(null);

  // ── Looks ────────────────────────────────────────────────────────────────
  const [lookId, setLookId] = useState<string | null>(null);
  const [looks, setLooks] = useState<LooksState>({ kind: 'loading' });
  const [draftLook, setDraftLook] = useState<SavedLook | null>(null);
  const [readingLook, setReadingLook] = useState(false);
  const [readLookError, setReadLookError] = useState<string | null>(null);
  const [savingLook, setSavingLook] = useState(false);
  const [saveLookError, setSaveLookError] = useState<string | null>(null);

  // ── Cast & Sets ──────────────────────────────────────────────────────────
  const [references, setReferences] = useState<ReferencesState>({ kind: 'loading' });
  const [referencesNonce, setReferencesNonce] = useState(0);
  const [attached, setAttached] = useState<Attached[]>([]);
  const [frames, setFrames] = useState<{ first: string | null; last: string | null }>({ first: null, last: null });
  const [creatingRef, setCreatingRef] = useState(false);
  const [createRefError, setCreateRefError] = useState<string | null>(null);
  const [sheeting, setSheeting] = useState(false);
  const [sheetError, setSheetError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<
    { readonly kind: 'look'; readonly look: SavedLook } | { readonly kind: 'reference'; readonly reference: Reference } | null
  >(null);
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<unknown>(null);

  // ── models and settings ──────────────────────────────────────────────────
  const [selected, setSelected] = useState<Record<RunKind, string[]>>(initialSelection);
  const [settings, setSettings] = useState<LabSettings>(DEFAULT_SETTINGS);
  const [resolutionBy, setResolutionBy] = useState<Record<string, string>>({
    video: '720p',
    image: '1K',
    avatar: '720p',
    lipsync: '720p',
  });
  const [advice, setAdvice] = useState<AdviceState>({ kind: 'idle' });

  // ── runs ─────────────────────────────────────────────────────────────────
  const [runs, setRuns] = useState<Record<string, LabRun>>({});
  const [sessionOrder, setSessionOrder] = useState<string[]>([]);
  const meta = useRef<Record<string, RunMeta>>({});
  const [currentId, setCurrentId] = useState<string | null>(null);
  const [finishes, setFinishes] = useState<Record<string, string>>({});
  const [finishBusy, setFinishBusy] = useState<Record<string, boolean>>({});
  const [finishErrors, setFinishErrors] = useState<Record<string, string>>({});
  const [starting, setStarting] = useState(false);
  const [runError, setRunError] = useState<{ message: string; short: boolean } | null>(null);
  const lastAttempt = useRef<{ json: string; key: string | null } | null>(null);

  const [history, setHistory] = useState<HistoryState>({ kind: 'loading' });
  const [historyPage, setHistoryPage] = useState(1);
  const [historyNonce, setHistoryNonce] = useState(0);

  // ── the browser ──────────────────────────────────────────────────────────
  const [workspace, setWorkspace] = useState<{ id: string | null } | null>(null);
  // The workspace's elements, for `@` in the prompt. Cast & Sets reads the same list as references.
  const { elements } = useElements(workspace?.id ?? null);
  const [visible, setVisible] = useState(true);
  const [now, setNow] = useState(0);
  const [modKey, setModKey] = useState('Ctrl');
  const [notice, setNotice] = useState('');
  const pollDelay = useRef(POLL_BASE_MS);
  const [pollTick, setPollTick] = useState(0);
  const resultsHeading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    setWorkspace({ id: currentWorkspaceId() });
    setModKey(/Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent) ? '⌘' : 'Ctrl');
    setNow(Date.now());
    const onVisibility = () => {
      setVisible(!document.hidden);
      if (!document.hidden) pollDelay.current = POLL_BASE_MS;
    };
    document.addEventListener('visibilitychange', onVisibility);
    return () => document.removeEventListener('visibilitychange', onVisibility);
  }, []);

  useEffect(() => {
    if (notice === '') return;
    const timer = window.setTimeout(() => setNotice(''), NOTICE_MS);
    return () => window.clearTimeout(timer);
  }, [notice]);

  // ── reads ────────────────────────────────────────────────────────────────

  /** A run started or finished: the usage pill and banner read the month again. */
  const refreshUsage = useCallback(() => {
    window.dispatchEvent(new CustomEvent('lt:usage'));
  }, []);

  useEffect(() => {
    if (workspace === null) return;
    const controller = new AbortController();
    listLooks(workspace.id, controller.signal).then(
      (list) => setLooks({ kind: 'ready', looks: list }),
      (error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setLooks({
          kind: 'error',
          message: notLive(error) ? 'Saving looks is not live yet. The built-ins work.' : labErrorMessage(error),
        });
      },
    );
    return () => controller.abort();
  }, [workspace]);

  useEffect(() => {
    if (workspace === null) return;
    const controller = new AbortController();
    setReferences((previous) => (previous.kind === 'ready' ? previous : { kind: 'loading' }));
    listReferences(workspace.id, controller.signal).then(
      (list) => setReferences({ kind: 'ready', references: list }),
      (error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setReferences({
          kind: 'error',
          message: notLive(error)
            ? 'Saved references are not live yet. A take from Compare can still be attached.'
            : labErrorMessage(error),
          quiet: notLive(error),
        });
      },
    );
    return () => controller.abort();
  }, [workspace, referencesNonce]);

  useEffect(() => {
    if (workspace === null) return;
    const controller = new AbortController();
    setHistory((previous) => (previous.kind === 'ready' ? previous : { kind: 'loading' }));
    listRuns(historyPage, HISTORY_PAGE_SIZE, workspace.id, controller.signal).then(
      (page) => setHistory({ kind: 'ready', runs: page.runs, more: page.more }),
      (error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setHistory({ kind: 'error', error, message: labErrorMessage(error), notLive: notLive(error) });
      },
    );
    return () => controller.abort();
  }, [workspace, historyPage, historyNonce]);

  // ── derived ──────────────────────────────────────────────────────────────

  const savedLooks = looks.kind === 'ready' ? looks.looks : [];
  const look: (LookText & { name: string }) | null = useMemo(() => {
    if (lookId === null) return null;
    if (lookId === 'draft') return draftLook;
    if (lookId.startsWith('builtin:')) return LOOKS.find((entry) => `builtin:${entry.id}` === lookId) ?? null;
    return savedLooks.find((entry) => `saved:${entry.id}` === lookId) ?? null;
  }, [lookId, draftLook, savedLooks]);

  const moveTexts = useMemo(
    () => moves.map((id) => CAMERA_MOVES.find((move) => move.id === id)).filter((move) => move !== undefined),
    [moves],
  );
  /** The Look and the camera texts with the Director's style written after them. */
  const directed = useMemo(() => withDirection(look, moveTexts, style), [look, moveTexts, style]);

  const editSeconds = Number.parseInt(edit.seconds, 10);
  const usesTray = mode === 'image' || mode === 'video' || (mode === 'edit' && task === 'restyle');
  const trayCount = usesTray ? attached.length : 0;

  // Audio, dub and lip-sync: what the request will carry, read once for the price and the body.
  const cloneUrl = audio.cloneUrl.trim();
  const cloning = isHttpsUrl(cloneUrl);
  const lines = useMemo(() => spokenLines(audio.lines), [audio.lines]);
  // Turns belong to speech; a voice change keeps a voice per model whatever the speech task was set to.
  const dialogue = kind === 'speech' && audio.dialogue;
  const speechText = audio.text.trim();
  const instructions = audio.instructions.trim();
  const characters = speechCharacters(
    dialogue ? { turns: lines, instructions } : { prompt: speechText, instructions },
  );
  const dubModel = MODELS_BY_ID.get(selected.dub[0] ?? '') ?? null;
  const dubClone = edit.cloneVoice && dubModel?.voiceCloning === true;
  const dubVoice = !dubClone && dubModel?.voices?.includes(edit.dubVoice) ? edit.dubVoice : null;

  const prompt = useMemo(() => {
    if ((mode === 'image' || mode === 'video') && promptMode === 'raw') {
      return renderRaw(directorKind, raw, directed.look, directed.camera, rawAppend);
    }
    if (mode === 'image') return renderPrompt('image', image, directed.look);
    if (mode === 'video') {
      const cast = [
        ...attached.map((entry) => ({
          role: entry.role.trim() || KIND_ROLE[entry.kind],
          description: entry.description || entry.name,
          voice: entry.voice,
        })),
        ...video.cast,
      ];
      return renderPrompt('video', { ...video, cast }, directed.look, directed.camera);
    }
    if (mode === 'audio') return audioTask === 'speech' ? speechText : audioTask === 'music' ? audio.musicPrompt.trim() : '';
    if (task === 'restyle') return [edit.instruction.trim(), look?.prompt ?? ''].filter(Boolean).join(' ');
    if (task === 'avatar') return edit.script.trim();
    if (task === 'lipsync') return edit.direction.trim();
    if (task === 'dub') return '';
    return edit.instruction.trim();
  }, [
    mode,
    task,
    audioTask,
    promptMode,
    directorKind,
    raw,
    rawAppend,
    image,
    video,
    attached,
    look,
    directed,
    edit.instruction,
    edit.script,
    edit.direction,
    speechText,
    audio.musicPrompt,
  ]);

  const resolution = resolutionBy[kind] ?? '';
  const shownSettings: LabSettings = { ...settings, resolution };

  const runSettings: RunSettings = useMemo(() => {
    if (kind === 'video') {
      return {
        kind,
        seconds: settings.seconds,
        resolution: resolution || undefined,
        audio: settings.audio,
        aspectRatio: settings.aspectRatio,
        references: trayCount,
        firstFrame: frames.first !== null,
        lastFrame: frames.last !== null,
        draft: settings.draft,
      };
    }
    if (kind === 'image') {
      return {
        kind,
        resolution: resolution || undefined,
        quality: settings.quality,
        count: settings.count,
        aspectRatio: settings.aspectRatio,
        references: trayCount,
        draft: settings.draft,
      };
    }
    const stock = cloning || dialogue ? undefined : audio.voices;
    if (kind === 'speech') {
      return { kind, characters: characters > 0 ? characters : undefined, voices: stock, clone: cloning, turns: dialogue };
    }
    if (kind === 'voice') return { kind, seconds: typedSeconds(audio.sourceSeconds), voices: stock, clone: cloning };
    if (kind === 'music') return { kind, seconds: typedSeconds(audio.musicSeconds) };
    if (kind === 'lipsync') {
      return {
        kind,
        seconds: typedSeconds(edit.audioSeconds),
        resolution: resolution || undefined,
        aspectRatio: settings.aspectRatio,
      };
    }
    if (isClipTool(kind)) return { kind };
    if (isImageTool(kind)) return kind === 'expand' ? { kind, aspectRatio: picture.frame } : { kind };
    const seconds = Number.isFinite(editSeconds) && editSeconds > 0 ? editSeconds : undefined;
    if (isToolKind(kind)) return toolSettings(kind, tools, seconds, resolution || undefined);
    if (kind === 'resync') return resyncSettings(resync);
    if (kind === 'dub') {
      return {
        kind,
        seconds,
        languages: edit.languages,
        clone: dubClone,
        voices: dubModel && dubVoice !== null ? { [dubModel.id]: dubVoice } : undefined,
        resyncLips: edit.resyncLips && isVideoUrl(edit.sourceUrl),
      };
    }
    if (kind === 'upscale') return { kind, seconds, tier: settings.upscaleMode };
    if (kind === 'avatar') return { kind, seconds, resolution: resolution || undefined, aspectRatio: settings.aspectRatio };
    return { kind, seconds, references: trayCount };
  }, [
    kind,
    settings,
    resolution,
    trayCount,
    frames.first,
    frames.last,
    editSeconds,
    characters,
    cloning,
    dialogue,
    audio.voices,
    audio.sourceSeconds,
    audio.musicSeconds,
    edit.audioSeconds,
    edit.languages,
    edit.resyncLips,
    edit.sourceUrl,
    dubClone,
    dubModel,
    dubVoice,
    tools,
    resync,
    picture.frame,
  ]);

  const chosen = selected[kind].map((id) => MODELS_BY_ID.get(id)).filter((model) => model !== undefined);
  const runnable = chosen.filter((model) => eligible(model, runSettings) === null);
  const estimate = estimateRun(runnable, runSettings);
  const maxReferences = chosen.length === 0 ? null : Math.min(...chosen.map((model) => model.maxReferences));
  const seed = settings.seed.trim() === '' ? undefined : Number(settings.seed.trim());
  const seedBad = takesSeed(kind) && !seedOk(settings.seed);
  /** The product avatar's open step: what Run prices, checks and sends there. */
  const productRun = mode === 'product' ? productPlan(product, workspace?.id ?? null) : null;

  /** Why the audio or dub fields cannot run yet, or null. */
  function audioBlocked(): string | null {
    if (kind === 'speech') {
      if (dialogue && lines.length < MIN_LINES) return 'Write at least two lines.';
      if (!dialogue && speechText === '') return 'Write the text to speak.';
    }
    if (kind === 'voice') {
      if (!isHttpsUrl(audio.sourceUrl)) return 'Add the source recording or clip URL.';
      if (wholeSeconds(audio.sourceSeconds, MAX_SOURCE_SECONDS) === null) {
        return `Set the source length: 1 to ${MAX_SOURCE_SECONDS} seconds.`;
      }
    }
    if ((kind === 'speech' || kind === 'voice') && cloneUrl !== '' && !cloning) {
      return 'The recording to clone needs a full https:// link.';
    }
    if (kind === 'music') {
      if (prompt === '') return 'Describe the track.';
      const bpm = audio.bpm.trim() === '' ? null : Number(audio.bpm);
      if (bpm !== null && !(Number.isInteger(bpm) && bpm >= BPM_MIN && bpm <= BPM_MAX)) {
        return `Set the BPM from ${BPM_MIN} to ${BPM_MAX}, or leave it empty.`;
      }
      if (audio.musicSeconds.trim() !== '' && typedSeconds(audio.musicSeconds) === undefined) {
        return 'Set the length in whole seconds, or leave it empty.';
      }
    }
    return null;
  }

  const blocked: string | null = (() => {
    if (mode === 'influencer') return influencerBlocked(cast.fields);
    if (productRun) return productRun.blocked;
    if (isClipTool(kind)) {
      return clipToolBlocked(kind, clip, { url: edit.sourceUrl, seconds: Number.isFinite(editSeconds) ? editSeconds : null });
    }
    if (chosen.length === 0) return 'Pick a model.';
    if (runnable.length === 0) return 'No selected model can take these settings. The list says why.';
    if (mode === 'audio') {
      const why = audioBlocked();
      if (why !== null) return why;
    } else if (isImageTool(kind)) {
      return imageToolBlocked(kind, picture);
    } else if (mode === 'edit') {
      if (isToolKind(kind)) {
        return toolBlocked(kind, tools, { url: edit.sourceUrl, seconds: Number.isFinite(editSeconds) ? editSeconds : null });
      }
      if (kind === 'resync') {
        return resyncBlocked(resync, { url: edit.sourceUrl, seconds: Number.isFinite(editSeconds) ? editSeconds : null });
      }
      if (task === 'lipsync') {
        if (!isHttpsUrl(edit.photoUrl)) return 'Add the portrait URL.';
        if (!isHttpsUrl(edit.audioUrl)) return 'Add the recording URL.';
        if (wholeSeconds(edit.audioSeconds, MAX_LIPSYNC_SECONDS) === null) {
          return `Set the recording length: 1 to ${MAX_LIPSYNC_SECONDS} seconds.`;
        }
        return null;
      }
      if (task === 'dub') {
        if (!isHttpsUrl(edit.sourceUrl)) return 'Add the source clip or recording URL.';
        if (wholeSeconds(edit.seconds, MAX_SOURCE_SECONDS) === null) return `Set the source length: 1 to ${MAX_SOURCE_SECONDS} seconds.`;
        if (edit.languages.length === 0) return 'Pick a target language.';
        if (edit.resyncLips && isVideoUrl(edit.sourceUrl) && editSeconds > MAX_LIPS_SECONDS) {
          return `Re-sync lips takes a clip of ${MAX_LIPS_SECONDS} seconds at most.`;
        }
        return null;
      }
      if (task !== 'avatar' && !isHttpsUrl(edit.sourceUrl)) return 'Add the source clip URL.';
      if (task === 'avatar' && !isHttpsUrl(edit.photoUrl)) return 'Add the portrait URL.';
      if (task === 'avatar' && prompt === '') return 'Write the script.';
      if (task === 'restyle' && prompt === '') return 'Say what to change.';
      if (!Number.isFinite(editSeconds) || editSeconds <= 0) return 'Set the clip length in seconds.';
    } else if (prompt === '') {
      return 'Write the shot in the Director first.';
    }
    if (seedBad) return 'The seed must be a whole number from 0 to 2147483647.';
    return null;
  })();

  // ── the request ──────────────────────────────────────────────────────────

  /**
   * One `tier` for the whole run: none under Draft (each model takes its own draft tier), else the
   * one every model lands on, else the asked quality or resolution.
   */
  function runTier(models: readonly string[]): string | undefined {
    if ((kind === 'image' || kind === 'video') && settings.draft) return undefined;
    const tiers = new Set(
      models.map((id) => MODELS_BY_ID.get(id)).filter((model) => model !== undefined).map((model) => tierFor(model, runSettings)),
    );
    if (tiers.size === 1) return [...tiers][0];
    if (kind === 'image' && runnable.every((model) => model.price.tierParam === 'quality')) return settings.quality;
    return resolution || undefined;
  }

  /** The stock voice of each model that lists any, for speech and voice change. None when cloning. */
  function stockVoices(models: readonly string[]): Pick<RunRequest, 'voices'> {
    if (cloning || dialogue) return {};
    const voices: Record<string, string> = {};
    for (const id of models) {
      const model = MODELS_BY_ID.get(id);
      const voice = model ? voiceFor(model, { voices: audio.voices }) : null;
      if (voice !== null) voices[id] = voice;
    }
    return Object.keys(voices).length > 0 ? { voices } : {};
  }

  /** The source of a voice change or dub: a clip by its extension, else a recording. */
  function source(url: string): Pick<RunRequest, 'sourceAudioUrl' | 'sourceVideoUrl'> {
    const trimmed = url.trim();
    return isVideoUrl(trimmed) ? { sourceVideoUrl: trimmed } : { sourceAudioUrl: trimmed };
  }

  /**
   * The body of `POST /lab/runs`: exactly the fields this kind uses, because the API refuses the
   * rest with a 400.
   */
  function buildBody(models: string[], seedOverride?: number): RunRequest {
    const chosenSeed = seedOverride ?? seed;
    const owner = workspace?.id ? { workspaceId: workspace.id } : {};
    const seeded = takesSeed(kind) && chosenSeed !== undefined ? { seed: chosenSeed } : {};

    if (isClipTool(kind)) {
      return clipToolBody(kind, clip, { url: edit.sourceUrl, seconds: editSeconds }, workspace?.id ?? null);
    }
    if (isImageTool(kind)) return imageToolBody(kind, picture, models, workspace?.id ?? null);
    if (kind === 'speech') {
      return {
        kind,
        models,
        ...(dialogue ? { turns: lines } : { prompt: speechText }),
        ...(instructions !== '' ? { instructions } : {}),
        ...(cloning ? { voiceUrl: cloneUrl } : stockVoices(models)),
        ...owner,
      };
    }
    if (kind === 'voice') {
      return {
        kind,
        models,
        ...source(audio.sourceUrl),
        seconds: Number(audio.sourceSeconds),
        ...(instructions !== '' ? { instructions } : {}),
        ...(cloning ? { voiceUrl: cloneUrl } : stockVoices(models)),
        ...owner,
      };
    }
    if (kind === 'music') {
      const style = audio.style.trim();
      const key = audio.key.trim();
      return {
        kind,
        models,
        prompt,
        ...(style !== '' ? { style } : {}),
        ...(audio.bpm.trim() !== '' ? { bpm: Number(audio.bpm) } : {}),
        ...(key !== '' ? { key } : {}),
        ...(audio.musicSeconds.trim() !== '' ? { seconds: Number(audio.musicSeconds) } : {}),
        ...seeded,
        ...owner,
      };
    }
    if (kind === 'dub') {
      const sent = source(edit.sourceUrl);
      return {
        kind,
        models,
        ...sent,
        seconds: editSeconds,
        languages: edit.languages,
        ...(dubModel?.voiceCloning ? { cloneVoice: dubClone } : {}),
        ...(dubVoice !== null ? { voice: dubVoice } : {}),
        ...(sent.sourceVideoUrl !== undefined && edit.subtitles ? { subtitles: true } : {}),
        ...(sent.sourceVideoUrl !== undefined && edit.resyncLips ? { resyncLips: true } : {}),
        ...owner,
      };
    }
    if (kind === 'lipsync') {
      const tier = runTier(models);
      return {
        kind,
        models,
        ...(prompt !== '' ? { prompt } : {}),
        firstFrame: edit.photoUrl.trim(),
        audioUrl: edit.audioUrl.trim(),
        seconds: Number(edit.audioSeconds),
        aspectRatio: settings.aspectRatio,
        ...(tier ? { tier } : {}),
        ...owner,
      };
    }

    if (isToolKind(kind)) {
      return toolBody(kind, tools, { url: edit.sourceUrl, seconds: editSeconds }, models, {
        tier: kind === 'caption' ? undefined : runTier(models),
        workspaceId: workspace?.id ?? null,
      });
    }
    if (kind === 'resync') {
      return resyncBody(resync, { url: edit.sourceUrl, seconds: editSeconds }, models, {
        tier: runTier(models),
        workspaceId: workspace?.id ?? null,
      });
    }

    const base: RunRequest = { kind, prompt, models, ...seeded, ...owner };
    const urls = attached.map((entry) => entry.url);
    const tier = runTier(models);
    if (kind === 'video') {
      return {
        ...base,
        draft: settings.draft,
        seconds: settings.seconds,
        aspectRatio: settings.aspectRatio,
        audio: settings.audio,
        ...(tier ? { tier } : {}),
        ...(urls.length > 0 ? { references: urls } : {}),
        ...(frames.first ? { firstFrame: frames.first } : {}),
        ...(frames.last ? { lastFrame: frames.last } : {}),
      };
    }
    if (kind === 'image') {
      return {
        ...base,
        draft: settings.draft,
        aspectRatio: settings.aspectRatio,
        count: settings.count,
        ...(tier ? { tier } : {}),
        ...(urls.length > 0 ? { references: urls } : {}),
      };
    }
    if (kind === 'upscale') {
      return {
        ...base,
        prompt: prompt || 'Upscale the clip.',
        seconds: editSeconds,
        tier: settings.upscaleMode,
        sourceVideoUrl: edit.sourceUrl.trim(),
      };
    }
    if (kind === 'avatar') {
      return {
        ...base,
        seconds: editSeconds,
        aspectRatio: settings.aspectRatio,
        ...(tier ? { tier } : {}),
        references: [edit.photoUrl.trim()],
      };
    }
    return {
      ...base,
      seconds: editSeconds,
      sourceVideoUrl: edit.sourceUrl.trim(),
      ...(urls.length > 0 ? { references: urls } : {}),
    };
  }

  /** Adds a run the API accepted to the session, with what the screen knows about it. */
  function record(run: LabRun, local: RunMeta, request: Pick<RunRequest, 'models' | 'languages'> | null, show: boolean) {
    const placeholder = (model: string, index: number, language?: string): LabItem => ({
      id: `${run.id}-${index}`,
      model,
      tier: null,
      status: 'queued',
      lane: null,
      providerUsd: null,
      seed: null,
      error: null,
      outputs: [],
      params: language ? { language } : {},
      transcript: null,
      liked: false,
      downloadedAt: null,
      startedAt: null,
      finishedAt: null,
    });
    // A dub makes one item per language, in the order they were sent.
    const dubbed = request?.languages && request.models?.[0] ? request.languages : null;
    const items: LabItem[] =
      run.items.length > 0
        ? run.items
        : dubbed
          ? dubbed.map((language, index) => placeholder(request?.models?.[0] ?? '', index, language))
          : (request?.models ?? []).map((model, index) => placeholder(model, index));
    const filled: LabRun = {
      ...run,
      items,
      kind: run.kind ?? (local.kind as LabRun['kind']),
      prompt: run.prompt ?? local.prompt,
      aspectRatio: run.aspectRatio ?? local.aspectRatio,
      createdAt: run.createdAt ?? new Date(local.startedAt).toISOString(),
      draft: run.draft || local.body?.draft === true,
    };
    meta.current[run.id] = local;
    pollDelay.current = POLL_BASE_MS;
    setRuns((previous) => ({ ...previous, [run.id]: filled }));
    if (local.purpose !== 'finish') setSessionOrder((previous) => [run.id, ...previous.filter((id) => id !== run.id)]);
    if (show) {
      setCurrentId(run.id);
      window.requestAnimationFrame(() => {
        const heading = resultsHeading.current;
        if (!heading) return;
        heading.scrollIntoView({ behavior: prefersReducedMotion() ? 'auto' : 'smooth', block: 'start' });
        if (!typing()) heading.focus({ preventScroll: true });
      });
    }
  }

  /**
   * Starts a run. Resolves to the error shown, or null once the API accepted it. `show` brings the
   * run into Compare; `onStarted` hears the accepted run.
   */
  async function send(
    body: RunRequest,
    quotes: Record<string, number>,
    priced: RunSettings,
    options: { show?: boolean; onStarted?: (run: LabRun) => void } = {},
  ): Promise<string | null> {
    // The same body after a failure reuses its key, so a retry after a timeout cannot run twice.
    const json = JSON.stringify(body);
    const key = lastAttempt.current?.json === json ? lastAttempt.current.key : newIdempotencyKey();
    lastAttempt.current = { json, key };
    setStarting(true);
    setRunError(null);
    try {
      const run = await startRun(body, key ?? undefined);
      lastAttempt.current = null;
      record(
        run,
        {
          kind: body.kind,
          prompt: runTitle(body),
          aspectRatio: body.aspectRatio ?? null,
          startedAt: Date.now(),
          quotes,
          purpose: 'run',
          settings: priced,
          body,
        },
        body,
        options.show ?? true,
      );
      options.onStarted?.(run);
      refreshUsage();
      return null;
    } catch (error) {
      const message = labErrorMessage(error, 'run');
      setRunError({ message, short: error instanceof ApiError && error.type === 'usage_limit_reached' });
      return message;
    } finally {
      setStarting(false);
    }
  }

  function runNow() {
    if (starting) return;
    if (blocked !== null) {
      setRunError({ message: blocked, short: false });
      return;
    }
    if (mode === 'influencer') {
      void renderCast();
      return;
    }
    if (productRun?.body) {
      const { body, step } = productRun;
      // A photo lands in the panel to approve; the talking clip opens in Compare.
      void send(body, Object.fromEntries(productRun.estimate.items.map((item) => [item.model, item.usd])), productRun.settings, {
        show: step === 'talk',
        onStarted: step === 'photo' ? (run) => setProduct((previous) => withPhoto(previous, run.id)) : undefined,
      });
      return;
    }
    const models = runnable.map((model) => model.id);
    const quotes = Object.fromEntries(estimate.items.map((item) => [item.model, item.usd]));
    void send(buildBody(models), quotes, runSettings);
  }

  const runRef = useRef(runNow);
  runRef.current = runNow;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Enter' || !(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey) return;
      if (document.querySelector('dialog[open]')) return;
      event.preventDefault();
      runRef.current();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  // ── polling ──────────────────────────────────────────────────────────────

  const activeIds = Object.values(runs)
    .filter((run) => isActive(run.status))
    .map((run) => run.id)
    .sort();
  const activeKey = activeIds.join(',');
  const runsRef = useRef(runs);
  runsRef.current = runs;

  useEffect(() => {
    if (activeKey === '' || !visible) return;
    const ids = activeKey.split(',');
    const controller = new AbortController();
    const timer = window.setTimeout(async () => {
      try {
        const fresh = await Promise.all(ids.map((id) => getRun(id, controller.signal)));
        const before = runsRef.current;
        const changed = fresh.some((run) => signature(run) !== signature(before[run.id]));
        const settled = fresh.filter((run) => !isActive(run.status) && before[run.id] && isActive(before[run.id].status));
        pollDelay.current = changed ? POLL_BASE_MS : Math.min(pollDelay.current * 1.25, POLL_MAX_MS);
        setRuns((previous) => {
          const next = { ...previous };
          for (const run of fresh) next[run.id] = mergeRun(previous[run.id], run);
          return next;
        });
        if (settled.length > 0) {
          refreshUsage();
          if (settled.some((run) => meta.current[run.id]?.purpose === 'sheet')) setReferencesNonce((n) => n + 1);
          if (historyPage === 1) setHistoryNonce((n) => n + 1);
        }
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        pollDelay.current = Math.min(pollDelay.current * 2, POLL_ERROR_MAX_MS);
      }
      setPollTick((n) => n + 1);
    }, pollDelay.current);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [activeKey, visible, pollTick, refreshUsage, historyPage]);

  const anyRunning = Object.values(runs).some((run) => run.items.some((item) => item.status === 'running'));
  useEffect(() => {
    if (!anyRunning || !visible) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1_000);
    return () => window.clearInterval(timer);
  }, [anyRunning, visible]);

  // ── the Brief ────────────────────────────────────────────────────────────

  /** Brings the Director and the model picker into view after a card is loaded. */
  function showWork() {
    window.requestAnimationFrame(() => {
      document
        .querySelector('.lt-lab-work')
        ?.scrollIntoView({ behavior: prefersReducedMotion() ? 'auto' : 'smooth', block: 'start' });
    });
  }

  /** A Brief card's Edit: the card in the Director and the model picker, to change before Run. */
  function editBriefCard(action: BriefRunAction | BriefRecipeAction) {
    if (action.type === 'run') {
      setRecipeId(null);
      applyPrefill(briefPrefill(action));
      setNotice(`“${action.title}” is in the Lab. Change it, then press Run.`);
    } else {
      const recipe = RECIPES.find((entry) => entry.id === action.id);
      if (!recipe) return;
      chooseRecipe(recipe, action.slots);
      setSettings((previous) => ({ ...previous, draft: action.draft }));
    }
    showWork();
  }

  /** The price per model for these settings, as the run bar priced them. */
  function quotesFor(models: readonly string[], priced: RunSettings): Record<string, number> {
    const known = models.map((id) => MODELS_BY_ID.get(id)).filter((model) => model !== undefined);
    return Object.fromEntries(estimateRun(known, priced).items.map((item) => [item.model, item.usd]));
  }

  /**
   * A Brief card's Run, on the same paths as the Run bar and Finish, so it is held and billed the
   * same way. Resolves to the error to show on the card, or null once the work started.
   */
  async function runBriefCard(action: BriefAction): Promise<string | null> {
    const workspaceId = workspace?.id ?? null;
    if (action.type === 'finish') {
      try {
        const finished = await finishItem(
          action.itemId,
          action.upscale ? { upscale: true } : action.tier ? { tier: action.tier } : {},
          newIdempotencyKey() ?? undefined,
        );
        record(
          finished,
          {
            kind: finished.kind ?? (action.upscale ? 'upscale' : 'video'),
            prompt: finished.prompt ?? '',
            aspectRatio: finished.aspectRatio ?? null,
            startedAt: Date.now(),
            quotes: { [action.model]: action.estimateUsd },
            purpose: 'finish',
            settings: null,
            body: null,
          },
          { models: [action.model] },
          true,
        );
        setFinishes((previous) => ({ ...previous, [action.itemId]: finished.id }));
        refreshUsage();
        return null;
      } catch (error) {
        return labErrorMessage(error, 'run');
      }
    }
    if (action.type === 'run') {
      const priced = briefSettings(action);
      return send(briefRunBody(action, workspaceId), quotesFor(action.models, priced), priced);
    }
    const recipe = RECIPES.find((entry) => entry.id === action.id);
    if (!recipe) return 'That recipe is no longer in the Lab.';
    const body = recipeRunBody(recipe, action.slots, action.draft, workspaceId);
    if (body === null) {
      editBriefCard(action);
      return 'A presenter needs a portrait. The recipe is in the Lab: add the portrait, then press Run.';
    }
    const priced: RunSettings = {
      kind: body.kind,
      ...(body.seconds !== undefined ? { seconds: body.seconds } : {}),
      ...(body.aspectRatio !== undefined ? { aspectRatio: body.aspectRatio } : {}),
      ...(body.audio !== undefined ? { audio: body.audio } : {}),
      ...(body.tier !== undefined ? { resolution: body.tier } : {}),
      draft: action.draft,
    };
    return send(body, quotesFor(body.models ?? [], priced), priced);
  }

  // ── recipes and deep links ───────────────────────────────────────────────

  /** Sets everything a recipe or a showcase remake names, and leaves the rest as it was. */
  function applyPrefill(prefill: Prefill) {
    const sound = prefill.kind === 'speech' || prefill.kind === 'voice' || prefill.kind === 'music';
    const nextMode: Mode =
      prefill.kind === 'image' ? 'image' : prefill.kind === 'video' ? 'video' : sound ? 'audio' : 'edit';
    setMode(nextMode);
    if (prefill.kind === 'speech' || prefill.kind === 'voice' || prefill.kind === 'music') setAudioTask(prefill.kind);
    else if (nextMode === 'edit') setTask(prefill.kind === 'edit' ? 'restyle' : (prefill.kind as EditTask));
    if (prefill.video) setVideo(prefill.video);
    if (prefill.image) setImage(prefill.image);
    if (prefill.raw !== null) {
      setRaw(prefill.raw);
      setRawAppend(prefill.rawAppend);
      setPromptMode('raw');
    } else if (prefill.video || prefill.image) {
      setPromptMode('director');
    }
    if (prefill.script !== null || prefill.instruction !== null || prefill.sourceUrl !== null) {
      const script = prefill.script;
      setEdit((previous) => ({
        ...previous,
        ...(script !== null ? { script, seconds: String(speechSeconds(script) ?? previous.seconds) } : {}),
        ...(prefill.instruction !== null ? { instruction: prefill.instruction } : {}),
        ...(prefill.sourceUrl !== null ? { sourceUrl: prefill.sourceUrl } : {}),
        ...(script === null && prefill.seconds !== null ? { seconds: String(prefill.seconds) } : {}),
      }));
    }
    if (prefill.models.length > 0) setSelected((previous) => ({ ...previous, [prefill.kind]: prefill.models }));
    setLookId(prefill.look !== null && LOOKS.some((entry) => entry.id === prefill.look) ? `builtin:${prefill.look}` : null);
    setMoves(prefill.moves.filter((id) => CAMERA_MOVES.some((move) => move.id === id)));
    setSettings((previous) => ({
      ...previous,
      ...(prefill.kind === 'video' && prefill.seconds !== null ? { seconds: prefill.seconds } : {}),
      ...(prefill.aspectRatio !== null ? { aspectRatio: prefill.aspectRatio } : {}),
      ...(prefill.audio !== null ? { audio: prefill.audio } : {}),
      draft: prefill.draft,
    }));
    const tier = prefill.resolution;
    if (tier !== null) setResolutionBy((previous) => ({ ...previous, [prefill.kind]: tier }));
    setTwist(null);
    setAdvice({ kind: 'idle' });
    setRunError(null);
  }

  function chooseEffect(effect: (typeof EFFECTS)[number]) {
    setEffectId(effect.id);
    applyPrefill(effectPrefill(effect));
    setNotice(`${effect.name} filled the Lab. Attach your picture, then Run.`);
  }

  function chooseRecipe(recipe: Recipe, values: Record<string, string> = recipeValues) {
    const kept = Object.fromEntries(recipe.slots.map((slot) => [slot.key, values[slot.key] ?? '']));
    setRecipeId(recipe.id);
    setRecipeValues(kept);
    applyPrefill(applyRecipe(recipe, kept));
    setNotice(`${recipe.name} filled the Lab.`);
  }

  // `?brief=<text>` puts a request in the Brief's box. Read once; the Lab renders only in the browser.
  const [briefSeed] = useState<string | null>(() =>
    typeof window === 'undefined' ? null : labLink(window.location.search).brief,
  );

  /** Show a mode, and its task within the mode. */
  function openPlace(place: Place) {
    setMode(place.mode);
    if (place.task) setTask(place.task);
    if (place.audio) setAudioTask(place.audio);
    if (place.clip) setClipTask(place.clip);
    if (place.picture) setImageTask(place.picture);
  }

  /**
   * A "Use in" pick or a `?mode=&as=&src=` link: the tool open with the file in the field it
   * names. Runs nothing.
   */
  function applySource(source: LabSource) {
    openPlace(placeOf(source.mode));
    const seconds = source.seconds === null ? null : String(source.seconds);
    const { src } = source;
    switch (source.as) {
      case 'firstFrame':
        setFrames((previous) => ({ ...previous, first: src }));
        break;
      case 'reference':
        setAttached((previous) => [
          ...previous,
          { key: localKey('take'), refId: null, kind: 'image', name: 'Take', description: '', url: src, role: '', voice: '' },
        ]);
        break;
      case 'photo':
        if (source.mode === 'influencer') setCast((previous) => ({ ...previous, fields: { ...previous.fields, photo: src } }));
        else if (source.mode === 'product') {
          setProduct((previous) => ({ ...previous, step: 'photo', fields: { ...previous.fields, portrait: src } }));
        } else setEdit((previous) => ({ ...previous, photoUrl: src }));
        break;
      case 'product':
        setProduct((previous) => ({ ...previous, step: 'photo', fields: { ...previous.fields, product: src } }));
        break;
      case 'face':
        setTools((previous) => ({ ...previous, face: src }));
        break;
      case 'character':
        setTools((previous) => ({ ...previous, remix: 'motion', character: src }));
        break;
      case 'source':
        if (source.mode === 'voice') setAudio((previous) => ({ ...previous, sourceUrl: src, sourceSeconds: seconds ?? previous.sourceSeconds }));
        else if (isImageTool(source.mode)) setPicture((previous) => ({ ...previous, picture: src }));
        else if (source.mode === 'join') {
          setClip((previous) => ({
            ...previous,
            clips: [{ url: src, seconds: seconds ?? '' }, ...previous.clips.slice(1)],
          }));
        } else setEdit((previous) => ({ ...previous, sourceUrl: src, seconds: seconds ?? previous.seconds }));
        break;
      case 'audio':
        if (source.mode === 'resync') {
          setResync((previous) => ({
            ...previous,
            audio: { ...previous.audio, source: 'file', url: src, seconds: seconds ?? previous.audio.seconds },
          }));
        } else setEdit((previous) => ({ ...previous, audioUrl: src, audioSeconds: seconds ?? previous.audioSeconds }));
        break;
      case 'voice':
        setAudio((previous) => ({ ...previous, cloneUrl: src }));
        break;
    }
    setRunError(null);
    setNotice(source.mode === 'resync' && source.as === 'audio' ? RESYNC_AUDIO_NOTICE : SOURCE_NOTICE[source.as]);
    showWork();
  }

  /** A `?model=<id>` link from a model page: that model picked, in its mode, with its prompt. */
  function openModel(model: CatalogModel, text: string | null) {
    const place = placeFor(model);
    if (place === null) return;
    openPlace(place);
    const runKind = kindOf(place.mode, place.task ?? 'restyle', place.audio ?? 'speech');
    setSelected((previous) => ({ ...previous, [runKind]: [model.id] }));
    if (text !== null) {
      if (place.mode === 'image' || place.mode === 'video') {
        setRaw(text);
        setRawAppend(false);
        setPromptMode('raw');
      } else if (model.kind === 'speech') {
        setAudio((previous) => ({ ...previous, text, dialogue: false }));
      } else if (model.kind === 'music') {
        setAudio((previous) => ({ ...previous, musicPrompt: text }));
      } else if (model.kind === 'avatar') {
        setEdit((previous) => ({ ...previous, script: text, seconds: String(speechSeconds(text) ?? previous.seconds) }));
      } else {
        setEdit((previous) => ({ ...previous, instruction: text }));
      }
    }
    setNotice(`${model.name} is picked.`);
  }

  // A deep link: `?recipe=<id>` with slot values, `?from=<showcase slug>`, `?model=<id>` with an
  // optional `&prompt=`, `?mode=<run kind>` for a tool, or a tool with `&as=&src=` to fill in.
  // Read once, on mount.
  useEffect(() => {
    const link = labLink(window.location.search);
    const source = readSource(window.location.search);
    if (source !== null) {
      applySource(source);
      return;
    }
    if (link.mode !== null) openPlace(placeOf(link.mode));
    if (link.moves.length > 0) setMoves(link.moves.filter((id) => CAMERA_MOVES.some((move) => move.id === id)));
    const linkedEffect = link.effect !== null ? EFFECTS.find((entry) => entry.id === link.effect) : undefined;
    if (linkedEffect) {
      chooseEffect(linkedEffect);
      return;
    }
    if (link.mode === 'faceswap' && !FACESWAP_LIVE) {
      setBanner({ title: 'Face swap is not available.', body: 'No model in the catalog swaps faces right now.' });
    }
    if (link.from !== null) {
      const clip = SHOWCASE.find((entry) => entry.slug === link.from);
      if (!clip) {
        setBanner({ title: 'That clip is not in the showcase.', body: 'The Lab opened with its usual settings.' });
        return;
      }
      applyPrefill(fromShowcase(clip, SHOWCASE));
      const model = MODELS_BY_ID.get(clip.model)?.name ?? clip.model;
      setBanner({
        title: `Remaking “${clip.title}”.`,
        body: `${
          clip.source
            ? 'The instruction, model and source clip are the ones it used.'
            : 'The prompt, model, tier, length, Look and moves are the ones it used.'
        } It ran on ${model} for ${formatUsd(clip.usd)}. Change anything, then Run.`,
      });
      return;
    }
    if (link.recipe !== null) {
      const recipe = RECIPES.find((entry) => entry.id === link.recipe);
      if (!recipe) {
        setBanner({ title: 'That recipe does not exist.', body: 'Pick one from Recipes at the top of the Director.' });
        return;
      }
      chooseRecipe(recipe, link.values);
      return;
    }
    const picked = link.values.model ? MODELS_BY_ID.get(link.values.model) : undefined;
    if (picked) openModel(picked, link.values.prompt ?? null);
    // Once, with the values the address bar had when the screen opened.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A history card's "Use in", from the guide above the Lab.
  useEffect(() => {
    const onSource = (event: Event) => {
      const { detail } = event as CustomEvent<LabSource | undefined>;
      if (detail) applySource(detail);
    };
    document.addEventListener(SOURCE_EVENT, onSource);
    return () => document.removeEventListener(SOURCE_EVENT, onSource);
    // The handler only calls state setters, which never change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // ── Director actions ─────────────────────────────────────────────────────

  async function runCompose(text: string) {
    const trimmed = text.trim();
    if (trimmed === '') {
      setComposeError('Write the idea in one line first.');
      return;
    }
    setComposing(true);
    setComposeError(null);
    try {
      const result = await compose({ idea: trimmed, ...composeContext(directorKind, settings.seconds) });
      applyComposed(result, directorKind);
    } catch (error) {
      setComposeError(notLive(error) ? 'Write it for me is not live yet. The fields work by hand.' : labErrorMessage(error));
    } finally {
      setComposing(false);
    }
  }

  /** What compose is told besides the idea: the form, the chosen Look and moves, and the cast. */
  function composeContext(form: DirectorKind, seconds: number | undefined) {
    return {
      kind: form,
      ...(directed.look ? { look: directed.look.prompt } : {}),
      ...(directed.camera.length > 0 && form === 'video' ? { moves: directed.camera.map((move) => move.prompt) } : {}),
      ...(attached.length > 0
        ? { cast: attached.map((entry, index) => ({ label: castLabel(index), description: entry.description || entry.name })) }
        : {}),
      ...(form === 'video' && seconds !== undefined ? { seconds } : {}),
      ...(workspace?.id ? { workspaceId: workspace.id } : {}),
    };
  }

  /** Fields compose wrote, in the Director: the attached cast keeps its place and gains a role. */
  function applyComposed(result: Composed, form: DirectorKind) {
    if (form === 'video') {
      const labels = attached.map((_, index) => castLabel(index));
      setAttached((previous) =>
        previous.map((entry, index) => {
          const match = result.cast.find((member) => member.label === castLabel(index));
          return match ? { ...entry, role: match.role || entry.role, voice: match.voice || entry.voice } : entry;
        }),
      );
      setVideo({
        ...result.video,
        cast: result.cast
          .filter((member) => member.label === null || !labels.includes(member.label))
          .map((member) => ({ role: member.role, description: member.description, voice: member.voice })),
      });
    } else {
      setImage(result.image);
    }
    if (promptMode === 'raw') {
      setRaw(result.prompt ?? (form === 'video' ? renderPrompt('video', result.video) : renderPrompt('image', result.image)));
    }
    setTwist(result.twist);
  }

  function raise() {
    if (!twist?.raise || composing) return;
    const raised = `${idea.trim()} ${twist.raise}`.trim();
    setIdea(raised);
    void runCompose(raised);
  }

  async function ask(budgetUsd: number | null) {
    setAdvice({ kind: 'asking' });
    try {
      const result = await advise({
        prompt: prompt || idea,
        kind: directorKind,
        ...(directorKind === 'video' ? { seconds: settings.seconds } : {}),
        ...(resolution ? { tier: resolution } : {}),
        references: trayCount,
        ...(budgetUsd !== null ? { budgetUsd } : {}),
      });
      setAdvice({ kind: 'ready', advice: result });
    } catch (error) {
      setAdvice({
        kind: 'error',
        message: notLive(error)
          ? 'The Advisor is not live yet. Pick from the list: every price there is live.'
          : labErrorMessage(error),
      });
    }
  }

  // ── Looks actions ────────────────────────────────────────────────────────

  async function readLook(imageUrl: string) {
    setReadingLook(true);
    setReadLookError(null);
    try {
      const result = await lookFromImage(imageUrl);
      if (result.id !== '') {
        setLooks((previous) =>
          previous.kind === 'ready' ? { kind: 'ready', looks: [...previous.looks, result] } : { kind: 'ready', looks: [result] },
        );
        setLookId(`saved:${result.id}`);
      } else {
        setDraftLook(result);
        setLookId('draft');
      }
    } catch (error) {
      setReadLookError(notLive(error) ? 'Reading an image is not live yet. The built-in looks work.' : labErrorMessage(error));
    } finally {
      setReadingLook(false);
    }
  }

  async function saveDraftLook() {
    if (!draftLook) return;
    setSavingLook(true);
    setSaveLookError(null);
    try {
      const saved = await saveLook(
        { name: draftLook.name, summary: draftLook.summary, prompt: draftLook.prompt, palette: draftLook.palette },
        workspace?.id ?? null,
      );
      setLooks((previous) =>
        previous.kind === 'ready' ? { kind: 'ready', looks: [...previous.looks, saved] } : { kind: 'ready', looks: [saved] },
      );
      setDraftLook(null);
      setLookId(`saved:${saved.id}`);
    } catch (error) {
      setSaveLookError(labErrorMessage(error));
    } finally {
      setSavingLook(false);
    }
  }

  // ── Cast & Sets actions ──────────────────────────────────────────────────

  function attach(reference: Reference) {
    const url = reference.kind === 'voice' ? reference.audioUrl : reference.imageUrl;
    if (!url) return;
    setAttached((previous) => [
      ...previous,
      {
        key: localKey('ref'),
        refId: reference.id,
        kind: reference.kind,
        name: reference.label,
        description: reference.description,
        url,
        role: reference.kind === 'character' ? reference.label : '',
        voice: '',
      },
    ]);
  }

  async function createReference(body: NewReference): Promise<Reference | null> {
    setCreatingRef(true);
    setCreateRefError(null);
    try {
      const saved = await saveReference(body, workspace?.id ?? null);
      setReferences((previous) =>
        previous.kind === 'ready'
          ? { kind: 'ready', references: [saved, ...previous.references] }
          : { kind: 'ready', references: [saved] },
      );
      setNotice(`${saved.label} is saved in Cast & Sets.`);
      return saved;
    } catch (error) {
      setCreateRefError(notLive(error) ? 'Saving references is not live yet.' : labErrorMessage(error));
      return null;
    } finally {
      setCreatingRef(false);
    }
  }

  // ── the influencer builder ───────────────────────────────────────────────

  /** Makes the character the builder describes, then starts one sheet run per sheet in the batch. */
  async function renderCast() {
    const fields = cast.fields;
    const request = influencerSheet(fields, workspace?.id ?? null);
    const model = MODELS_BY_ID.get(fields.model);
    const priced: RunSettings = { kind: 'image', count: 1 };
    const quotes = model ? { [model.id]: estimateRun([model], priced).usd } : {};
    const started: CastSheet[] = [];
    setStarting(true);
    setRunError(null);
    try {
      const made = await makeSheets(request, sheetCount(fields));
      addReference(made.element);
      for (const run of made.runs) {
        record(
          run,
          {
            kind: 'image',
            prompt: request.description,
            aspectRatio: '16:9',
            startedAt: Date.now(),
            quotes,
            purpose: 'sheet',
            settings: priced,
            body: null,
            sheetKind: 'character',
            sheetDescription: request.description,
            sheetElementId: made.element.id,
          },
          request.model ? { models: [request.model] } : null,
          false,
        );
        started.unshift({ runId: run.id, elementId: made.element.id, name: request.name, description: request.description });
      }
    } catch (error) {
      setRunError({
        message: labErrorMessage(error, 'run'),
        short: error instanceof ApiError && error.type === 'usage_limit_reached',
      });
    } finally {
      if (started.length > 0) setCast((previous) => ({ ...previous, sheets: [...started, ...previous.sheets] }));
      setStarting(false);
      refreshUsage();
    }
  }

  /** Puts a new or changed element at the top of Cast & Sets. */
  function addReference(reference: Reference) {
    setReferences((previous) =>
      previous.kind === 'ready'
        ? { kind: 'ready', references: [reference, ...previous.references.filter((entry) => entry.id !== reference.id)] }
        : { kind: 'ready', references: [reference] },
    );
  }

  /** Keeps a rendered sheet as its character's sheet, once per image. */
  async function saveCast(sheet: CastSheet, url: string): Promise<Reference | null> {
    const known = cast.saved[url];
    if (known) return known;
    try {
      const saved = await keepSheet(sheet.elementId, url);
      addReference(saved);
      setNotice(`${saved.label} is saved in Cast as @${saved.handle}.`);
      setCast((previous) => ({ ...previous, saved: { ...previous.saved, [url]: saved } }));
      return saved;
    } catch (error) {
      setCreateRefError(labErrorMessage(error));
      return null;
    }
  }

  /** Opens Video with a saved character attached, ready for a shot. */
  function putInMotion(reference: Reference) {
    setMode('video');
    if (!attached.some((entry) => entry.refId === reference.id)) attach(reference);
    setRunError(null);
    setNotice(`${reference.label} is attached. Write the shot, then press Run.`);
    showWork();
  }

  async function sheet(request: SheetRequest) {
    setSheeting(true);
    setSheetError(null);
    try {
      const model = request.model ? MODELS_BY_ID.get(request.model) : undefined;
      const priced: RunSettings = { kind: 'image', count: 1 };
      const quotes = model ? { [model.id]: estimateRun([model], priced).usd } : {};
      const made = await makeSheets({ ...request, ...(workspace?.id ? { workspaceId: workspace.id } : {}) });
      addReference(made.element);
      for (const run of made.runs) {
        record(
          run,
          {
            kind: 'image',
            prompt: request.description,
            aspectRatio: '16:9',
            startedAt: Date.now(),
            quotes,
            purpose: 'sheet',
            settings: priced,
            body: null,
            sheetKind: request.kind,
            sheetDescription: request.description,
            sheetElementId: made.element.id,
          },
          request.model ? { models: [request.model] } : null,
          true,
        );
      }
      refreshUsage();
    } catch (error) {
      setSheetError(labErrorMessage(error, 'run'));
    } finally {
      setSheeting(false);
    }
  }

  async function confirmRemove() {
    if (removing === null) return;
    setRemoveBusy(true);
    setRemoveError(null);
    try {
      if (removing.kind === 'look') {
        await deleteLook(removing.look.id);
        const gone = removing.look.id;
        setLooks((previous) =>
          previous.kind === 'ready' ? { kind: 'ready', looks: previous.looks.filter((entry) => entry.id !== gone) } : previous,
        );
        if (lookId === `saved:${gone}`) setLookId(null);
      } else {
        await deleteReference(removing.reference.id);
        const gone = removing.reference.id;
        setReferences((previous) =>
          previous.kind === 'ready'
            ? { kind: 'ready', references: previous.references.filter((entry) => entry.id !== gone) }
            : previous,
        );
        setAttached((previous) => previous.filter((entry) => entry.refId !== gone));
      }
      setRemoving(null);
    } catch (error) {
      setRemoveError(error);
    } finally {
      setRemoveBusy(false);
    }
  }

  // ── cell actions ─────────────────────────────────────────────────────────

  const cellActions: CellActions = {
    finishPrice(run, item) {
      const model = MODELS_BY_ID.get(item.model);
      const local = meta.current[run.id];
      if (local?.purpose === 'finish' || local?.purpose === 'sheet') return null;
      // The API finishes image and video takes only.
      const runKind = run.kind ?? (local?.kind as RunKind | undefined) ?? null;
      if (runKind !== null && NO_FINISH.has(runKind)) return null;
      if (model?.kind === 'speech' || model?.kind === 'music' || item.outputs[0]?.kind === 'audio') return null;
      if (model && run.draft && (model.kind === 'image' || model.kind === 'video')) {
        const base = local?.settings ?? { ...runSettings, kind: model.kind };
        const final = { ...base, draft: false };
        return { usd: estimateRun([model], final).usd, upscale: false };
      }
      const output = item.outputs[0];
      if (UPSCALE && output?.kind === 'video' && run.kind !== 'upscale') {
        const seconds = output.seconds ?? run.seconds ?? local?.settings?.seconds ?? settings.seconds;
        return { usd: estimateRun([UPSCALE], { kind: 'upscale', seconds: Math.ceil(seconds), tier: 'precise' }).usd, upscale: true };
      }
      return null;
    },
    async onFinish(run, item) {
      const price = cellActions.finishPrice(run, item);
      if (!price) return;
      const model = MODELS_BY_ID.get(item.model);
      const local = meta.current[run.id];
      const tier =
        !price.upscale && model
          ? tierFor(model, { ...(local?.settings ?? { ...runSettings, kind: model.kind === 'image' ? 'image' : 'video' }), draft: false })
          : undefined;
      setFinishBusy((previous) => ({ ...previous, [item.id]: true }));
      setFinishErrors((previous) => {
        const next = { ...previous };
        delete next[item.id];
        return next;
      });
      try {
        const finished = await finishItem(item.id, price.upscale ? { upscale: true } : tier ? { tier } : {}, newIdempotencyKey() ?? undefined);
        const finishModel = price.upscale && UPSCALE ? UPSCALE.id : item.model;
        record(
          finished,
          {
            kind: price.upscale ? 'upscale' : (run.kind ?? 'video'),
            prompt: run.prompt ?? local?.prompt ?? '',
            aspectRatio: run.aspectRatio ?? local?.aspectRatio ?? null,
            startedAt: Date.now(),
            quotes: { [finishModel]: price.usd },
            purpose: 'finish',
            settings: null,
            body: null,
          },
          { models: [finishModel] },
          false,
        );
        setFinishes((previous) => ({ ...previous, [item.id]: finished.id }));
        refreshUsage();
      } catch (error) {
        setFinishErrors((previous) => ({ ...previous, [item.id]: labErrorMessage(error, 'run') }));
      } finally {
        setFinishBusy((previous) => ({ ...previous, [item.id]: false }));
      }
    },
    onUse: applySource,
    onMarked(item) {
      setRuns((previous) => {
        const owner = Object.values(previous).find((entry) => entry.items.some((each) => each.id === item.id));
        if (!owner) return previous;
        const items = owner.items.map((each) =>
          each.id === item.id ? { ...each, liked: item.liked, downloadedAt: item.downloadedAt } : each,
        );
        return { ...previous, [owner.id]: { ...owner, items } };
      });
    },
    onRerun(run, item) {
      if (item.seed === null) return;
      const local = meta.current[run.id];
      setSettings((previous) => ({ ...previous, seed: String(item.seed) }));
      if (run.kind === kind && blocked === null) {
        const model = MODELS_BY_ID.get(item.model);
        const quotes = model ? { [model.id]: estimateRun([model], runSettings).usd } : {};
        void send(buildBody([item.model], item.seed), quotes, runSettings);
        return;
      }
      // Without the body as sent, only a prompt-only run can be rebuilt from what the API lists.
      const rebuilt = run.kind === 'image' || run.kind === 'video' || run.kind === 'music' ? run.kind : null;
      const original: RunRequest | null =
        local?.body ??
        (rebuilt && run.prompt
          ? {
              kind: rebuilt,
              prompt: run.prompt,
              models: [item.model],
              ...(rebuilt !== 'music' ? { draft: run.draft } : {}),
              ...(rebuilt !== 'music' && run.aspectRatio ? { aspectRatio: run.aspectRatio } : {}),
              ...(rebuilt !== 'image' && run.seconds ? { seconds: run.seconds } : {}),
            }
          : null);
      if (original === null) {
        setRunError({ message: 'That run left no prompt to re-run. Write one and press Run.', short: false });
        return;
      }
      const quoted = local?.quotes[item.model];
      const quotes = quoted !== undefined ? { [item.model]: quoted } : {};
      void send({ ...original, models: [item.model], seed: item.seed }, quotes, local?.settings ?? runSettings);
    },
    async onRevise(run, notes) {
      const form: DirectorKind = run.kind === 'image' ? 'image' : 'video';
      if (!run.prompt) return 'That run left no prompt to revise. Write one and press Run.';
      try {
        const result = await compose({
          prompt: run.prompt,
          notes,
          ...composeContext(form, run.seconds ?? undefined),
        });
        setMode(form);
        applyComposed(result, form);
        setPromptMode('director');
        setSettings((previous) => ({ ...previous, draft: true, ...(form === 'video' && run.seconds ? { seconds: run.seconds } : {}) }));
        setNotice('The prompt is revised from your notes. Run a draft to see it.');
        showWork();
        return null;
      } catch (error) {
        return notLive(error) ? 'Revise is not live yet.' : labErrorMessage(error);
      }
    },
    async onSaveSheet(run, url) {
      const local = meta.current[run.id];
      if (local?.sheetElementId) {
        try {
          const saved = await keepSheet(local.sheetElementId, url);
          addReference(saved);
          setNotice(`${saved.label} is saved in Cast as @${saved.handle}.`);
        } catch (error) {
          setNotice(`The sheet could not be saved: ${labErrorMessage(error)}`);
        }
        return;
      }
      const description = local?.sheetDescription ?? run.prompt ?? '';
      const name = description.split(/[,.]/)[0]?.trim().slice(0, 60) || 'Sheet';
      const saved = await createReference({
        kind: local?.sheetKind ?? 'character',
        label: name,
        description,
        imageUrl: url,
      });
      if (saved === null) setNotice('The sheet could not be saved. Cast & Sets says why.');
    },
    finishOf(itemId) {
      const runId = finishes[itemId];
      return runId ? (runs[runId]?.items[0] ?? null) : null;
    },
    finishError(itemId) {
      return finishErrors[itemId] ?? null;
    },
    finishing(itemId) {
      return finishBusy[itemId] === true;
    },
  };

  async function openRun(run: LabRun) {
    setRuns((previous) => ({ ...previous, [run.id]: mergeRun(previous[run.id], run) }));
    setCurrentId(run.id);
    window.requestAnimationFrame(() => {
      const heading = resultsHeading.current;
      heading?.scrollIntoView({ behavior: prefersReducedMotion() ? 'auto' : 'smooth', block: 'start' });
      heading?.focus({ preventScroll: true });
    });
    try {
      const fresh = await getRun(run.id);
      setRuns((previous) => ({ ...previous, [run.id]: mergeRun(previous[run.id], fresh) }));
    } catch {
      // The listed copy is already on screen. A failed refresh leaves it there.
    }
  }

  // ── render ───────────────────────────────────────────────────────────────

  const current = currentId ? (runs[currentId] ?? null) : null;
  const session = sessionOrder.map((id) => runs[id]).filter((run) => run !== undefined);
  const voices = references.kind === 'ready' ? references.references.filter((entry) => entry.kind === 'voice') : [];
  const pictures = references.kind === 'ready' ? references.references.filter((entry) => entry.imageUrl !== null) : [];
  const transcript = findTranscript([current, ...session], (id) => meta.current[id]?.body?.sourceVideoUrl ?? null);
  const takes = speechTakes([current, ...session, ...(history.kind === 'ready' ? history.runs : [])]);
  /** Modes with their own model choice: the picker and settings are not shown. */
  const solo = mode === 'influencer' || mode === 'product' || mode === 'cliptools';
  const toolSource = { url: edit.sourceUrl, seconds: edit.seconds };
  const onToolSource = (patch: Partial<Pick<EditFields, 'sourceUrl' | 'seconds'>>) => {
    setEdit((previous) => ({ ...previous, ...patch }));
    setRunError(null);
  };
  const onTools = (patch: Partial<ToolFields>) => {
    setTools((previous) => ({ ...previous, ...patch }));
    setRunError(null);
  };
  const castModel = MODELS_BY_ID.get(cast.fields.model);
  const castEstimate = estimateRun(
    castModel ? Array.from({ length: cast.fields.batch }, () => castModel) : [],
    { kind: 'image', count: 1 },
  );

  function toggleModel(id: string) {
    setSelected((previous) => {
      const list = previous[kind];
      const most = maxModelsFor(kind);
      // A kind that runs one model swaps it.
      const next =
        most === 1 ? [id] : list.includes(id) ? list.filter((entry) => entry !== id) : [...list, id].slice(0, most);
      return { ...previous, [kind]: next };
    });
    setRunError(null);
  }

  return (
    <div className="lt-screen lt-lab">
      <header className="lt-screen-head lt-lab-head">
        <div>
          <h1>Lab</h1>
          <p>
            <span className="lt-num">{LAB_MODEL_COUNT}</span> image, video and audio models, each price
            shown before you run. Compare up to six on one prompt, draft at the cheapest tier, and
            finish the take you keep.
          </p>
        </div>
        <fieldset className="lt-lab-modes">
          <legend className="lt-sr-only">What to make</legend>
          {MODES.map((entry) => (
            <label key={entry.id} className="lt-lab-mode" data-on={mode === entry.id}>
              <input
                type="radio"
                name="lt-lab-mode"
                checked={mode === entry.id}
                onChange={() => {
                  setMode(entry.id);
                  setAdvice({ kind: 'idle' });
                  setRunError(null);
                }}
              />
              {entry.label}
            </label>
          ))}
        </fieldset>
      </header>

      {banner && (
        <div className="lt-note lt-lab-banner" role="status">
          <p>
            <strong>{banner.title}</strong> {banner.body}
          </p>
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => setBanner(null)}>
            Dismiss
          </button>
        </div>
      )}

      <p className="lt-lab-notice" role="status" data-on={notice !== ''}>
        {notice}
      </p>

      {workspace !== null && (
        <Brief workspaceId={workspace.id} onRun={runBriefCard} onEdit={editBriefCard} initialInput={briefSeed} />
      )}

      <div className="lt-lab-work" data-solo={solo || undefined}>
        <div className="lt-lab-main">
          {mode === 'influencer' ? (
            <InfluencerPanel
              state={cast}
              onFields={(patch) => {
                setCast((previous) => ({ ...previous, fields: { ...previous.fields, ...patch } }));
                setRunError(null);
              }}
              runs={runs}
              now={now}
              onSave={saveCast}
              onMotion={putInMotion}
              saveError={createRefError}
              workspaceId={workspace?.id ?? null}
            />
          ) : mode === 'product' ? (
            <ProductAvatarPanel
              state={product}
              onState={(next) => {
                setProduct(next);
                setRunError(null);
              }}
              runs={runs}
              now={now}
              references={pictures}
              takes={takes}
              workspaceId={workspace?.id ?? null}
            />
          ) : mode === 'audio' ? (
            <AudioPanel
              task={audioTask}
              onTask={(next) => {
                setAudioTask(next);
                setRunError(null);
              }}
              fields={audio}
              onFields={(patch) => {
                setAudio((previous) => ({ ...previous, ...patch }));
                setRunError(null);
              }}
              chosen={chosen}
              savedVoices={voices}
              workspaceId={workspace?.id ?? null}
            />
          ) : mode === 'cliptools' && isClipTool(kind) ? (
            <ClipToolsPanel
              task={kind}
              onTask={(next) => {
                setClipTask(next);
                setRunError(null);
              }}
              source={toolSource}
              onSource={onToolSource}
              fields={clip}
              onFields={(patch) => {
                setClip((previous) => ({ ...previous, ...patch }));
                setRunError(null);
              }}
              workspaceId={workspace?.id ?? null}
            />
          ) : mode === 'imagetools' && isImageTool(kind) ? (
            <ImageToolsPanel
              task={kind}
              onTask={(next) => {
                setImageTask(next);
                setRunError(null);
              }}
              fields={picture}
              onFields={(patch) => {
                setPicture((previous) => ({ ...previous, ...patch }));
                setRunError(null);
              }}
              models={chosen}
              references={pictures}
              workspaceId={workspace?.id ?? null}
            />
          ) : mode === 'edit' ? (
            <EditPanel
              task={task}
              onTask={(next) => {
                setTask(next);
                setRunError(null);
              }}
              fields={edit}
              onFields={(patch) => setEdit((previous) => ({ ...previous, ...patch }))}
              dubModel={dubModel}
              workspaceId={workspace?.id ?? null}
            >
              {task === 'caption' ? (
                <CaptionPanel
                  source={toolSource}
                  onSource={onToolSource}
                  fields={tools}
                  onFields={onTools}
                  transcript={transcript}
                  workspaceId={workspace?.id ?? null}
                />
              ) : task === 'remix' ? (
                <RemixPanel
                  source={toolSource}
                  onSource={onToolSource}
                  fields={tools}
                  onFields={onTools}
                  references={pictures}
                  workspaceId={workspace?.id ?? null}
                />
              ) : task === 'faceswap' ? (
                <FaceSwapPanel
                  source={toolSource}
                  onSource={onToolSource}
                  fields={tools}
                  onFields={onTools}
                  references={pictures}
                  workspaceId={workspace?.id ?? null}
                />
              ) : task === 'resync' ? (
                <ResyncPanel
                  source={toolSource}
                  onSource={onToolSource}
                  fields={resync}
                  onFields={(patch) => {
                    setResync((previous) => ({ ...previous, ...patch }));
                    setRunError(null);
                  }}
                  takes={takes}
                  workspaceId={workspace?.id ?? null}
                />
              ) : undefined}
            </EditPanel>
          ) : (
            <Director
              elements={elements}
              kind={directorKind}
              video={video}
              image={image}
              onVideo={setVideo}
              onImage={setImage}
              seconds={settings.seconds}
              attached={attached}
              onAttached={(key, patch) =>
                setAttached((previous) => previous.map((entry) => (entry.key === key ? { ...entry, ...patch } : entry)))
              }
              moves={moves}
              onMoves={setMoves}
              style={style}
              onStyle={setStyle}
              effects={
                <Effects kind={directorKind} chosen={effectId} onChoose={chooseEffect} onClear={() => setEffectId(null)} />
              }
              idea={idea}
              onIdea={setIdea}
              composing={composing}
              composeError={composeError}
              onCompose={() => void runCompose(idea)}
              twist={twist}
              onRaise={raise}
              prompt={prompt}
              promptMode={promptMode}
              onPromptMode={(next) => {
                // Switching to your own text starts from what the fields would send.
                if (next === 'raw' && raw.trim() === '') {
                  setRaw(
                    directorKind === 'video'
                      ? renderPrompt('video', video)
                      : renderPrompt('image', image),
                  );
                }
                setPromptMode(next);
              }}
              raw={raw}
              onRaw={setRaw}
              rawAppend={rawAppend}
              onRawAppend={setRawAppend}
              recipes={
                <Recipes
                  kind={directorKind}
                  chosen={recipeId}
                  values={recipeValues}
                  onChoose={(recipe) => chooseRecipe(recipe, {})}
                  onValues={setRecipeValues}
                  onApply={(recipe) => chooseRecipe(recipe)}
                  onClear={() => {
                    setRecipeId(null);
                    setRecipeValues({});
                  }}
                />
              }
            />
          )}

          {usesTray && (
            <Looks
              selected={lookId}
              onSelect={setLookId}
              saved={looks}
              draft={draftLook}
              reading={readingLook}
              readError={readLookError}
              onRead={(url) => void readLook(url)}
              saving={savingLook}
              saveError={saveLookError}
              onSaveDraft={() => void saveDraftLook()}
              onDelete={(entry) => {
                setRemoveError(null);
                setRemoving({ kind: 'look', look: entry });
              }}
            />
          )}

          {usesTray && (
            <Cast
              references={references}
              onReload={() => setReferencesNonce((n) => n + 1)}
              attached={attached}
              onAttach={attach}
              onDetach={(key) => setAttached((previous) => previous.filter((entry) => entry.key !== key))}
              maxReferences={maxReferences}
              onCreate={async (body) => (await createReference(body)) !== null}
              creating={creatingRef}
              createError={createRefError}
              onDelete={(reference) => {
                setRemoveError(null);
                setRemoving({ kind: 'reference', reference });
              }}
              onSheet={(request) => void sheet(request)}
              sheeting={sheeting}
              sheetError={sheetError}
              workspaceId={workspace?.id ?? null}
              frames={
                mode === 'video'
                  ? {
                      first: frames.first,
                      last: frames.last,
                      onChange: (slot, url) => setFrames((previous) => ({ ...previous, [slot]: url })),
                    }
                  : null
              }
            />
          )}
        </div>

        {!solo && (
          <div className="lt-lab-side">
            <Models
              kind={kind}
              settings={runSettings}
              selected={selected[kind]}
              onToggle={toggleModel}
              onSelectMany={(ids) => {
                setSelected((previous) => ({ ...previous, [kind]: ids.slice(0, maxModelsFor(kind)) }));
                setRunError(null);
              }}
              advisor={
                mode === 'image' || mode === 'video'
                  ? { state: advice, onAsk: (budget) => void ask(budget), ready: prompt !== '' || idea.trim() !== '' }
                  : null
              }
            />
            {hasSettings(kind) && (
              <Settings
                kind={kind}
                settings={shownSettings}
                onChange={(patch) => {
                  const { resolution: nextResolution, ...rest } = patch;
                  if (nextResolution !== undefined) setResolutionBy((previous) => ({ ...previous, [kind]: nextResolution }));
                  if (Object.keys(rest).length > 0) setSettings((previous) => ({ ...previous, ...rest }));
                  setRunError(null);
                }}
              />
            )}
          </div>
        )}
      </div>

      <RunBar
        estimate={productRun?.estimate ?? (mode === 'influencer' ? castEstimate : estimate)}
        count={
          productRun
            ? productRun.estimate.items.length
            : mode === 'influencer'
              ? cast.fields.batch
              : isClipTool(kind)
                ? 1
                : kind === 'dub' && runnable.length > 0
                  ? estimate.items.length
                  : runnable.length
        }
        noun={
          productRun?.step === 'photo'
            ? ['photo', 'photos']
            : productRun
              ? ['clip', 'clips']
              : mode === 'influencer'
                ? ['sheet', 'sheets']
                : isClipTool(kind)
                  ? ['edit', 'edits']
                  : kind === 'dub'
                    ? ['language', 'languages']
                    : ['model', 'models']
        }
        skipped={solo ? 0 : chosen.length - runnable.length}
        draft={(mode === 'image' || mode === 'video') && settings.draft}
        blocked={blocked}
        busy={starting}
        error={runError}
        onRun={runNow}
        modKey={modKey}
      />

      <Compare
        run={current}
        meta={current ? (meta.current[current.id] ?? null) : null}
        now={now}
        actions={cellActions}
        headingRef={resultsHeading}
        modKey={modKey}
      />

      <History
        state={history}
        session={session}
        page={historyPage}
        onPage={setHistoryPage}
        onOpen={(run) => void openRun(run)}
        onReload={() => setHistoryNonce((n) => n + 1)}
        currentId={currentId}
      />

      {removing !== null && (
        <Confirm
          open
          title={removing.kind === 'look' ? `Delete ${removing.look.name}?` : `Delete ${removing.reference.label}?`}
          confirmLabel="Delete"
          busyLabel="Deleting"
          cancelLabel="Keep it"
          tone="danger"
          busy={removeBusy}
          error={removeError}
          onConfirm={() => void confirmRemove()}
          onCancel={() => {
            if (!removeBusy) setRemoving(null);
          }}
        >
          <p>
            {removing.kind === 'look'
              ? 'The look leaves this workspace. Runs that used it keep their prompt.'
              : 'The reference leaves this workspace and is detached from the next run. Past runs keep their takes.'}
          </p>
        </Confirm>
      )}
    </div>
  );
}
