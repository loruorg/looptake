/**
 * The composer, opened from the calendar and the post list.
 *
 * Publishing is confirmed on a review panel that names every account, the instant and the cost.
 * The idempotency key is minted once per body, so a retry replays rather than posting twice.
 * A 202 render shows its stage and stops polling after six minutes. Every account is a ViceVox
 * account; caption counts are per network, from `src/data/platforms.ts`.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import {
  API_V1,
  ApiError,
  SESSION_API,
  apiErrorMessage,
  apiRequest,
  field,
  isRetryable,
  needsAccount,
  newIdempotencyKey,
} from '../../lib/api';
import { approvalState, approvalWord, seatPowers } from '../../lib/approvals';
import { seatCreates } from './seats';
import { NETWORK_TITLE_UNITS, PLATFORM_INFO, VICEVOX, networkInfo, socialPlatformName } from '../../data/platforms';
import PublicationFields from './PublicationFields';
import type { PlatformInfo } from '../../data/platforms';
import { FORMATS } from '../../data/formats';
import PlatformIcon, { NetworkMark } from './PlatformIcon';
import DeclarationFields from './DeclarationFields';
import ViceVoxPrompt from './ViceVoxPrompt';
import { useViceVoxStatus } from './useViceVox';
import { withCurrentWorkspace } from './media';
import {
  NOTHING_STATED,
  aiLabelNetworks,
  audienceAnswerDemanded,
  declarationProblems,
  declarationsBody,
  statedWord,
  syntheticMediaQuestionApplies,
  tiktokDisclosuresApply,
} from '../../lib/declarations';
import type { DeclarationState } from '../../lib/declarations';
import {
  POLL_CAP_MS,
  POLL_CEILING_MS,
  badgeClass,
  browserTimeZone,
  count,
  formatStamp,
  held,
  instantFromWallTime,
  isValidTimeZone,
  knownTimeZones,
  normaliseHashtags,
  parsePost,
  platformFit,
  pollDelayMs,
  pollingDone,
  postStatusWord,
  renderStatusWord,
  targetStatusWord,
  wallTimeInZone,
  wireSchedule,
} from '../../lib/posts';
import type { PostView } from '../../lib/posts';
import {
  EMPTY_DRAFT,
  effectiveCaption,
  effectiveHashtags,
  perPlatformBody,
} from '../../lib/perPlatform';
import type { CopyDraft } from '../../lib/perPlatform';
import { currentWorkspaceId, withWorkspace } from '../../lib/workspace';

/**
 * The preview response, read defensively: an unreadable field shows nothing rather than a guess.
 */
function parsePreview(data: unknown): PreviewView {
  const rows = field(data, 'targets');
  const targets: PreviewTarget[] = [];
  if (Array.isArray(rows)) {
    for (const row of rows) {
      const accountId = readString(row, 'accountId');
      if (!accountId) continue;
      const declarations: { field: string; stated: boolean | null }[] = [];
      const stated = field(row, 'declarations');
      if (Array.isArray(stated)) {
        for (const entry of stated) {
          const name = readString(entry, 'field');
          if (!name) continue;
          const value = field(entry, 'stated');
          declarations.push({ field: name, stated: typeof value === 'boolean' ? value : null });
        }
      }
      const switches = field(row, 'interaction');
      const refusal = readString(field(row, 'refusal'), 'message');
      targets.push({
        accountId,
        // Read raw rather than through `readString`, which folds an empty string into null.
        bodyText: typeof field(row, 'bodyText') === 'string' ? (field(row, 'bodyText') as string) : '',
        title: readString(row, 'title'),
        privacy: readString(row, 'privacy') ?? '',
        interaction:
          switches && typeof switches === 'object'
            ? {
                disableComment: field(switches, 'disableComment') === true,
                disableDuet: field(switches, 'disableDuet') === true,
                disableStitch: field(switches, 'disableStitch') === true,
              }
            : null,
        declarations,
        refusal: refusal ? { message: refusal } : null,
        coverMs: typeof field(row, 'coverMs') === 'number' ? (field(row, 'coverMs') as number) : null,
      });
    }
  }
  const notSent = field(data, 'notSent');
  const duration = field(data, 'durationSeconds');
  return {
    measured: field(data, 'measured') === true,
    durationSeconds: typeof duration === 'number' ? duration : null,
    ratio: readString(data, 'ratio'),
    notSent: Array.isArray(notSent) ? notSent.filter((name): name is string => typeof name === 'string') : [],
    targets,
  };
}

/**
 * The five declaration paths, labelled as the questions the customer answered. An unknown path
 * falls back to the path itself.
 */
const DECLARATION_WORDS: Record<string, string> = {
  'declarations.madeForKids': 'Made for kids',
  'declarations.brandedContent': 'Paid partnership',
  'declarations.brandOrganic': 'Promotes your own business',
  'declarations.aiGenerated': 'AI-generated',
  'declarations.containsSyntheticMedia': 'Synthetic or altered media',
};

// ─────────────────────────────── props ───────────────────────────────

export interface ComposerProps {
  readonly open: boolean;
  /** Called for every close, however it happened: the button, Escape, or the backdrop. */
  readonly onClose: () => void;
  /** Called once, as soon as a post exists, so the screen behind knows it is out of date. */
  readonly onCreated: (postId: string) => void;
  /**
   * The workspace timezone, from the calendar payload. Schedules default to it, not the
   * browser's zone.
   */
  readonly timezone?: string | null;
  /** `yyyy-mm-dd` when the dialog was opened from a day cell, so the date is already right. */
  readonly initialDate?: string | null;
  /** A finished content piece to post, from the create screen. */
  readonly initialContentId?: string | null;
}

// ─────────────────────────────── local shapes ───────────────────────────────

type SourceKind = 'suggestion' | 'content' | 'media';

/** A ViceVox account. `network` is where ViceVox publishes it, such as `tiktok` or `linkedin`. */
interface AccountView {
  readonly id: string;
  readonly network: string | null;
  readonly handle: string;
  readonly displayName: string | null;
  readonly status: string;
}

interface SuggestionView {
  readonly id: string;
  readonly caption: string;
  readonly format: string | null;
  readonly score: number | null;
}

/**
 * One target of `POST /posts/preview`: what ViceVox will send to one account's network. A field
 * ViceVox does not send to that network is null or absent.
 */
interface PreviewTarget {
  readonly accountId: string;
  /** `''` when the post has no words, so the account receives the video alone. */
  readonly bodyText: string;
  /** Null except on YouTube, Pinterest and Reddit. */
  readonly title: string | null;
  readonly privacy: string;
  /** Null except on TikTok. */
  readonly interaction: {
    readonly disableComment: boolean;
    readonly disableDuet: boolean;
    readonly disableStitch: boolean;
  } | null;
  /** The cover frame in milliseconds. Null except on TikTok and Instagram, and null for an upload. */
  readonly coverMs: number | null;
  /** The declarations ViceVox sends to this network. `stated` of null is "you said nothing". */
  readonly declarations: readonly { readonly field: string; readonly stated: boolean | null }[];
  /** The publisher's own refusal, or null. */
  readonly refusal: { readonly message: string } | null;
}

interface PreviewView {
  readonly measured: boolean;
  readonly durationSeconds: number | null;
  readonly ratio: string | null;
  /** Request fields this build accepts and sends to no platform. */
  readonly notSent: readonly string[];
  readonly targets: readonly PreviewTarget[];
}

type Load<T> =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly data: T }
  | { readonly kind: 'error'; readonly message: string; readonly signIn: boolean };

type Phase = 'edit' | 'review' | 'working' | 'settled';

/** A poll loop in flight. `wake` lets "Check now" collapse the current wait to zero. */
interface Tracker {
  cancelled: boolean;
  wake: (() => void) | null;
}

interface PollState {
  readonly checks: number;
  readonly nextAt: number | null;
  readonly lastError: string | null;
  readonly startedAt: number;
}

const SOURCES: readonly { readonly id: SourceKind; readonly label: string; readonly hint: string }[] = [
  {
    id: 'suggestion',
    label: 'A suggestion',
    hint: 'One of the pending suggestions Looptake wrote from your brand context. Accepting and posting happen in one call.',
  },
  {
    id: 'content',
    label: 'A content id',
    hint: 'A piece you already accepted or rendered in the studio. Paste its id.',
  },
  {
    id: 'media',
    label: 'Your own video or images',
    hint: 'Media you already have, published as it is. Images publish as a slideshow.',
  },
];

/** How many pending suggestions the picker offers before it asks you to narrow it down. */
const SUGGESTION_LIMIT = 10;

function formatName(id: string | null): string | null {
  if (!id) return null;
  return FORMATS.find((f) => f.id === id)?.name ?? id;
}

function readString(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function parseAccount(value: unknown): AccountView | null {
  const id = readString(value, 'id');
  if (!id || readString(value, 'platform') !== VICEVOX.id) return null;
  return {
    id,
    network: readString(value, 'vicevoxPlatform'),
    handle: readString(value, 'handle') ?? id,
    displayName: readString(value, 'displayName'),
    status: readString(value, 'status') ?? 'connected',
  };
}

function parseSuggestion(value: unknown): SuggestionView | null {
  const id = readString(value, 'id');
  if (!id) return null;
  const score = field(value, 'score');
  return {
    id,
    caption: readString(value, 'caption') ?? 'Untitled suggestion',
    format: readString(value, 'format'),
    score: typeof score === 'number' && Number.isFinite(score) ? Math.round(score) : null,
  };
}

/** A URL the composer will hand to the API. Absolute, and http or https only. */
function absoluteHttpUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? parsed.toString() : null;
  } catch {
    return null;
  }
}

function sleep(ms: number, token: Tracker): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      token.wake = null;
      resolve();
    }, ms);
    token.wake = () => {
      clearTimeout(timer);
      token.wake = null;
      resolve();
    };
  });
}

// ─────────────────────────────── the component ───────────────────────────────

export default function Composer({
  open,
  onClose,
  onCreated,
  timezone,
  initialDate,
  initialContentId,
}: ComposerProps) {
  const ids = useId();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const titleRef = useRef<HTMLHeadingElement>(null);
  const reviewRef = useRef<HTMLHeadingElement>(null);
  const progressRef = useRef<HTMLHeadingElement>(null);
  const alertRef = useRef<HTMLParagraphElement>(null);
  const openerRef = useRef<HTMLElement | null>(null);

  const workspaceZone = timezone && isValidTimeZone(timezone) ? timezone : browserTimeZone();
  /* The brand this post belongs to, from the app's `?workspace=` parameter. It scopes the two
     reads below and rides along in the body, so a post cannot be created against the default
     workspace while the accounts offered came from another one. */
  const workspaceId = useMemo(() => currentWorkspaceId(), []);

  const [phase, setPhase] = useState<Phase>('edit');
  const [source, setSource] = useState<SourceKind>('suggestion');
  const [suggestionId, setSuggestionId] = useState('');
  const [contentId, setContentId] = useState('');
  const [videoUrl, setVideoUrl] = useState('');
  const [thumbnailUrl, setThumbnailUrl] = useState('');
  const [imagesRaw, setImagesRaw] = useState('');
  const [selected, setSelected] = useState<readonly string[]>([]);
  const [schedule, setSchedule] = useState<'asap' | 'scheduled'>('asap');
  /*
    Hold as draft: separate from the timing radios, so a draft can keep a scheduled time and
    `POST /posts/{id}/publish` releases it to that slot.
  */
  const [saveAsDraft, setSaveAsDraft] = useState(false);
  const [date, setDate] = useState('');
  const [time, setTime] = useState('09:00');
  const [zone, setZone] = useState(workspaceZone);
  const [caption, setCaption] = useState('');
  const [hashtagsRaw, setHashtagsRaw] = useState('');
  /*
    The ViceVox words and settings, held as a draft (see `lib/perPlatform.ts`).
    `perPlatformBody` builds the request, as in the `Posts.tsx` editor.
  */
  const [copyDraft, setCopyDraft] = useState<CopyDraft>(EMPTY_DRAFT);
  /*
    The declarations, starting at nothing stated. Never defaulted: `false` for `madeForKids` is a
    COPPA statement. The review step refuses to send while a demanded answer is unstated.
  */
  const [declarations, setDeclarations] = useState<DeclarationState>(NOTHING_STATED);

  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);

  const [accounts, setAccounts] = useState<Load<readonly AccountView[]>>({ kind: 'loading' });
  const [accountsToken, setAccountsToken] = useState(0);
  const [suggestions, setSuggestions] = useState<Load<readonly SuggestionView[]>>({ kind: 'loading' });
  const [suggestionsToken, setSuggestionsToken] = useState(0);
  const [captionFetch, setCaptionFetch] = useState<{ busy: boolean; error: string | null }>({
    busy: false,
    error: null,
  });

  const [created, setCreated] = useState<PostView | null>(null);
  const [poll, setPoll] = useState<PollState>({ checks: 0, nextAt: null, lastError: null, startedAt: 0 });
  const [stalled, setStalled] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  /**
   * The sentence the live region carries. The region is rendered from the first frame and only
   * its text changes, so both the press and the later poll outcome are announced.
   */
  const [announcement, setAnnouncement] = useState('');

  /*
    Which seat is composing. A contributor's posts always wait for approval; for other seats it
    depends on a workspace setting the browser cannot read, so the warning is shown only to
    contributors. The real state is read from `GET /posts/{id}` after creation.
  */
  const [seatRole, setSeatRole] = useState<string | null>(null);
  useEffect(() => {
    if (!open || seatRole !== null) return;
    const controller = new AbortController();
    apiRequest<unknown>('GET', `${SESSION_API}/team`, { signal: controller.signal })
      .then((data) => {
        const role = field(data, 'yourRole');
        if (typeof role === 'string' && role.length > 0) setSeatRole(role);
      })
      .catch(() => {
        // A seat this dialog could not read is a seat it says nothing about. The composer's job
        // is publishing, and failing to draw one advisory note is not a reason to show an error
        // over a form that works.
      });
    return () => controller.abort();
  }, [open, seatRole]);

  const alwaysWaits = seatPowers(seatRole).alwaysNeedsApproval;
  // Client and reviewer seats cannot create posts; the API refuses it too.
  const readOnlySeat = !seatCreates(seatRole);

  const submissionRef = useRef<{ bodyJson: string; key: string | null } | null>(null);
  const trackerRef = useRef<Tracker | null>(null);
  /** Whether focus has already been moved for the publish currently in flight. */
  const movedForPublishRef = useRef(false);

  const hashtags = useMemo(() => normaliseHashtags(hashtagsRaw), [hashtagsRaw]);

  const accountList = accounts.kind === 'ready' ? accounts.data : [];
  const chosen = useMemo(
    () => accountList.filter((account) => selected.includes(account.id)),
    [accountList, selected],
  );
  /* Every network the ticked accounts publish to, for the visibility and destination choices. */
  const chosenNetworkNames = useMemo(
    () => [...new Set(chosen.flatMap((account) => account.network ?? []))],
    [chosen],
  );
  /* The three networks with their own rules, which is what every declarations rule takes. Derived
     from the accounts actually ticked, so an answer typed against a target since removed cannot
     ride along on the request. */
  const chosenNetworks = useMemo(
    () => PLATFORM_INFO.map((info) => info.id).filter((id) => chosenNetworkNames.includes(id)),
    [chosenNetworkNames],
  );

  /**
   * The limits to count against: each chosen network with its own rules, ViceVox's for a selection
   * of other networks only, and all three before anything is selected.
   */
  const fitRules = useMemo((): readonly PlatformInfo[] => {
    if (chosen.length === 0) return PLATFORM_INFO;
    const known = chosenNetworks.flatMap((id) => networkInfo(id) ?? []);
    return known.length > 0 ? known : [VICEVOX];
  }, [chosen, chosenNetworks]);

  /** The counts to show, on the words the accounts receive (`effectiveCaption` / `effectiveHashtags`). */
  const fits = useMemo(() => {
    const own = perPlatformBody(copyDraft, normaliseHashtags)?.vicevox;
    return fitRules.map((info) =>
      platformFit(info, effectiveCaption(own, caption), effectiveHashtags(own, hashtags)));
  }, [fitRules, caption, hashtags, copyDraft]);

  /** Turn the post's own words on or off. Enabling prefills from the post; disabling clears them. */
  const setCopyEnabled = useCallback(
    (enabled: boolean) => {
      setCopyDraft((current) => (enabled
        ? { ...current, enabled: true, caption, hashtags: hashtagsRaw, title: null }
        : { ...current, ...EMPTY_DRAFT }));
    },
    [caption, hashtagsRaw],
  );

  const setCopyField = useCallback(
    (field: 'caption' | 'hashtags' | 'title', value: string) => {
      setCopyDraft((current) => ({ ...current, enabled: true, [field]: value }));
    },
    [],
  );

  /* Not `chosenNetworks.includes('youtube')`. Which network demands an audience declaration is
     a fact `crates/core/src/platform.rs` owns and `data/platforms.ts` mirrors. */
  const declarationDemanded = audienceAnswerDemanded(chosenNetworks);
  const tiktokDisclosures = tiktokDisclosuresApply(chosenNetworks);
  const aiLabelAsked = aiLabelNetworks(chosenNetworks).length > 0;
  const syntheticAsked = syntheticMediaQuestionApplies(chosenNetworks);

  const scheduledInstant = useMemo(
    () => (schedule === 'scheduled' ? instantFromWallTime(date, time, zone) : null),
    [schedule, date, time, zone],
  );

  // ── opening and closing ────────────────────────────────────────────────

  /*
    `showModal()` gives the native focus trap, Escape handling, inert background and top layer.
  */
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      dialog.showModal();
      // The title rather than the first field: a screen reader user arriving in a dialog needs
      // to hear what it is before it starts reading a radio group at them.
      queueMicrotask(() => titleRef.current?.focus());
    }
    if (!open && dialog.open) dialog.close();
  }, [open]);

  const stopTracking = useCallback(() => {
    const tracker = trackerRef.current;
    if (!tracker) return;
    tracker.cancelled = true;
    tracker.wake?.();
    trackerRef.current = null;
  }, []);

  useEffect(() => stopTracking, [stopTracking]);

  /*
    One close path: buttons only request a close and the `close` event does the work, so Escape
    and the buttons run the same cleanup (including stopping the poll).
  */
  const requestClose = useCallback(() => {
    const dialog = dialogRef.current;
    if (dialog?.open) dialog.close();
    else onClose();
  }, [onClose]);

  const handleClosed = useCallback(() => {
    stopTracking();
    const opener = openerRef.current;
    openerRef.current = null;
    onClose();
    // The browser returns focus on `close()`, but the opener is often re-rendered by the
    // reload the parent starts on the same tick, and a focus restored to a detached node is a
    // focus lost to the document body.
    queueMicrotask(() => {
      if (opener && opener.isConnected) opener.focus();
    });
  }, [onClose, stopTracking]);

  // ── the two reads the form needs ───────────────────────────────────────

  useEffect(() => {
    if (!open) return;
    const controller = new AbortController();
    setAccounts({ kind: 'loading' });
    apiRequest<unknown>('GET', withWorkspace(`${API_V1}/accounts?ownerType=brand`, workspaceId), {
      signal: controller.signal,
    })
      .then((data) => {
        const parsed = Array.isArray(data)
          ? data.map(parseAccount).filter((a): a is AccountView => a !== null)
          : [];
        setAccounts({ kind: 'ready', data: parsed });
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setAccounts({ kind: 'error', message: apiErrorMessage(error), signIn: needsAccount(error) });
      });
    return () => controller.abort();
  }, [open, accountsToken, workspaceId]);

  useEffect(() => {
    if (!open || source !== 'suggestion') return;
    const controller = new AbortController();
    setSuggestions({ kind: 'loading' });
    apiRequest<unknown>(
      'GET',
      withWorkspace(`${API_V1}/generations?status=pending&limit=${SUGGESTION_LIMIT}`, workspaceId),
      { signal: controller.signal },
    )
      .then((data) => {
        const parsed = Array.isArray(data)
          ? data.map(parseSuggestion).filter((s): s is SuggestionView => s !== null)
          : [];
        setSuggestions({ kind: 'ready', data: parsed });
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setSuggestions({ kind: 'error', message: apiErrorMessage(error), signIn: needsAccount(error) });
      });
    return () => controller.abort();
  }, [open, source, suggestionsToken, workspaceId]);

  // The date defaults to the day that was clicked, and otherwise to today in the workspace's
  // zone. Setting it on open rather than in `useState` keeps it right when the dialog is
  // opened a second time on a different day.
  useEffect(() => {
    if (!open) return;
    const here = wallTimeInZone(new Date(), workspaceZone);
    setDate(initialDate ?? here.date);
    setZone(workspaceZone);
    if (initialDate) setSchedule('scheduled');
  }, [open, initialDate, workspaceZone]);

  useEffect(() => {
    if (!open || !initialContentId) return;
    setSource('content');
    setContentId(initialContentId);
  }, [open, initialContentId]);

  /*
    Declarations reset when the dialog closes. Other fields persist, but an answer about one video
    must not carry over to the next.
  */
  useEffect(() => {
    if (open) setDeclarations(NOTHING_STATED);
  }, [open]);

  useEffect(() => {
    if (phase === 'review') queueMicrotask(() => reviewRef.current?.focus());
  }, [phase]);

  useEffect(() => {
    if (formError) queueMicrotask(() => alertRef.current?.focus());
  }, [formError]);

  useEffect(() => {
    if (phase !== 'working') return;
    const timer = setInterval(() => setNow(Date.now()), 1_000);
    return () => clearInterval(timer);
  }, [phase]);

  // ── validation ─────────────────────────────────────────────────────────

  /**
   * The request body, or null with the reasons on the fields. Every check here is one the API
   * also makes.
   */
  const buildBody = useCallback((): Record<string, unknown> | null => {
    const errors: Record<string, string> = {};
    const body: Record<string, unknown> = {};

    if (source === 'suggestion') {
      if (!suggestionId) errors.source = 'Pick one of the suggestions below.';
      else body.suggestionId = suggestionId;
    } else if (source === 'content') {
      const id = contentId.trim();
      if (!id) errors.source = 'Paste the content id, for example c02119cb-ed7a-40ed-87fe-c18edc1fa1a2.';
      else body.contentId = id;
    } else {
      const video = absoluteHttpUrl(videoUrl);
      const images = imagesRaw
        .split(/[\n,]+/)
        .map((line) => absoluteHttpUrl(line))
        .filter((url): url is string => url !== null);
      if (videoUrl.trim() && !video) {
        errors.source = 'That video address is not a full https:// URL.';
      } else if (video) {
        body.videoUrl = video;
        const thumb = absoluteHttpUrl(thumbnailUrl);
        if (thumbnailUrl.trim() && !thumb) errors.thumbnail = 'That cover address is not a full https:// URL.';
        else if (thumb) body.thumbnailUrl = thumb;
      } else if (images.length > 0) {
        body.images = images;
      } else {
        errors.source = 'Add a video address, or one image address per line.';
      }
    }

    if (chosen.length === 0) {
      errors.accounts = 'Choose at least one account. A post with no target has nowhere to go.';
    } else {
      body.selectedAccounts = { [VICEVOX.id]: chosen.map((account) => account.id) };
    }

    /* `wireSchedule` in `lib/posts.ts` decides held vs published; see the rule there. */
    body.schedule = wireSchedule(saveAsDraft, schedule);
    if (schedule === 'scheduled') {
      if (!date || !time) {
        errors.when = 'Set the day and the time this should publish.';
      } else if (!scheduledInstant) {
        errors.when = 'That day and time do not make a real moment. Check both fields.';
      } else if (scheduledInstant.getTime() <= Date.now()) {
        errors.when = 'The scheduled time has to be in the future.';
      } else {
        body.scheduledTime = scheduledInstant.toISOString();
        body.timezone = zone;
      }
    }

    if (caption.trim()) body.caption = caption.trim();
    if (hashtags.length > 0) body.hashtags = [...hashtags];

    /* Only for a post with an account: the API refuses a block for a platform with no account. */
    const written = chosen.length > 0 ? perPlatformBody(copyDraft, normaliseHashtags) : undefined;
    if (written) body.perPlatform = written;

    for (const fit of fits) {
      if (chosen.length === 0) break;
      // Report the error on the post's own words when it has them.
      const ownRow = copyDraft.enabled;
      if (fit.overUnits > 0) {
        errors[ownRow ? 'copy' : 'caption'] =
          `${fit.platform.name} takes ${count(fit.maxUnits)} characters. This is ${count(fit.overUnits)} over.`;
        break;
      }
      if (fit.overHashtags > 0) {
        errors[ownRow ? 'copy' : 'hashtags'] =
          `${fit.platform.name} indexes ${fit.maxHashtags} hashtags. This has ${fit.hashtags}.`;
        break;
      }
    }

    /* The title limit, separate from `platformFit`: the tightest network with a title field. */
    const title = (copyDraft.title ?? '').trim();
    const titleLimits = [
      ...[...fitRules, VICEVOX].map((info) => ({ name: info.name, max: info.constraints.maxTitleUnits })),
      ...chosenNetworkNames.map((id) => ({ name: socialPlatformName(id), max: NETWORK_TITLE_UNITS[id] ?? null })),
    ];
    for (const { name, max } of titleLimits) {
      if (max !== null && title.length > max) {
        errors.copy = `${name} takes ${count(max)} characters in a title. This is ${count(title.length - max)} over.`;
        break;
      }
    }

    /*
      Every declaration refusal, from `lib/declarations.ts`, checked before anything renders.
    */
    Object.assign(errors, declarationProblems(declarations, chosenNetworks));
    const stated = declarationsBody(declarations, chosenNetworks);
    if (stated) body.declarations = stated;

    if (workspaceId !== null) body.workspaceId = workspaceId;

    setFieldErrors(errors);
    if (Object.keys(errors).length > 0) {
      setFormError('This post is not ready to send. The fields below say what is missing.');
      return null;
    }
    setFormError(null);
    return body;
  }, [
    source,
    suggestionId,
    contentId,
    videoUrl,
    thumbnailUrl,
    imagesRaw,
    chosen,
    schedule,
    saveAsDraft,
    date,
    time,
    zone,
    scheduledInstant,
    caption,
    hashtags,
    copyDraft,
    fits,
    fitRules,
    chosenNetworks,
    chosenNetworkNames,
    declarations,
    workspaceId,
  ]);

  /**
   * The preview, keyed by the body's JSON, so a changed form never shows a stale preview.
   */
  const [preview, setPreview] = useState<Load<PreviewView> | { readonly kind: 'error'; readonly message: string } | null>(null);
  const previewForRef = useRef<string | null>(null);

  const onReview = useCallback(
    (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      const body = buildBody();
      if (!body) return;
      previewForRef.current = JSON.stringify(body);
      setPreview({ kind: 'loading' });
      setPhase('review');
    },
    [buildBody],
  );

  /*
    Ask the server what each platform will receive. Sends the exact body `POST /posts` would get;
    `POST /posts/preview` writes nothing, costs nothing and takes no idempotency key.
  */
  useEffect(() => {
    if (phase !== 'review') return;
    const wanted = previewForRef.current;
    if (wanted === null) return;
    const controller = new AbortController();
    apiRequest<unknown>('POST', `${API_V1}/posts/preview`, {
      body: JSON.parse(wanted) as Record<string, unknown>,
      signal: controller.signal,
    })
      .then((data) => {
        if (previewForRef.current !== wanted) return;
        setPreview({ kind: 'ready', data: parsePreview(data) });
      })
      .catch((error: unknown) => {
        if (previewForRef.current !== wanted) return;
        // An abort is this component's own doing — the reader went back to the form, or closed
        // the dialog — and is not a failure to report to them.
        if (error instanceof DOMException && error.name === 'AbortError') return;
        // Named rather than swallowed. A panel that quietly showed nothing would read as "there is
        // nothing to say about this post", and the customer would press Publish believing they had
        // looked at it.
        setPreview({ kind: 'error', message: apiErrorMessage(error) });
      });
    return () => controller.abort();
  }, [phase]);

  // ── the publish, and the poll that follows it ──────────────────────────

  /**
   * Read the post once, to learn the approval the create response does not carry. Guarded on the
   * id, in case the dialog was reopened for another post meanwhile.
   */
  const readApprovalOnce = useCallback(async (postId: string) => {
    try {
      const data = await apiRequest<unknown>(
        'GET',
        `${API_V1}/posts/${encodeURIComponent(postId)}`,
      );
      const post = parsePost(data);
      if (post) setCreated((current) => (current === null || current.id === post.id ? post : current));
    } catch {
      /* An enrichment that failed leaves the panel as correct as it already was. */
    }
  }, []);

  const track = useCallback(
    async (postId: string) => {
      stopTracking();
      const tracker: Tracker = { cancelled: false, wake: null };
      trackerRef.current = tracker;
      const startedAt = Date.now();
      setPoll({ checks: 0, nextAt: null, lastError: null, startedAt });

      for (let attempt = 0; !tracker.cancelled; attempt += 1) {
        const wait = pollDelayMs(attempt);
        setPoll((state) => ({ ...state, nextAt: Date.now() + wait }));
        await sleep(wait, tracker);
        if (tracker.cancelled) return;

        try {
          const data = await apiRequest<unknown>('GET', `${API_V1}/posts/${encodeURIComponent(postId)}`);
          const post = parsePost(data);
          setPoll((state) => ({ ...state, checks: state.checks + 1, lastError: null }));
          if (post) {
            setCreated(post);
            if (pollingDone(post)) {
              setPhase('settled');
              return;
            }
          }
        } catch (error) {
          const message = apiErrorMessage(error);
          setPoll((state) => ({ ...state, checks: state.checks + 1, lastError: message }));
          // A dead connection or a 500 is worth another attempt on the next tick. A 404 or a
          // 401 will answer the same way forever, so the loop stops and says so.
          if (!isRetryable(error)) {
            setPhase('settled');
            return;
          }
        }

        if (Date.now() - startedAt >= POLL_CEILING_MS) {
          setStalled(true);
          setPhase('settled');
          return;
        }
      }
    },
    [stopTracking],
  );

  const publish = useCallback(async () => {
    const body = buildBody();
    if (!body) {
      setPhase('edit');
      return;
    }

    /*
      One key per body, held across retries; a changed body mints a new key.
    */
    const bodyJson = JSON.stringify(body);
    if (!submissionRef.current || submissionRef.current.bodyJson !== bodyJson) {
      submissionRef.current = { bodyJson, key: newIdempotencyKey() };
    }
    const key = submissionRef.current.key;

    setPhase('working');
    setStalled(false);
    setFormError(null);
    setPoll({ checks: 0, nextAt: null, lastError: null, startedAt: Date.now() });

    try {
      const data = await apiRequest<unknown>('POST', `${API_V1}/posts`, {
        body,
        idempotent: true,
        ...(key ? { idempotencyKey: key } : {}),
      });
      const post = parsePost(data);
      if (!post) {
        setPhase('review');
        setFormError(
          'Looptake accepted the post but did not return it. Open the post list before sending this again, so a second attempt cannot become a second post.',
        );
        return;
      }
      setCreated(post);
      onCreated(post.id);
      if (pollingDone(post)) {
        setPhase('settled');
        /*
          One read for `approvalStatus`, which the create response omits. Not awaited: it only
          enriches a panel that is already correct.
        */
        void readApprovalOnce(post.id);
        return;
      }
      void track(post.id);
    } catch (error) {
      setPhase('review');
      const base = apiErrorMessage(error);
      const conflict = error instanceof ApiError && error.type === 'conflict';
      setFormError(
        conflict
          ? `${base} The request key was reused with different fields, which means this exact post was already sent once. Open the post list and check before changing anything.`
          : `${base} Press Publish again to retry: the same request key goes with it, so this cannot become two posts.`,
      );
    }
  }, [buildBody, onCreated, readApprovalOnce, track]);

  /** Fills the caption from the suggestion's own post body, which the list shape omits. */
  const loadSuggestionCaption = useCallback(async () => {
    if (!suggestionId) return;
    setCaptionFetch({ busy: true, error: null });
    try {
      const data = await apiRequest<unknown>(
        'GET',
        `${API_V1}/generations/${encodeURIComponent(suggestionId)}`,
      );
      const body = readString(data, 'postCaption') ?? readString(data, 'caption') ?? '';
      const tags = field(data, 'hashtags');
      setCaption(body);
      if (Array.isArray(tags)) {
        setHashtagsRaw(tags.filter((t): t is string => typeof t === 'string').join(' '));
      }
      setCaptionFetch({ busy: false, error: null });
    } catch (error) {
      setCaptionFetch({ busy: false, error: apiErrorMessage(error) });
    }
  }, [suggestionId]);

  /* A changed selection changes which visibilities and destinations apply, so both reset. */
  const toggleAccount = useCallback((id: string) => {
    setCopyDraft(({ visibility, destination, ...rest }) => rest);
    setSelected((current) =>
      current.includes(id) ? current.filter((value) => value !== id) : [...current, id],
    );
  }, []);

  /*
    Where the publish got to, in words, derived once for the heading and the live region.
    These hooks sit above `if (!open) return null` so the hook count is stable.
  */
  const statusWord = created ? postStatusWord(created.status) : null;
  /* Derived from the polling constant rather than typed, so a change to the ceiling cannot leave
     the sentence describing the old one. */
  const ceilingMinutes = Math.round(POLL_CEILING_MS / 60_000);

  /*
    Whether this post is waiting on a person. `known: false` until the detail read lands; once
    known, it outranks the publish status in the heading.
  */
  const createdApproval = created ? approvalState(created.approval) : null;
  const createdApprovalWord = created ? approvalWord(created.approval) : null;

  /*
    Read off the post the API returned, not off `saveAsDraft`.
  */
  const createdIsHeld = created !== null && held(created);
  const outcomeHeading =
    phase === 'working'
      ? 'Working'
      : created && created.status === 'failed'
        ? 'Nothing published'
        : created && created.status === 'partial'
          ? 'Some accounts took it'
          : createdIsHeld
            ? 'Saved as a draft'
            : createdApproval === 'pending'
              ? 'Scheduled, and waiting on an approval'
              : created && created.status === 'scheduled'
                ? 'Scheduled'
                : 'Finished';

  const outcomeDetail =
    phase === 'working'
      ? 'The post exists. Looptake is watching the render and the publish so you do not have to reload.'
      : stalled
        ? `Looptake stopped checking after ${ceilingMinutes} minutes. The post keeps going on its own, and the button below opens it.`
        : createdIsHeld
          ? 'Nothing has been sent to any account. It is in your posts list, where you can finish it and press Publish whenever you are ready.'
          : createdApproval === 'pending'
            ? 'It is in the calendar at its time and it will not publish until somebody with approval rights releases it. Nothing fails and nothing warns if that does not happen.'
            : (statusWord?.meaning ?? 'The post reached a final state.');

  /*
    Focus moves once per publish, when the review panel unmounts. Not repeated when the poll
    settles; the live region announces that.
  */
  useEffect(() => {
    if (!open || phase === 'edit' || phase === 'review') {
      movedForPublishRef.current = false;
      setAnnouncement('');
      return;
    }
    setAnnouncement(`${outcomeHeading}. ${outcomeDetail}`);
    if (movedForPublishRef.current) return;
    movedForPublishRef.current = true;
    queueMicrotask(() => progressRef.current?.focus());
  }, [open, phase, outcomeHeading, outcomeDetail]);

  if (!open) return null;

  // ── the parts ──────────────────────────────────────────────────────────

  const errorFor = (key: string): string | undefined => fieldErrors[key];
  const describe = (key: string): string | undefined => (fieldErrors[key] ? `${ids}-${key}-msg` : undefined);

  const slotSentence =
    schedule === 'asap'
      ? 'As soon as the render is finished.'
      : scheduledInstant
        ? `${formatStamp(scheduledInstant.toISOString(), zone) ?? ''} in ${zone}.`
        : 'Not a valid time yet.';
  /*
    A held draft keeps its slot, so the review panel shows both the slot and that it is held.
  */
  const whenSentence = saveAsDraft
    ? schedule === 'asap'
      ? 'Nothing. It is saved as a draft until you publish it.'
      : `Nothing yet. It is saved as a draft, and publishing it sends it at ${slotSentence.replace(/\.$/, '')}.`
    : slotSentence;

  const renderWord = created?.renderStatus ? renderStatusWord(created.renderStatus) : null;
  const secondsToNext =
    poll.nextAt === null ? null : Math.max(0, Math.round((poll.nextAt - now) / 1_000));
  const secondsElapsed = poll.startedAt === 0 ? 0 : Math.max(0, Math.round((now - poll.startedAt) / 1_000));
  /* Derived from the polling constant rather than typed, so a change to the backoff cannot leave
     the sentence describing the old one. `ceilingMinutes` is the same idea and lives above the
     early return, next to the sentence that reads it. */
  const capSeconds = Math.round(POLL_CAP_MS / 1_000);

  return (
    <dialog
      className="lt-modal"
      ref={dialogRef}
      aria-labelledby={`${ids}-title`}
      onClose={handleClosed}
    >
      <div className="lt-modal-head">
        <h2 className="lt-modal-title" id={`${ids}-title`} ref={titleRef} tabIndex={-1}>
          New post
        </h2>
        <button className="lt-btn lt-btn-ghost lt-btn-sm" type="button" onClick={requestClose}>
          Close
        </button>
      </div>

      {/* Present from the first render, so text changes are announced. */}
      <p className="lt-sr-only" role="status" aria-live="polite">
        {announcement}
      </p>

      {phase === 'edit' && (
        <form className="lt-modal-body" onSubmit={onReview} noValidate>
          {formError && (
            <p className="lt-alert" id={`${ids}-error`} ref={alertRef} tabIndex={-1} role="alert">
              {formError}
            </p>
          )}

          {/* ── source ── */}
          <section className="lt-comp-section" aria-labelledby={`${ids}-src`}>
            <h3 className="lt-comp-heading" id={`${ids}-src`}>
              1. What goes in the post
            </h3>
            <p className="lt-comp-note lt-dim">
              One source per post. If you send more than one, Looptake reads them in this order and
              the first wins.
            </p>

            <fieldset className="lt-choices">
              <legend className="lt-sr-only">Content source</legend>
              {SOURCES.map((entry) => (
                <label className="lt-choice" key={entry.id}>
                  <input
                    type="radio"
                    name={`${ids}-source`}
                    value={entry.id}
                    checked={source === entry.id}
                    onChange={() => setSource(entry.id)}
                  />
                  <span>
                    <span className="lt-choice-label">{entry.label}</span>
                    <span className="lt-choice-hint lt-faint">{entry.hint}</span>
                  </span>
                </label>
              ))}
            </fieldset>

            {errorFor('source') && (
              <p className="lt-field-msg" id={`${ids}-source-msg`}>
                {errorFor('source')}
              </p>
            )}

            {source === 'suggestion' && (
              <div className="lt-comp-panel">
                {suggestions.kind === 'loading' && (
                  <p className="lt-comp-loading" role="status">
                    <span className="lt-skel lt-skel-line" aria-hidden="true" />
                    <span className="lt-skel lt-skel-line" aria-hidden="true" />
                    Reading the suggestions waiting for review.
                  </p>
                )}

                {suggestions.kind === 'error' && (
                  <div className="lt-alert" role="alert">
                    <p>{suggestions.message}</p>
                    {suggestions.signIn ? (
                      <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/sign-in">
                        Sign in
                      </a>
                    ) : (
                      <button
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        type="button"
                        onClick={() => setSuggestionsToken((n) => n + 1)}
                      >
                        Try again
                      </button>
                    )}
                  </div>
                )}

                {suggestions.kind === 'ready' && suggestions.data.length === 0 && (
                  <p className="lt-comp-empty lt-dim">
                    No suggestions are waiting. Generate a batch in{' '}
                    <a href="/app/turbo">Turbo</a>, or switch this post to a content id or your own
                    media above.
                  </p>
                )}

                {suggestions.kind === 'ready' && suggestions.data.length > 0 && (
                  <>
                    <ul className="lt-pick-list">
                      {suggestions.data.map((item) => (
                        <li key={item.id}>
                          <label className="lt-pick">
                            <input
                              type="radio"
                              name={`${ids}-suggestion`}
                              value={item.id}
                              checked={suggestionId === item.id}
                              onChange={() => setSuggestionId(item.id)}
                            />
                            <span className="lt-pick-body">
                              <span className="lt-pick-caption">{item.caption}</span>
                              <span className="lt-pick-meta lt-label lt-faint">
                                {formatName(item.format) ?? 'Format not named'}
                                {item.score !== null && (
                                  <>
                                    <span aria-hidden="true"> · </span>
                                    <span className="lt-num">hook score {item.score}</span>
                                  </>
                                )}
                              </span>
                            </span>
                          </label>
                        </li>
                      ))}
                    </ul>
                    <p className="lt-comp-note lt-faint">
                      Leave the caption empty further down and the suggestion posts with the body
                      it was written with.
                    </p>
                    <div className="lt-cluster">
                      <button
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        type="button"
                        onClick={() => void loadSuggestionCaption()}
                        disabled={!suggestionId || captionFetch.busy}
                      >
                        {captionFetch.busy ? 'Loading the caption' : 'Load its caption to edit'}
                      </button>
                      {captionFetch.error && <span className="lt-field-msg">{captionFetch.error}</span>}
                    </div>
                  </>
                )}
              </div>
            )}

            {source === 'content' && (
              <div className="lt-field lt-comp-panel">
                <label htmlFor={`${ids}-content`}>Content id</label>
                <input
                  className="lt-input lt-mono"
                  id={`${ids}-content`}
                  value={contentId}
                  onChange={(event) => setContentId(event.target.value)}
                  placeholder="c02119cb-ed7a-40ed-87fe-c18edc1fa1a2"
                  spellCheck={false}
                  autoComplete="off"
                  aria-invalid={errorFor('source') ? true : undefined}
                  aria-describedby={describe('source')}
                />
                <p className="lt-field-hint lt-faint">
                  A studio piece still rendering is fine. The post waits for the render and
                  publishes when it is ready.
                </p>
              </div>
            )}

            {source === 'media' && (
              <div className="lt-comp-panel lt-stack">
                <div className="lt-field">
                  <label htmlFor={`${ids}-video`}>Video address</label>
                  <input
                    className="lt-input lt-mono"
                    id={`${ids}-video`}
                    type="url"
                    inputMode="url"
                    value={videoUrl}
                    onChange={(event) => setVideoUrl(event.target.value)}
                    placeholder="https://cdn.example.com/clip.mp4"
                    spellCheck={false}
                    autoComplete="off"
                    aria-invalid={errorFor('source') ? true : undefined}
                    aria-describedby={describe('source')}
                  />
                </div>
                <div className="lt-field">
                  <label htmlFor={`${ids}-thumb`}>
                    Cover frame <span className="lt-faint">(optional)</span>
                  </label>
                  <input
                    className="lt-input lt-mono"
                    id={`${ids}-thumb`}
                    type="url"
                    inputMode="url"
                    value={thumbnailUrl}
                    onChange={(event) => setThumbnailUrl(event.target.value)}
                    placeholder="https://cdn.example.com/cover.jpg"
                    spellCheck={false}
                    autoComplete="off"
                    aria-invalid={errorFor('thumbnail') ? true : undefined}
                    aria-describedby={describe('thumbnail')}
                  />
                  {errorFor('thumbnail') && (
                    <p className="lt-field-msg" id={`${ids}-thumbnail-msg`}>
                      {errorFor('thumbnail')}
                    </p>
                  )}
                  <p className="lt-field-hint lt-faint">Read only alongside a video address.</p>
                </div>
                <div className="lt-field">
                  <label htmlFor={`${ids}-images`}>Image addresses, one per line</label>
                  <textarea
                    className="lt-input lt-mono lt-comp-images"
                    id={`${ids}-images`}
                    value={imagesRaw}
                    onChange={(event) => setImagesRaw(event.target.value)}
                    placeholder={'https://cdn.example.com/1.jpg\nhttps://cdn.example.com/2.jpg'}
                    spellCheck={false}
                  />
                  <p className="lt-field-hint lt-faint">
                    Used only when there is no video address. Images publish as a slideshow.
                  </p>
                </div>
              </div>
            )}
          </section>

          {/* ── accounts ── */}
          <section className="lt-comp-section" aria-labelledby={`${ids}-acc`}>
            <h3 className="lt-comp-heading" id={`${ids}-acc`}>
              2. Where it publishes
            </h3>

            <ViceVoxPrompt surface="composer" />

            {accounts.kind === 'loading' && (
              <p className="lt-comp-loading" role="status">
                <span className="lt-skel lt-skel-line" aria-hidden="true" />
                <span className="lt-skel lt-skel-line" aria-hidden="true" />
                Reading your connected accounts.
              </p>
            )}

            {accounts.kind === 'error' && (
              <div className="lt-alert" role="alert">
                <p>{accounts.message}</p>
                {accounts.signIn ? (
                  <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/sign-in">
                    Sign in
                  </a>
                ) : (
                  <button
                    className="lt-btn lt-btn-quiet lt-btn-sm"
                    type="button"
                    onClick={() => setAccountsToken((n) => n + 1)}
                  >
                    Try again
                  </button>
                )}
              </div>
            )}

            {accounts.kind === 'ready' && accountList.length === 0 && <AddAccountsLine />}

            {accounts.kind === 'ready' && accountList.length > 0 && (
              <fieldset
                className="lt-acc-group"
                aria-describedby={errorFor('accounts') ? `${ids}-accounts-msg` : undefined}
              >
                <legend className="lt-acc-legend">ViceVox accounts</legend>
                {accountList.map((account) => (
                  <label className="lt-acc" key={account.id}>
                    <input
                      type="checkbox"
                      checked={selected.includes(account.id)}
                      onChange={() => toggleAccount(account.id)}
                    />
                    <span className="lt-acc-body">
                      <span className="lt-acc-handle">
                        {account.network && <PlatformIcon platform={account.network} />}
                        {account.handle}
                      </span>
                      <span className="lt-acc-meta lt-label lt-faint">
                        {account.network ? socialPlatformName(account.network) : account.displayName ?? 'No display name'}
                        <span aria-hidden="true"> · </span>
                        {account.status === 'connected'
                          ? 'Connected'
                          : 'Not connected. A post to this account fails at publish time.'}
                      </span>
                    </span>
                  </label>
                ))}
                {chosen.length > 0 && (
                  <PublicationFields
                    networks={chosenNetworkNames}
                    draft={copyDraft}
                    onChange={(change) => setCopyDraft((current) => ({ ...current, ...change }))}
                  />
                )}
              </fieldset>
            )}

            {errorFor('accounts') && (
              <p className="lt-field-msg" id={`${ids}-accounts-msg`}>
                {errorFor('accounts')}
              </p>
            )}
          </section>

          {/* ── declarations ──
              Its own numbered step, drawn in every state so step numbers do not skip and an
              Instagram-only post shows why nothing is asked. */}
          <section className="lt-comp-section" aria-labelledby={`${ids}-decl`}>
            <h3 className="lt-comp-heading" id={`${ids}-decl`}>
              3. What you are declaring
            </h3>
            <p className="lt-comp-note lt-dim">
              Statements the networks ask of the account holder. ViceVox passes on what you state,
              and nothing when you state nothing.
            </p>
            <DeclarationFields
              state={declarations}
              setState={setDeclarations}
              chosen={chosenNetworks}
              idPrefix={`${ids}-decl`}
              problem={errorFor('declarations') ?? null}
              aiProblem={errorFor('aiGenerated') ?? null}
              syntheticProblem={errorFor('containsSyntheticMedia') ?? null}
            />
          </section>

          {/* ── when ── */}
          <section className="lt-comp-section" aria-labelledby={`${ids}-when`}>
            <h3 className="lt-comp-heading" id={`${ids}-when`}>
              4. When
            </h3>

            <fieldset className="lt-choices lt-choices-row">
              <legend className="lt-sr-only">Schedule</legend>
              <label className="lt-choice">
                <input
                  type="radio"
                  name={`${ids}-when`}
                  checked={schedule === 'asap'}
                  onChange={() => setSchedule('asap')}
                />
                <span>
                  <span className="lt-choice-label">As soon as it is ready</span>
                  <span className="lt-choice-hint lt-faint">Publishes the moment the render finishes.</span>
                </span>
              </label>
              <label className="lt-choice">
                <input
                  type="radio"
                  name={`${ids}-when`}
                  checked={schedule === 'scheduled'}
                  onChange={() => setSchedule('scheduled')}
                />
                <span>
                  <span className="lt-choice-label">At a time I pick</span>
                  <span className="lt-choice-hint lt-faint">Cancellable right up until it publishes.</span>
                </span>
              </label>
            </fieldset>

            <label className="lt-choice lt-choice-block">
              <input
                type="checkbox"
                checked={saveAsDraft}
                onChange={(event) => setSaveAsDraft(event.target.checked)}
              />
              <span>
                <span className="lt-choice-label">Save it as a draft for now</span>
                <span className="lt-choice-hint lt-faint">
                  {schedule === 'asap'
                    ? 'Nothing publishes it until you press Publish on the post. Come back and finish it whenever.'
                    : 'Nothing publishes it until you press Publish on the post, and it then goes out at the time above.'}
                </span>
              </span>
            </label>

            {schedule === 'scheduled' && (
              <div className="lt-when-row">
                <div className="lt-field">
                  <label htmlFor={`${ids}-date`}>Day</label>
                  <input
                    className="lt-input lt-num"
                    id={`${ids}-date`}
                    type="date"
                    value={date}
                    onChange={(event) => setDate(event.target.value)}
                    aria-invalid={errorFor('when') ? true : undefined}
                    aria-describedby={describe('when')}
                  />
                </div>
                <div className="lt-field">
                  <label htmlFor={`${ids}-time`}>Time</label>
                  <input
                    className="lt-input lt-num"
                    id={`${ids}-time`}
                    type="time"
                    value={time}
                    onChange={(event) => setTime(event.target.value)}
                    aria-invalid={errorFor('when') ? true : undefined}
                    aria-describedby={describe('when')}
                  />
                </div>
                <div className="lt-field lt-when-zone">
                  <label htmlFor={`${ids}-zone`}>Timezone</label>
                  <select
                    className="lt-input"
                    id={`${ids}-zone`}
                    value={zone}
                    onChange={(event) => setZone(event.target.value)}
                  >
                    {/*
                      The post's own zone, when the picker list lacks it (the Intl list omits
                      aliases like `US/Pacific`). Without it the `<select>` would show the first
                      option instead.
                    */}
                    {knownTimeZones().includes(zone) ? null : (
                      <option value={zone} key={zone}>
                        {zone}
                      </option>
                    )}
                    {knownTimeZones().map((name) => (
                      <option value={name} key={name}>
                        {name}
                      </option>
                    ))}
                  </select>
                </div>
              </div>
            )}

            {errorFor('when') && (
              <p className="lt-field-msg" id={`${ids}-when-msg`}>
                {errorFor('when')}
              </p>
            )}

            <p className="lt-comp-note lt-dim" aria-live="polite">
              {whenSentence}
            </p>
          </section>

          {/* ── words ── */}
          <section className="lt-comp-section" aria-labelledby={`${ids}-words`}>
            <h3 className="lt-comp-heading" id={`${ids}-words`}>
              5. Caption and hashtags
            </h3>

            <div className="lt-field">
              <label htmlFor={`${ids}-caption`}>
                Caption <span className="lt-faint">(optional)</span>
              </label>
              <textarea
                className="lt-input lt-comp-caption"
                id={`${ids}-caption`}
                value={caption}
                onChange={(event) => setCaption(event.target.value)}
                aria-invalid={errorFor('caption') ? true : undefined}
                aria-describedby={`${ids}-counts${errorFor('caption') ? ` ${ids}-caption-msg` : ''}`}
              />
              {errorFor('caption') && (
                <p className="lt-field-msg" id={`${ids}-caption-msg`}>
                  {errorFor('caption')}
                </p>
              )}
              <p className="lt-field-hint lt-faint">
                Left empty, the post uses the body the suggestion or the content piece already
                carries.
              </p>
            </div>

            <div className="lt-field">
              <label htmlFor={`${ids}-hashtags`}>Hashtags</label>
              <input
                className="lt-input"
                id={`${ids}-hashtags`}
                value={hashtagsRaw}
                onChange={(event) => setHashtagsRaw(event.target.value)}
                placeholder="retail inventory smallbusiness"
                aria-invalid={errorFor('hashtags') ? true : undefined}
                aria-describedby={errorFor('hashtags') ? `${ids}-hashtags-msg` : undefined}
              />
              {errorFor('hashtags') && (
                <p className="lt-field-msg" id={`${ids}-hashtags-msg`}>
                  {errorFor('hashtags')}
                </p>
              )}
              <p className="lt-field-hint lt-faint">
                Separated by spaces or commas. The hash is added for you:{' '}
                {hashtags.length > 0 ? hashtags.join(' ') : 'nothing yet'}
              </p>
            </div>

            {/* The post's own words for its ViceVox accounts. One block covers every account. */}
            {chosen.length > 0 && (
              <div className="lt-comp-perplatform">
                <div className="lt-comp-perplatform-row">
                  <label className="lt-choice" htmlFor={`${ids}-copy`}>
                    <input
                      checked={copyDraft.enabled}
                      id={`${ids}-copy`}
                      onChange={(event) => setCopyEnabled(event.target.checked)}
                      type="checkbox"
                    />
                    <span>Write separately for these accounts</span>
                  </label>
                  {copyDraft.enabled && (
                    <div className="lt-comp-perplatform-fields">
                      <div className="lt-field">
                        <label htmlFor={`${ids}-copy-caption`}>Their caption</label>
                        <textarea
                          aria-describedby={errorFor('copy') ? `${ids}-copy-msg` : undefined}
                          aria-invalid={errorFor('copy') ? true : undefined}
                          className="lt-input lt-comp-caption"
                          id={`${ids}-copy-caption`}
                          onChange={(event) => setCopyField('caption', event.target.value)}
                          value={copyDraft.caption ?? ''}
                        />
                      </div>
                      <div className="lt-field">
                        <label htmlFor={`${ids}-copy-hashtags`}>Their hashtags</label>
                        <input
                          className="lt-input"
                          id={`${ids}-copy-hashtags`}
                          onChange={(event) => setCopyField('hashtags', event.target.value)}
                          placeholder="retail inventory"
                          value={copyDraft.hashtags ?? ''}
                        />
                      </div>
                      <div className="lt-field">
                        <label htmlFor={`${ids}-copy-title`}>Title</label>
                        <input
                          className="lt-input"
                          id={`${ids}-copy-title`}
                          onChange={(event) => setCopyField('title', event.target.value)}
                          value={copyDraft.title ?? ''}
                        />
                        <p className="lt-field-hint lt-faint">
                          For YouTube, Pinterest and Reddit. Left empty, the title is the first
                          line of the caption.
                        </p>
                      </div>
                      {errorFor('copy') && (
                        <p className="lt-field-msg" id={`${ids}-copy-msg`}>
                          {errorFor('copy')}
                        </p>
                      )}
                    </div>
                  )}
                </div>
              </div>
            )}

            <div className="lt-counts" id={`${ids}-counts`} aria-live="polite">
              <p className="lt-label lt-faint">
                {chosen.length > 0
                  ? 'Counted as each network counts it, on the words its accounts receive.'
                  : 'All three limits, until accounts are chosen. Counted as each network counts it.'}
              </p>
              <ul className="lt-count-list">
                {fits.map((fit) => (
                  <li className={fit.fits ? 'lt-count' : 'lt-count lt-count-over'} key={fit.platform.id}>
                    <PlatformIcon platform={fit.platform.id} />
                    <span className="lt-count-name">{fit.platform.name}</span>
                    <span className="lt-num lt-count-value">
                      {count(fit.units)} / {count(fit.maxUnits)}
                    </span>
                    <span className="lt-count-word">
                      {fit.overUnits > 0
                        ? `${count(fit.overUnits)} over`
                        : fit.overHashtags > 0
                          ? `${fit.overHashtags} hashtags over`
                          : 'Fits'}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          </section>

          <div className="lt-modal-foot">
            <button className="lt-btn lt-btn-quiet" type="button" onClick={requestClose}>
              Discard
            </button>
            {!readOnlySeat && (
              <button className="lt-btn lt-btn-primary" type="submit" aria-describedby={`${ids}-review-note`}>
                Review before publishing
              </button>
            )}
          </div>
          <p className="lt-label lt-faint lt-comp-foot-note" id={`${ids}-review-note`}>
            {readOnlySeat
              ? 'Your role can view, approve and comment, but cannot create posts.'
              : 'Nothing is sent yet. The next screen names every account and the exact time.'}
          </p>
        </form>
      )}

      {phase === 'review' && (
        <div className="lt-modal-body">
          {formError && (
            <p className="lt-alert" ref={alertRef} tabIndex={-1} role="alert">
              {formError}
            </p>
          )}

          <h3 className="lt-comp-heading" ref={reviewRef} tabIndex={-1}>
            Check this before it goes out
          </h3>

          {/*
            Shown only to contributors, whose posts always wait for approval. Other seats depend on
            a workspace setting the browser cannot read.
          */}
          {alwaysWaits && (
            <div className="lt-alert" role="note">
              <p>
                <strong>This will wait for an approval before it publishes.</strong> Everything a
                contributor schedules does, whatever the workspace is set to, so the time below is
                when it becomes eligible to go out rather than when it goes out.
              </p>
              <p>
                It stays in the calendar either way. If it is refused you will see the reason on the
                post, and re-opening it takes somebody who can approve: you cannot undo a refusal on
                your own.
              </p>
            </div>
          )}

          <dl className="lt-review">
            <div>
              <dt>Source</dt>
              <dd className="lt-mono">
                {source === 'suggestion' && `suggestionId ${suggestionId}`}
                {source === 'content' && `contentId ${contentId.trim()}`}
                {source === 'media' && (videoUrl.trim() ? 'your video' : 'your images')}
              </dd>
            </div>
            <div>
              <dt>Accounts</dt>
              <dd>
                <ul className="lt-review-accounts">
                  {chosen.map((account) => (
                    <li key={account.id}>
                      {account.network && <PlatformIcon platform={account.network} />}
                      <span>
                        {account.handle}{' '}
                        <span className="lt-faint">
                          ({account.network ? socialPlatformName(account.network) : VICEVOX.name})
                        </span>
                      </span>
                      {account.status !== 'connected' && (
                        <span className="lt-badge lt-badge-warn">Not connected</span>
                      )}
                    </li>
                  ))}
                </ul>
              </dd>
            </div>
            <div>
              <dt>When</dt>
              <dd>{whenSentence}</dd>
            </div>
            {/* Named on the confirmation screen and not only in the form, because this is the one
                thing on the request that is a statement in the customer's name. A review panel
                that lists the accounts and the instant and stays quiet about what was declared
                about their audience is reviewing the easy half. */}
            {(declarationDemanded || tiktokDisclosures || aiLabelAsked || syntheticAsked) && (
              <div>
                <dt>Declared</dt>
                <dd>
                  <ul className="lt-review-accounts">
                    {declarationDemanded && (
                      <li>Made for kids: {statedWord(declarations.madeForKids)}</li>
                    )}
                    {syntheticAsked && (
                      <li>
                        Synthetic or altered media (YouTube):{' '}
                        {statedWord(declarations.containsSyntheticMedia)}
                      </li>
                    )}
                    {aiLabelAsked && (
                      <li>AI-generated: {statedWord(declarations.aiGenerated)}</li>
                    )}
                    {tiktokDisclosures && (
                      <>
                        <li>Paid partnership: {statedWord(declarations.brandedContent)}</li>
                        <li>Promotes your own business: {statedWord(declarations.brandOrganic)}</li>
                      </>
                    )}
                  </ul>
                </dd>
              </div>
            )}
            {/* What each account receives, from `POST /posts/preview`. */}
            <div>
              <dt>Each account gets</dt>
              <dd>
                {preview === null || preview.kind === 'loading' ? (
                  <span className="lt-faint">Reading what each account will receive…</span>
                ) : preview.kind === 'error' ? (
                  <span className="lt-review-caption">
                    Looptake could not read the preview: {preview.message} The post below is still the
                    one that will be sent; what could not be shown is what each account receives.
                  </span>
                ) : (
                  <ul className="lt-preview-list">
                    {preview.data.targets.map((target) => {
                      const account = chosen.find((row) => row.id === target.accountId);
                      return (
                        <li className="lt-preview" key={target.accountId}>
                          <p className="lt-preview-head">
                            {account?.network && <NetworkMark network={account.network} />}
                            <span>{account ? account.handle : target.accountId}</span>
                          </p>
                          {target.refusal && (
                            <p className="lt-preview-refusal">{target.refusal.message}</p>
                          )}
                          {target.bodyText === '' ? (
                            <p className="lt-faint">
                              No words are sent. This post has an empty caption, so the platform
                              receives the video alone.
                            </p>
                          ) : (
                            <span className="lt-review-caption">{target.bodyText}</span>
                          )}
                          {target.title !== null && (
                            <p className="lt-preview-note">
                              Title: <span className="lt-mono">{target.title}</span>
                            </p>
                          )}
                          {target.declarations.length > 0 && (
                            <p className="lt-preview-note">
                              {target.declarations
                                .map(
                                  (entry) =>
                                    `${DECLARATION_WORDS[entry.field] ?? entry.field}: ${statedWord(entry.stated)}`,
                                )
                                .join(' · ')}
                            </p>
                          )}
                          {target.interaction && (
                            <p className="lt-preview-note">
                              Comments {target.interaction.disableComment ? 'off' : 'on'} · Duets{' '}
                              {target.interaction.disableDuet ? 'off' : 'on'} · Stitches{' '}
                              {target.interaction.disableStitch ? 'off' : 'on'}
                            </p>
                          )}
                          <p className="lt-preview-note lt-faint">
                            Visibility {target.privacy}.{' '}
                            {typeof target.coverMs === 'number'
                              ? `The cover is the poster frame, at ${(target.coverMs / 1000).toFixed(1)} s.`
                              : 'This platform picks its own cover frame.'}
                          </p>
                        </li>
                      );
                    })}
                    {!preview.data.measured && (
                      <li className="lt-preview-note lt-faint">
                        The video has not been measured yet, so its length and shape have not been
                        checked against these platforms. That happens once the file is ours, before
                        anything publishes.
                      </li>
                    )}
                  </ul>
                )}
              </dd>
            </div>
            <div>
              <dt>Cost</dt>
              <dd>
                nothing of the plan. Publishing and Turbo renders are free. A Studio format uses the plan when the content is accepted, which
                has already happened by the time it reaches this dialog.
              </dd>
            </div>
          </dl>

          <p className={saveAsDraft ? 'lt-callout' : 'lt-callout lt-callout-warn'}>
            {/*
              The draft arm comes first and is not a warning: nothing reaches an audience.
            */}
            {saveAsDraft
              ? 'Nothing is published. This is saved as a draft, and only publishing it from the posts list sends it to any account.'
              : schedule === 'asap'
                ? 'This publishes to a real audience under your brand as soon as the render finishes. Looptake cannot take a published post back; only the network can.'
                : 'This is cancellable until the first account starts uploading. After that, Looptake cannot take it back; only the network can.'}
          </p>

          <div className="lt-modal-foot">
            <button className="lt-btn lt-btn-quiet" type="button" onClick={() => setPhase('edit')}>
              Back to the form
            </button>
            <button className="lt-btn lt-btn-primary" type="button" onClick={() => void publish()}>
              {saveAsDraft
                ? 'Save as a draft'
                : schedule === 'asap'
                  ? `Publish now to ${chosen.length} account${chosen.length === 1 ? '' : 's'}`
                  : `Schedule for ${chosen.length} account${chosen.length === 1 ? '' : 's'}`}
            </button>
          </div>
          <p className="lt-label lt-faint lt-comp-foot-note">
            If this fails, press the button again. The same request key goes with the retry, so
            Looptake replays the first answer instead of publishing twice.
          </p>
        </div>
      )}

      {(phase === 'working' || phase === 'settled') && (
        <div className="lt-modal-body">
          <div className="lt-progress">
            <svg className="lt-progress-loop" viewBox="0 0 88 88" aria-hidden="true">
              <circle cx="44" cy="44" r="42" className="lt-progress-track" />
              {phase === 'working' && <circle cx="44" cy="44" r="42" className="lt-loop-path lt-progress-mark" />}
            </svg>
            <div className="lt-progress-words">
              {/* Focusable so the press that started the publish has somewhere to land. It is not
                  a live region: the sr-only one at the top of the dialog does the announcing, and
                  two regions saying the same thing say it twice. */}
              <h3 className="lt-comp-heading" ref={progressRef} tabIndex={-1}>
                {outcomeHeading}
              </h3>
              <p className="lt-dim">{outcomeDetail}</p>
              {createdApprovalWord && createdApproval !== null && (
                <p className="lt-dim">
                  <span className={badgeClass(createdApprovalWord.tone)}>
                    {createdApprovalWord.label}
                  </span>{' '}
                  {createdApproval === 'pending' ? (
                    <>
                      Whoever can approve sees it in the{' '}
                      <a href="/app/approvals">approval queue</a>. No API key can release it: a
                      decision has to name a person, so this cannot be scripted.
                    </>
                  ) : (
                    createdApprovalWord.meaning
                  )}
                </p>
              )}
            </div>
          </div>

          <ol className="lt-stages">
            <li className="lt-stage lt-stage-done">
              <span className="lt-stage-name">Post created</span>
              <span className="lt-mono lt-stage-detail">{created?.id ?? 'no id returned'}</span>
            </li>
            <li className={`lt-stage ${renderWord?.tone === 'good' ? 'lt-stage-done' : ''}`}>
              <span className="lt-stage-name">Render</span>
              <span className="lt-stage-detail">
                {renderWord ? `${renderWord.label}. ${renderWord.meaning}` : 'No render needed for this source.'}
              </span>
            </li>
            <li className="lt-stage">
              <span className="lt-stage-name">Publish</span>
              <span className="lt-stage-detail">
                {statusWord ? `${statusWord.label}. ${statusWord.meaning}` : 'Waiting.'}
              </span>
            </li>
          </ol>

          {created && created.targets.length > 0 && (
            <ul className="lt-target-list">
              {created.targets.map((target, index) => {
                const word = targetStatusWord(target.status);
                return (
                  <li className="lt-target" key={`${target.accountId ?? 'target'}-${index}`}>
                    <span className="lt-target-head">
                      {target.vicevoxPlatform && <PlatformIcon platform={target.vicevoxPlatform} />}
                      <span>{target.networkName}</span>
                      <span className={badgeClass(word.tone)}>{word.label}</span>
                    </span>
                    {target.postUrl && (
                      <a href={target.postUrl} rel="noreferrer noopener" target="_blank">
                        Open the post on {target.networkName}
                      </a>
                    )}
                    {target.error && <span className="lt-target-error">{target.error}</span>}
                  </li>
                );
              })}
            </ul>
          )}

          {phase === 'working' && (
            /*
              A readout, not a live region: the outcome is announced by the region at the top.
            */
            <div className="lt-poll">
              <p className="lt-label">
                <span className="lt-num">{poll.checks}</span> check
                {poll.checks === 1 ? '' : 's'} in <span className="lt-num">{secondsElapsed}</span>s
                {secondsToNext !== null && (
                  <>
                    <span aria-hidden="true"> · </span>next in{' '}
                    <span className="lt-num">{secondsToNext}</span>s
                  </>
                )}
                <span aria-hidden="true"> · </span>the wait doubles up to{' '}
                <span className="lt-num">{capSeconds}</span>s and stops growing there
              </p>
              {poll.lastError && (
                <p className="lt-label lt-poll-error">
                  The last check failed: {poll.lastError} Looptake will try again.
                </p>
              )}
              <div className="lt-cluster">
                <button
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  type="button"
                  onClick={() => trackerRef.current?.wake?.()}
                >
                  Check now
                </button>
                <button
                  className="lt-btn lt-btn-ghost lt-btn-sm"
                  type="button"
                  onClick={() => {
                    stopTracking();
                    setPhase('settled');
                  }}
                >
                  Stop checking
                </button>
              </div>
            </div>
          )}

          {phase === 'settled' && poll.lastError && (
            <p className="lt-alert" role="alert">
              The last check failed: {poll.lastError}
            </p>
          )}

          <div className="lt-modal-foot">
            {created && (
              <a className="lt-btn lt-btn-quiet" href={`/app/posts?post=${encodeURIComponent(created.id)}`}>
                Open it in the post list
              </a>
            )}
            <button className="lt-btn lt-btn-primary" type="button" onClick={requestClose}>
              Done
            </button>
          </div>
          <p className="lt-label lt-faint lt-comp-foot-note">
            Closing this is safe. The post is on the server and the screen behind reloads when you
            leave.
          </p>
        </div>
      )}
    </dialog>
  );
}

/** The way to the account choice, when ViceVox is connected (or its status is unknown). */
function AddAccountsLine() {
  const { data } = useViceVoxStatus();
  if (data !== null && data.connection === null) return null;
  return (
    <p className="lt-comp-empty lt-dim">
      Add ViceVox accounts to this workspace on the <a href={withCurrentWorkspace('/app/accounts')}>Accounts page</a>{' '}
      to publish.
    </p>
  );
}
