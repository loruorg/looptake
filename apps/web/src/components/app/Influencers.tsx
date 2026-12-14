/**
 * Influencers: the character library and the videos rendered from it.
 *
 * Creating a character uses a flat share of the plan and a video uses a share per second, so the
 * share is on screen before the click and follows the duration. Prices come from `data/plans.ts`;
 * the API turns them into a share of the month. The CSP allows images and media only from this site and the CDN, so
 * characters show a monogram and renders open in a tab.
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { FormEvent, RefObject } from 'react';
import { API_V1, apiErrorMessage, apiRequest, field } from '../../lib/api';
import { currentWorkspaceId, withWorkspace } from '../../lib/workspace';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { socialPlatformName } from '../../data/platforms';
import { Empty, Failed, Loading, Working } from './ScreenState';
import Confirm from './Confirm';
import { useLoad } from './useLoad';
import { bool, list, num, rows, str, strings } from './parse';
import { dateLabel, initials, int, qs } from './format';
import { MAX_INFLUENCERS, MAX_SCRIPT_CHARACTERS, TEAM_LIMITS, unitUsd } from '../../data/plans';
import { isUsedUp, parseUsage, usageLine } from '../../lib/usage';
import type { Usage } from '../../lib/usage';
import ShareNote from './ShareNote';
import { RunVerifyPrompt } from './VerifyPrompt';
import { flatItems } from './useShare';
import { SPEAKING_RATE_WPM, scriptSeconds } from '../../data/tools';

/** What creating a character uses of the plan: one preview. */
const PREVIEW_ITEMS = flatItems('influencer_preview', unitUsd('influencer_preview'));
/** The provider's price of one second of influencer video. */
const SECOND_USD = unitUsd('influencer_video_per_second');

/** The duration control's range in seconds. The API takes any integer; the slider takes these. */
const MIN_DURATION = 5;
const MAX_DURATION = 60;
const DEFAULT_DURATION = 15;

const LIST_LIMIT = 24;
const VIDEO_LIMIT = 12;

/** How long typing pauses before the list is asked again. */
const SEARCH_DEBOUNCE_MS = 350;

/** A render is a queue position and a synthesis pass. Four seconds apart, for eight minutes. */
const POLL_INTERVAL_MS = 4_000;
const POLL_MAX_ATTEMPTS = 120;

/** Suggestions, not a closed set: the API takes any BCP 47 tag. */
const LANGUAGES = [
  'en',
  'en-GB',
  'es',
  'pt-BR',
  'fr',
  'de',
  'it',
  'nl',
  'pl',
  'sv',
  'tr',
  'ar',
  'hi',
  'ja',
  'ko',
  'zh',
] as const;

/** The two mode values the API's own examples show. Anything else is accepted as free text. */
const MODES = ['studio', 'ugc'] as const;

const GENDERS = ['female', 'male', 'non-binary'] as const;

/**
 * The consent states, as a person reads them. `unrecorded` is a null `consentStatus` (a character
 * from before consent was recorded), which still renders.
 */
const CONSENT_LABEL: Readonly<Record<string, string>> = {
  not_required: 'Invented character',
  attested: 'Release on file',
  withdrawn: 'Withdrawn',
  refused: 'Refused',
  unrecorded: 'Unrecorded',
};

/** What the state means for the next render, in one sentence. */
function consentNote(influencer: Influencer): string {
  switch (influencer.consentStatus) {
    case 'not_required':
      return 'Nobody’s likeness, so there is nothing to consent to and nothing to withdraw.';
    case 'attested':
      return 'Someone attested to holding this subject’s release. That is a record of a claim, not verification of it: nothing here contacted the person in the photograph.';
    case 'withdrawn':
      return 'The subject’s consent was withdrawn. No new video will render from this likeness.';
    case 'refused':
      return 'Consent was refused. No video will render from this likeness.';
    default:
      return 'This character was created before consent was recorded, so nothing is on file. It still renders, but if the portrait is a real person, withdraw and recreate it with their release.';
  }
}

// ─────────────────────────────── the wire ───────────────────────────────

interface Influencer {
  readonly id: string;
  readonly name: string;
  readonly imageUrl: string | null;
  readonly description: string | null;
  readonly niche: string | null;
  readonly gender: string | null;
  readonly age: number | null;
  readonly ethnicity: string | null;
  readonly tags: readonly string[];
  readonly voiceId: string | null;
  readonly status: string;
  /**
   * Where consent for this likeness stands: `not_required` for an invented character, `attested`,
   * `withdrawn`, `refused`, or null for an older row.
   */
  readonly consentStatus: string | null;
  /** Whether a new render is allowed. Read from the API rather than re-derived: null means
   *  unrecorded, and unrecorded still renders — a reader who works that out again gets it wrong. */
  readonly consentPermitsRender: boolean;
  /** `network` is the account's ViceVox network, such as `tiktok`. */
  readonly accounts: readonly { readonly id: string; readonly network: string; readonly handle: string }[];
}

/**
 * A launched automation that keeps posting as a likeness after consent is withdrawn.
 *
 * Returned in `runningAutomations` by `POST /influencers/{id}/consent`. Withdrawal blocks new
 * requests but not posts a launched run already scheduled, and the API does not cancel runs for
 * the customer, so the screen lists them and offers to cancel each.
 */
interface RunningRun {
  readonly id: string;
  readonly name: string;
  readonly status: string;
}

/** The runs named by a consent response. An empty array is an answer: nothing is still running. */
function parseRunningRuns(data: unknown): readonly RunningRun[] {
  const out: RunningRun[] = [];
  for (const item of list(data, 'runningAutomations')) {
    const id = str(item, 'id');
    if (!id) continue;
    out.push({ id, name: str(item, 'name') ?? 'Untitled run', status: str(item, 'status') ?? 'launched' });
  }
  return out;
}

type VideoStatus = 'queued' | 'processing' | 'ready' | 'failed';

const VIDEO_STATUS: Readonly<Record<VideoStatus, { readonly label: string; readonly tone: string }>> = {
  queued: { label: 'Queued', tone: 'lt-badge' },
  processing: { label: 'Rendering', tone: 'lt-badge' },
  ready: { label: 'Ready', tone: 'lt-badge lt-badge-good' },
  failed: { label: 'Failed', tone: 'lt-badge lt-badge-bad' },
};

interface Video {
  readonly id: string;
  readonly status: VideoStatus;
  readonly language: string | null;
  readonly durationS: number | null;
  readonly videoUrl: string | null;
  readonly createdAt: string | null;
  readonly script: string | null;
}

function parseInfluencer(value: unknown): Influencer | null {
  const id = str(value, 'id');
  if (!id) return null;
  const accounts = rows(value === null ? null : (value as Record<string, unknown>).accounts)
    .map((account) => ({
      id: str(account, 'id') ?? '',
      network: str(account, 'vicevoxPlatform') ?? 'vicevox',
      handle: str(account, 'handle') ?? '',
    }))
    .filter((account) => account.id.length > 0);
  return {
    id,
    name: str(value, 'name') ?? id,
    imageUrl: str(value, 'imageUrl'),
    description: str(value, 'description'),
    niche: str(value, 'niche'),
    gender: str(value, 'gender'),
    // Zero is not an age anyone means, so it reads as absent rather than as a value.
    age: num(value, 'age', 0) || null,
    ethnicity: str(value, 'ethnicity'),
    tags: strings(value, 'tags'),
    voiceId: str(value, 'voiceId'),
    status: str(value, 'status') ?? 'ready',
    consentStatus: str(value, 'consentStatus'),
    // Absent means "the API did not say", and the safe reading of silence about a consent gate is
    // that it does not permit — the opposite of the reading the API applies to a null *column*,
    // which is a different question. This one is about a response that did not answer.
    consentPermitsRender: bool(value, 'consentPermitsRender'),
    accounts,
  };
}

function parseVideo(value: unknown): Video | null {
  const id = str(value, 'id');
  if (!id) return null;
  const status = str(value, 'status') ?? 'queued';
  return {
    id,
    status: (status in VIDEO_STATUS ? status : 'queued') as VideoStatus,
    language: str(value, 'language'),
    durationS: num(value, 'durationS', 0) || num(value, 'duration', 0) || null,
    videoUrl: str(value, 'videoUrl'),
    createdAt: str(value, 'createdAt'),
    script: str(value, 'script'),
  };
}

/**
 * A URL this screen is willing to put in an `href`. The scheme is checked even for our own API's
 * strings.
 */
function safeUrl(value: string | null): string | null {
  if (!value) return null;
  try {
    const parsed = new URL(value);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? parsed.toString() : null;
  } catch {
    return null;
  }
}

/** Settles after `ms`, or rejects the moment the caller gives up. */
function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal.addEventListener(
      'abort',
      () => {
        clearTimeout(timer);
        reject(new DOMException('Aborted', 'AbortError'));
      },
      { once: true },
    );
  });
}

function isAbort(error: unknown): boolean {
  return error instanceof DOMException && error.name === 'AbortError';
}

function wordsIn(text: string): number {
  const trimmed = text.trim();
  return trimmed.length === 0 ? 0 : trimmed.split(/\s+/).length;
}

/**
 * Two initials in place of a portrait, since the CSP blocks object-store images.
 */
function Monogram({ name, large = false }: { readonly name: string; readonly large?: boolean }) {
  return (
    <span className={large ? 'lt-mono-mark lt-mono-mark-lg' : 'lt-mono-mark'} aria-hidden="true">
      {initials(name)}
    </span>
  );
}

/**
 * The month's usage, read once from `GET /me` (no scope needed). Failures are silent: it is
 * context, not the screen's subject.
 */
function useUsage() {
  const [usage, setUsage] = useState<Usage | null>(null);
  const [nonce, setNonce] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    apiRequest<unknown>('GET', `${API_V1}/me`, { signal: controller.signal })
      .then((data) => setUsage(parseUsage(field(data, 'usage'))))
      .catch(() => {
        /* The screen works without it. */
      });
    return () => controller.abort();
  }, [nonce]);

  return { usage, refresh: useCallback(() => setNonce((n) => n + 1), []) };
}

// ─────────────────────────────── the screen ───────────────────────────────

type View = { readonly kind: 'list' } | { readonly kind: 'create' } | { readonly kind: 'detail'; readonly id: string };

export default function Influencers() {
  const [view, setView] = useState<View>({ kind: 'list' });
  const [listNonce, setListNonce] = useState(0);
  const { usage, refresh } = useUsage();

  /* The workspace named in the address bar, read after mount: `currentWorkspaceId` reads
     `window`, and this island is server-rendered before it is hydrated. */
  const [workspaceId, setWorkspaceId] = useState<string | null>(null);
  useEffect(() => setWorkspaceId(currentWorkspaceId()), []);

  const headingRef = useRef<HTMLHeadingElement>(null);
  const firstRender = useRef(true);
  const viewKey = view.kind === 'detail' ? `detail:${view.id}` : view.kind;

  /* Focus follows the view, for the reason a route change moves it: replacing the contents of a
     page and leaving focus behind strands a keyboard user and announces nothing. */
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    headingRef.current?.focus();
  }, [viewKey]);

  const back = useCallback(() => {
    setListNonce((nonce) => nonce + 1);
    setView({ kind: 'list' });
  }, []);

  return (
    <div className="lt-screen lt-inf">
      {view.kind === 'list' && (
        <InfluencerList
          headingRef={headingRef}
          nonce={listNonce}
          usage={usage}
          workspaceId={workspaceId}
          onOpen={(id) => setView({ kind: 'detail', id })}
          onCreate={() => setView({ kind: 'create' })}
        />
      )}

      {view.kind === 'create' && (
        <InfluencerCreate
          headingRef={headingRef}
          usage={usage}
          onCancel={back}
          onCreated={(id) => {
            refresh();
            setListNonce((nonce) => nonce + 1);
            setView({ kind: 'detail', id });
          }}
        />
      )}

      {view.kind === 'detail' && (
        <InfluencerDetail
          id={view.id}
          headingRef={headingRef}
          usage={usage}
          onSpent={refresh}
          onBack={back}
        />
      )}
    </div>
  );
}

// ─────────────────────────────── list ───────────────────────────────

function InfluencerList({
  headingRef,
  nonce,
  usage,
  workspaceId,
  onOpen,
  onCreate,
}: {
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly nonce: number;
  readonly usage: Usage | null;
  readonly workspaceId: string | null;
  readonly onOpen: (id: string) => void;
  readonly onCreate: () => void;
}) {
  const ids = useId();
  const [search, setSearch] = useState('');
  const [niche, setNiche] = useState('');
  const [applied, setApplied] = useState({ search: '', niche: '' });
  const [page, setPage] = useState(1);
  /** Every niche this screen has seen, so the filter can suggest without a second endpoint. */
  const [knownNiches, setKnownNiches] = useState<readonly string[]>([]);

  /*
    Typing is debounced; `useLoad` aborts the previous request. Enter applies at once.
  */
  useEffect(() => {
    const timer = setTimeout(() => {
      setApplied({ search: search.trim(), niche: niche.trim() });
      setPage(1);
    }, SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [search, niche]);

  const { data, pending, error, reload } = useLoad<readonly Influencer[]>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        withWorkspace(
          `${API_V1}/influencers${qs({
            search: applied.search,
            niche: applied.niche,
            page,
            limit: LIST_LIMIT,
          })}`,
          workspaceId,
        ),
        { signal },
      ).then((value) => rows(value).map(parseInfluencer).filter((row): row is Influencer => row !== null)),
    [applied, page, workspaceId, nonce],
  );

  useEffect(() => {
    if (!data) return;
    setKnownNiches((current) => {
      const merged = new Set(current);
      for (const row of data) if (row.niche) merged.add(row.niche);
      const next = [...merged].sort();
      return next.length === current.length ? current : next;
    });
  }, [data]);

  const list = data ?? [];
  const first = data === null && pending;
  const filtered = applied.search.length > 0 || applied.niche.length > 0;

  const clear = () => {
    setSearch('');
    setNiche('');
  };

  return (
    <>
      <header className="lt-screen-head">
        <div>
          <h1 ref={headingRef} tabIndex={-1}>
            AI influencers
          </h1>
          <p>
            Characters you create once and reuse: a face, a voice and a description every later
            video is rendered from. Creating one and each second of video use part of your plan, and
            the screen says how much before the button.
          </p>
        </div>
        <div className="lt-cluster">
          {usage !== null && <p className="lt-label lt-faint">{usageLine(usage)}</p>}
          <button type="button" className="lt-btn lt-btn-primary" onClick={onCreate}>
            New influencer
          </button>
        </div>
      </header>

      <form
        className="lt-toolbar"
        role="search"
        onSubmit={(event) => {
          event.preventDefault();
          setApplied({ search: search.trim(), niche: niche.trim() });
          setPage(1);
        }}
      >
        <div className="lt-field">
          <label htmlFor={`${ids}-search`}>Search</label>
          <input
            id={`${ids}-search`}
            className="lt-input"
            type="search"
            value={search}
            placeholder="Name, description or tag"
            aria-describedby={`${ids}-search-hint`}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>

        <div className="lt-field">
          <label htmlFor={`${ids}-niche`}>Niche</label>
          <input
            id={`${ids}-niche`}
            className="lt-input"
            list={`${ids}-niches`}
            value={niche}
            placeholder="Any niche"
            onChange={(event) => setNiche(event.target.value)}
          />
          <datalist id={`${ids}-niches`}>
            {knownNiches.map((value) => (
              <option key={value} value={value} />
            ))}
          </datalist>
        </div>

        {/* A visible Apply, as on the library and the post list. Enter also applies. */}
        <div className="lt-cluster">
          <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm">
            Apply filters
          </button>
          {filtered && (
            <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={clear}>
              Clear
            </button>
          )}
        </div>

        <p className="lt-label lt-faint lt-toolbar-spacer" id={`${ids}-search-hint`}>
          Both filters are sent to the API, so this is the workspace&rsquo;s answer rather than the
          page&rsquo;s.
        </p>
      </form>

      {first ? (
        <Loading label="Reading your influencers." rows={6} height="6rem" />
      ) : error ? (
        <Failed error={error} onRetry={reload} title="The influencers did not load." />
      ) : list.length === 0 ? (
        filtered ? (
          <Empty
            as="h2"
            title="Nothing matches those filters"
            action={
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={clear}>
                Clear the filters
              </button>
            }
          >
            No influencer matches
            {applied.search ? ` “${applied.search}”` : ''}
            {applied.niche ? ` in the ${applied.niche} niche` : ''}. Search reads the name, the
            description and the tags.
          </Empty>
        ) : page > 1 ? (
          <Empty
            as="h2"
            title="Nothing on this page"
            action={
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => setPage(1)}>
                Back to the first page
              </button>
            }
          >
            Page {page} came back empty.
          </Empty>
        ) : (
          <Empty
            as="h2"
            media={EMPTY_MEDIA.influencers}
            title="No influencers yet"
            action={
              <button type="button" className="lt-btn lt-btn-primary" onClick={onCreate}>
                Create your first influencer
              </button>
            }
          >
            An influencer is a reusable presenter. Give it a name, a reference portrait and a
            description, and Looptake renders a preview of the character. After that, videos use
            the plan by the second and posts can publish from the character&rsquo;s own accounts
            instead of your brand&rsquo;s.
          </Empty>
        )
      ) : (
        <section aria-labelledby="lt-inf-results">
          <div className="lt-section-head">
            <h2 id="lt-inf-results">
              {filtered ? 'Matching characters' : 'Your characters'}
            </h2>
            <p className="lt-label lt-faint" role="status">
              <span className="lt-num">{int(list.length)}</span>{' '}
              {list.length === 1 ? 'influencer' : 'influencers'} on this page
            </p>
          </div>

          <ul className={pending ? 'lt-cards lt-refreshing' : 'lt-cards'}>
            {list.map((influencer) => (
              <li key={influencer.id} className="lt-card-row">
                <div className="lt-card-head">
                  <Monogram name={influencer.name} />
                  <div className="lt-row-main">
                    <h3 className="lt-row-title">
                      <button type="button" className="lt-linkish" onClick={() => onOpen(influencer.id)}>
                        {influencer.name}
                      </button>
                    </h3>
                    <p className="lt-row-meta">
                      <span>{influencer.niche ?? 'No niche'}</span>
                      {influencer.age !== null && (
                        <span>
                          age <span className="lt-num">{influencer.age}</span>
                        </span>
                      )}
                      <span className={influencer.status === 'ready' ? 'lt-badge lt-badge-good' : 'lt-badge'}>
                        {influencer.status}
                      </span>
                    </p>
                  </div>
                </div>

                {influencer.description && <p className="lt-card-desc">{influencer.description}</p>}

                {influencer.tags.length > 0 && (
                  <ul className="lt-chips">
                    {influencer.tags.map((tag) => (
                      <li className="lt-chip" key={tag}>
                        {tag}
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            ))}
          </ul>

          <nav className="lt-pager" aria-label="Influencer pages">
            {/* `aria-disabled`, not `disabled`: pressing Next is what turns Next off, and a
                disabled button drops the focus that was on it. */}
            <div className="lt-cluster">
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-disabled={page === 1 || pending}
                onClick={() => {
                  if (page > 1 && !pending) setPage((current) => Math.max(1, current - 1));
                }}
              >
                Previous
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-disabled={list.length < LIST_LIMIT || pending}
                onClick={() => {
                  if (list.length >= LIST_LIMIT && !pending) setPage((current) => current + 1);
                }}
              >
                Next
              </button>
            </div>
            <p className="lt-pager-count">
              Page <span className="lt-num">{page}</span>
              {' · '}
              {list.length === LIST_LIMIT
                ? `a full page of ${LIST_LIMIT} came back, so there is at least one more`
                : 'last page: fewer came back than a full page holds'}
            </p>
          </nav>
        </section>
      )}
    </>
  );
}

// ─────────────────────────────── create ───────────────────────────────

function InfluencerCreate({
  headingRef,
  usage,
  onCancel,
  onCreated,
}: {
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly usage: Usage | null;
  readonly onCancel: () => void;
  readonly onCreated: (id: string) => void;
}) {
  const ids = useId();
  const [name, setName] = useState('');
  const [imageUrl, setImageUrl] = useState('');
  // No default: an unstated `subject` is read as `real_person` and refused, and pre-selecting
  // "invented character" would make consent opt-in. The customer must choose.
  const [subject, setSubject] = useState<'' | 'synthetic' | 'real_person'>('');
  const [description, setDescription] = useState('');
  const [niche, setNiche] = useState('');
  const [gender, setGender] = useState('');
  const [age, setAge] = useState('');
  const [ethnicity, setEthnicity] = useState('');
  const [tags, setTags] = useState('');
  const [problems, setProblems] = useState<Record<string, string>>({});
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const errorRef = useRef<HTMLParagraphElement>(null);

  const portrait = safeUrl(imageUrl.trim());
  const tagList = tags
    .split(',')
    .map((tag) => tag.trim())
    .filter((tag) => tag.length > 0);

  function validate(): Record<string, string> {
    const found: Record<string, string> = {};
    if (!name.trim()) found.name = 'Give the character a name. It is how you pick them later.';
    if (!imageUrl.trim()) {
      found.imageUrl = 'A reference portrait is required. Every later render is built from this face.';
    } else if (!portrait) {
      found.imageUrl = 'That is not a URL Looptake can fetch. It has to start with https:// and be publicly reachable.';
    }
    if (age.trim() && !Number.isInteger(Number(age))) {
      found.age = 'Age is a whole number of years, or leave it empty.';
    }
    // The subject question; without it every request is read as a real person with no release.
    if (!subject) {
      found.subject = 'Say what the portrait is. Looptake will not render a likeness of a real person without a release, and it cannot tell from the image which one this is.';
    } else if (subject === 'real_person') {
      // Short, because the route is spelled out under the choice itself the moment it is picked
      // rather than here. This message is what stops the send; the panel is what tells somebody
      // where to go, and a customer who only reads it after filling the form has already filled
      // the form.
      found.subject = 'This page cannot lodge a release. The two commands above are the whole route.';
    }
    return found;
  }

  function ask(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const found = validate();
    setProblems(found);
    if (Object.keys(found).length > 0) return;
    setError(null);
    setAsking(true);
  }

  async function create() {
    setBusy(true);
    setError(null);
    try {
      // `subject` is optional in the schema but absence means `real_person`, which needs a consent
      // block. `validate` has already refused anything but `synthetic` here.
      const body: Record<string, unknown> = {
        name: name.trim(),
        imageUrl: imageUrl.trim(),
        subject,
      };
      if (description.trim()) body.description = description.trim();
      if (niche.trim()) body.niche = niche.trim();
      if (gender.trim()) body.gender = gender.trim();
      if (age.trim()) body.age = Number.parseInt(age, 10);
      if (ethnicity.trim()) body.ethnicity = ethnicity.trim();
      if (tagList.length > 0) body.tags = tagList;

      // Idempotent: the call uses the plan, so a retry after a timeout replays the stored
      // response instead of rendering a second preview.
      const created = await apiRequest<unknown>('POST', `${API_V1}/influencers`, { body, idempotent: true });
      const id = str(created, 'id');
      setBusy(false);
      setAsking(false);
      if (id) onCreated(id);
      else onCancel();
    } catch (cause) {
      setError(cause);
      setBusy(false);
      queueMicrotask(() => errorRef.current?.focus());
    }
  }

  return (
    <>
      <header className="lt-screen-head">
        <div>
          <p className="lt-label">
            <button type="button" className="lt-back" onClick={onCancel}>
              All influencers
            </button>
          </p>
          <h1 ref={headingRef} tabIndex={-1}>
            New influencer
          </h1>
          <p>
            Looptake renders a preview of the character from the portrait and the attributes below.
            That preview is what every later video is built from, so the face is worth choosing
            before you spend on it.
          </p>
        </div>
      </header>

      <form className="lt-panel lt-form" onSubmit={ask} noValidate>
        <RunVerifyPrompt />
        {error !== null && !asking && (
          <p className="lt-error lt-form-error" role="alert" tabIndex={-1} ref={errorRef}>
            {apiErrorMessage(error)}
          </p>
        )}

        <div className="lt-form-grid">
          <div className="lt-field">
            <label htmlFor={`${ids}-name`}>Name</label>
            <input
              id={`${ids}-name`}
              className="lt-input"
              value={name}
              maxLength={80}
              disabled={busy}
              aria-invalid={problems.name ? true : undefined}
              aria-describedby={problems.name ? `${ids}-name-msg` : undefined}
              onChange={(event) => setName(event.target.value)}
            />
            {problems.name && (
              <p className="lt-field-msg" id={`${ids}-name-msg`}>
                {problems.name}
              </p>
            )}
          </div>

          <div className="lt-field">
            <label htmlFor={`${ids}-niche`}>Niche</label>
            <input
              id={`${ids}-niche`}
              className="lt-input"
              value={niche}
              maxLength={60}
              disabled={busy}
              placeholder="retail, fitness, fintech"
              onChange={(event) => setNiche(event.target.value)}
            />
            <p className="lt-field-hint lt-faint">What they talk about. It is also the list filter.</p>
          </div>
        </div>

        <div className="lt-field">
          <label htmlFor={`${ids}-image`}>Reference portrait URL</label>
          <input
            id={`${ids}-image`}
            className="lt-input"
            type="url"
            inputMode="url"
            placeholder="https://"
            value={imageUrl}
            disabled={busy}
            aria-invalid={problems.imageUrl ? true : undefined}
            aria-describedby={problems.imageUrl ? `${ids}-image-msg` : `${ids}-image-hint`}
            onChange={(event) => setImageUrl(event.target.value)}
          />
          {problems.imageUrl ? (
            <p className="lt-field-msg" id={`${ids}-image-msg`}>
              {problems.imageUrl}
            </p>
          ) : (
            <p className="lt-field-hint lt-faint" id={`${ids}-image-hint`}>
              Publicly reachable at the moment you press create. This page cannot show it, because its
              content policy only loads images from Looptake&rsquo;s own origin, so{' '}
              {portrait ? (
                <a href={portrait} target="_blank" rel="noreferrer noopener">
                  open it in a new tab
                </a>
              ) : (
                'paste it and check it in a new tab'
              )}{' '}
              before you create it.
            </p>
          )}
        </div>

        {/*
          Under the portrait, as a `fieldset` so both answers are readable at once.
        */}
        <fieldset className="lt-field" aria-describedby={problems.subject ? `${ids}-subject-msg` : undefined}>
          <legend>What is this portrait?</legend>
          <label className="lt-choice" htmlFor={`${ids}-subject-synthetic`}>
            <input
              id={`${ids}-subject-synthetic`}
              type="radio"
              name={`${ids}-subject`}
              value="synthetic"
              checked={subject === 'synthetic'}
              disabled={busy}
              onChange={() => setSubject('synthetic')}
            />
            <span>
              <strong>A wholly invented character.</strong> Nobody&rsquo;s likeness, so there is
              nobody to hold a release from.
            </span>
          </label>
          <label className="lt-choice" htmlFor={`${ids}-subject-real`}>
            <input
              id={`${ids}-subject-real`}
              type="radio"
              name={`${ids}-subject`}
              value="real_person"
              checked={subject === 'real_person'}
              disabled={busy}
              onChange={() => setSubject('real_person')}
            />
            <span>
              <strong>A real human being.</strong> Needs their release, lodged before the likeness
              exists.
            </span>
          </label>

          {/*
            Shown as soon as "real person" is chosen: this page cannot lodge a release (the upload
            goes to the object store, outside `connect-src 'self'`).
          */}
          {subject === 'real_person' && (
            <div className="lt-note">
              <p>
                <strong>A release is lodged before the likeness exists, and not from here.</strong>{' '}
                The document uploads straight to Looptake&rsquo;s object store, which is a different
                origin than this app is allowed to reach, under the same content policy that makes
                the portrait above a link rather than a picture. From a terminal it is two commands:
              </p>
              <ol className="lt-steps">
                <li>
                  <code className="lt-mono">
                    looptake influencers consent-artefact --kind written_release --filename
                    release.pdf --bytes SIZE
                  </code>{' '}
                  then upload the file to the URL it prints. Nothing is charged for this.
                </li>
                <li>
                  <code className="lt-mono">
                    looptake influencers create --subject real_person --consent @attestation.json
                  </code>{' '}
                  where the attestation is your own words for what the subject agreed to, plus the
                  artefact you just lodged.
                </li>
              </ol>
              <p>
                <a href="/developers/reference#post-influencer-consent-artefact">
                  The reference carries both bodies in full.
                </a>{' '}
                An artefact that was never uploaded is refused at the create call, so a half-lodged
                release cannot become a likeness.
              </p>
            </div>
          )}

          {problems.subject && (
            <p className="lt-field-msg" id={`${ids}-subject-msg`}>
              {problems.subject}
            </p>
          )}
        </fieldset>

        <div className="lt-field">
          <label htmlFor={`${ids}-description`}>Description</label>
          <textarea
            id={`${ids}-description`}
            className="lt-input"
            rows={3}
            maxLength={400}
            value={description}
            disabled={busy}
            placeholder="Shop owner turned operations nerd."
            onChange={(event) => setDescription(event.target.value)}
          />
          <p className="lt-field-hint lt-faint">Who they are. It feeds the scripts written in their voice.</p>
        </div>

        <div className="lt-form-grid">
          <div className="lt-field">
            <label htmlFor={`${ids}-gender`}>Gender</label>
            <input
              id={`${ids}-gender`}
              className="lt-input"
              list={`${ids}-genders`}
              value={gender}
              maxLength={40}
              disabled={busy}
              onChange={(event) => setGender(event.target.value)}
            />
            <datalist id={`${ids}-genders`}>
              {GENDERS.map((value) => (
                <option key={value} value={value} />
              ))}
            </datalist>
            <p className="lt-field-hint lt-faint">Presented gender. Used to pick the voice.</p>
          </div>

          <div className="lt-field">
            <label htmlFor={`${ids}-age`}>Age</label>
            <input
              id={`${ids}-age`}
              className="lt-input lt-num"
              type="number"
              inputMode="numeric"
              min={18}
              max={99}
              value={age}
              disabled={busy}
              aria-invalid={problems.age ? true : undefined}
              aria-describedby={problems.age ? `${ids}-age-msg` : undefined}
              onChange={(event) => setAge(event.target.value)}
            />
            {problems.age && (
              <p className="lt-field-msg" id={`${ids}-age-msg`}>
                {problems.age}
              </p>
            )}
          </div>

          <div className="lt-field">
            <label htmlFor={`${ids}-ethnicity`}>Ethnicity</label>
            <input
              id={`${ids}-ethnicity`}
              className="lt-input"
              value={ethnicity}
              maxLength={40}
              disabled={busy}
              onChange={(event) => setEthnicity(event.target.value)}
            />
            <p className="lt-field-hint lt-faint">Keeps the character consistent between renders.</p>
          </div>
        </div>

        <div className="lt-field">
          <label htmlFor={`${ids}-tags`}>Tags</label>
          <input
            id={`${ids}-tags`}
            className="lt-input"
            value={tags}
            disabled={busy}
            placeholder="retail, operations"
            onChange={(event) => setTags(event.target.value)}
          />
          <p className="lt-field-hint lt-faint">
            Comma separated. Your own labels, and searchable.
            {tagList.length > 0 && (
              <>
                {' '}
                <span className="lt-num">{tagList.length}</span> so far.
              </>
            )}
          </p>
        </div>

        {/* The cost is stated where the decision is made, not only in the dialog after it. */}
        <p className="lt-cost">
          <span>
            <strong>
              <ShareNote items={PREVIEW_ITEMS} />
            </strong>{' '}
            It renders a preview of the character. A failed preview uses nothing.
          </span>
        </p>

        <div className="lt-cluster lt-form-actions">
          <button type="submit" className="lt-btn lt-btn-primary" disabled={busy}>
            Create
          </button>
          <button type="button" className="lt-btn lt-btn-quiet" onClick={onCancel} disabled={busy}>
            Cancel
          </button>
        </div>
      </form>

      <Confirm
        open={asking}
        busy={busy}
        error={error}
        title={`Create ${name.trim() || 'this influencer'}?`}
        confirmLabel="Create"
        busyLabel="Rendering the preview"
        cancelLabel="Not now"
        cost={<ShareNote items={PREVIEW_ITEMS} />}
        onCancel={() => {
          if (busy) return;
          setAsking(false);
          setError(null);
        }}
        onConfirm={() => void create()}
      >
        <p>
          This renders the character preview once. The influencer is reusable afterwards: videos
          use the plan by the second, not per character.
        </p>
        {usage !== null && isUsedUp(usage) && (
          <p>This month&rsquo;s usage is used up, so Looptake will refuse the call.</p>
        )}
      </Confirm>
    </>
  );
}

// ─────────────────────────────── detail ───────────────────────────────

type Render =
  | { readonly kind: 'idle' }
  | { readonly kind: 'sending' }
  | { readonly kind: 'polling'; readonly videoId: string; readonly attempt: number }
  | { readonly kind: 'ready'; readonly video: Video }
  | { readonly kind: 'failed'; readonly title: string; readonly body: string };

function InfluencerDetail({
  id,
  headingRef,
  usage,
  onSpent,
  onBack,
}: {
  readonly id: string;
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly usage: Usage | null;
  readonly onSpent: () => void;
  readonly onBack: () => void;
}) {
  const ids = useId();

  const person = useLoad<Influencer | null>(
    (signal) =>
      apiRequest<unknown>('GET', `${API_V1}/influencers/${encodeURIComponent(id)}`, { signal }).then(
        parseInfluencer,
      ),
    [id],
  );

  const [videoPage, setVideoPage] = useState(1);
  const [videoNonce, setVideoNonce] = useState(0);
  const videos = useLoad<readonly Video[]>(
    (signal) =>
      apiRequest<unknown>(
        'GET',
        `${API_V1}/influencers/${encodeURIComponent(id)}/videos${qs({ page: videoPage, limit: VIDEO_LIMIT })}`,
        { signal },
      ).then((value) => rows(value).map(parseVideo).filter((row): row is Video => row !== null)),
    [id, videoPage, videoNonce],
  );

  const [script, setScript] = useState('');
  const [language, setLanguage] = useState('en');
  const [duration, setDuration] = useState(DEFAULT_DURATION);
  const [mode, setMode] = useState('');
  const [problems, setProblems] = useState<Record<string, string>>({});
  const [asking, setAsking] = useState(false);
  const [render, setRender] = useState<Render>({ kind: 'idle' });
  const [renderError, setRenderError] = useState<unknown>(null);

  // Withdrawing consent for a likeness. Its own state rather than a branch of the render dialog,
  // because it is the one action on this screen that must never queue behind another: a person
  // asking to stop appearing in a video should not have to wait for a render to finish first.
  const [withdrawing, setWithdrawing] = useState(false);
  const [withdrawStatement, setWithdrawStatement] = useState('');
  const [withdrawBusy, setWithdrawBusy] = useState(false);
  const [withdrawError, setWithdrawError] = useState<unknown>(null);
  const [withdrawProblem, setWithdrawProblem] = useState('');

  // Deleting the presenter. Separate from withdrawing consent: withdrawal stops new renders and
  // keeps the library and record; deletion frees the presenter slot and keeps neither.
  const [deleting, setDeleting] = useState(false);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<unknown>(null);

  // What the withdrawal did not reach, as the API answered it. Null until a withdrawal happens in
  // this sitting; an empty array is the good answer — nothing is still scheduled — and it is worth
  // saying out loud, because "no runs are using this likeness" is the thing the customer came to
  // find out and silence does not say it.
  const [stillRunning, setStillRunning] = useState<readonly RunningRun[] | null>(null);
  const [cancellingRun, setCancellingRun] = useState<string | null>(null);
  const [cancelledRuns, setCancelledRuns] = useState<Readonly<Record<string, string>>>({});
  const [cancelRunError, setCancelRunError] = useState<unknown>(null);
  const runsRef = useRef<HTMLDivElement>(null);

  const pollRef = useRef<AbortController | null>(null);
  const resultRef = useRef<HTMLParagraphElement>(null);
  useEffect(() => () => pollRef.current?.abort(), []);

  /* The outcome of a render takes focus: it replaces the panel the button was in, and a person
     who pressed the button with a keyboard is otherwise told nothing. */
  useEffect(() => {
    if (render.kind === 'ready' || render.kind === 'failed') resultRef.current?.focus();
  }, [render.kind]);

  const words = wordsIn(script);
  const spoken = scriptSeconds(words);
  const renderItems = flatItems('influencer_video_per_second', SECOND_USD, duration);
  const short = usage !== null && isUsedUp(usage);
  const busy = render.kind === 'sending' || render.kind === 'polling';
  const influencer = person.data;

  /**
   * Record a withdrawal of consent for this likeness. Free, immediate, and needs no upload.
   */
  const withdraw = useCallback(async () => {
    // The API requires a statement for all three consent actions, so an empty box is a 400 that
    // would read as "something went wrong" instead of "write the sentence". Caught here, next to
    // the box, where the fix is.
    if (!withdrawStatement.trim()) {
      setWithdrawProblem('Say why, in one sentence. It is recorded with the withdrawal and it is what makes the record mean anything later.');
      return;
    }
    setWithdrawProblem('');
    setWithdrawBusy(true);
    setWithdrawError(null);
    try {
      const recorded = await apiRequest<unknown>(
        'POST',
        `${API_V1}/influencers/${encodeURIComponent(id)}/consent`,
        { body: { action: 'withdraw', statement: withdrawStatement.trim() } },
      );
      // Read, not discarded. `runningAutomations` is the half of a withdrawal this product cannot
      // perform for the customer, and it arrives in the response that performs the other half.
      setStillRunning(parseRunningRuns(recorded));
      setCancelledRuns({});
      setCancelRunError(null);
      setWithdrawBusy(false);
      setWithdrawing(false);
      setWithdrawStatement('');
      // Re-read rather than patched locally: `consentPermitsRender` is the API's answer, and a
      // screen that decided for itself that the render form should now be closed would be a second
      // implementation of the gate.
      person.reload();
    } catch (cause) {
      setWithdrawError(cause);
      setWithdrawBusy(false);
    }
  }, [id, withdrawStatement, person]);

  /**
   * Delete the presenter and return to the list. `onBack` bumps the list nonce so it re-reads;
   * no optimistic removal.
   */
  const remove = useCallback(async () => {
    setDeleteBusy(true);
    setDeleteError(null);
    try {
      await apiRequest<unknown>('DELETE', `${API_V1}/influencers/${encodeURIComponent(id)}`);
      setDeleteBusy(false);
      setDeleting(false);
      onBack();
    } catch (cause) {
      setDeleteError(cause);
      setDeleteBusy(false);
    }
  }, [id, onBack]);

  /**
   * Cancel one launched run, from the screen that listed it. Stops its unpublished posts; it cannot
   * take back published ones.
   */
  const cancelRun = useCallback(async (runId: string) => {
    setCancellingRun(runId);
    setCancelRunError(null);
    try {
      const data = await apiRequest<unknown>(
        'POST',
        `${API_V1}/automations/${encodeURIComponent(runId)}/cancel`,
      );
      const pulled = num(data, 'cancelledPosts', 0);
      setCancelledRuns((current) => ({
        ...current,
        [runId]: `Cancelled. ${int(pulled)} scheduled ${
          pulled === 1 ? 'post was' : 'posts were'
        } pulled. Anything this run had already published is untouched.`,
      }));
    } catch (cause) {
      setCancelRunError(cause);
    } finally {
      setCancellingRun(null);
    }
  }, []);

  /* The outcome of a withdrawal takes focus, for the reason the render outcome does: the dialog
     the button lived in has closed, and a keyboard user is otherwise standing at the top of the
     document with the one thing they need to read further down it. */
  useEffect(() => {
    if (stillRunning !== null) runsRef.current?.focus();
  }, [stillRunning]);

  function ask(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const found: Record<string, string> = {};
    if (!script.trim()) found.script = 'Write what they say. It is read word for word.';
    else if (script.length > TEAM_LIMITS.scriptCharacters) {
      found.script = `A script holds up to ${MAX_SCRIPT_CHARACTERS} characters.`;
    }
    if (!language.trim()) found.language = 'A BCP 47 tag, for example en or pt-BR.';
    setProblems(found);
    if (Object.keys(found).length > 0) return;
    setRenderError(null);
    setAsking(true);
  }

  const start = useCallback(async () => {
    pollRef.current?.abort();
    const controller = new AbortController();
    pollRef.current = controller;
    setRenderError(null);
    setRender({ kind: 'sending' });

    try {
      const body: Record<string, unknown> = {
        script: script.trim(),
        language: language.trim(),
        duration,
      };
      if (mode.trim()) body.mode = mode.trim();

      // Idempotent: a POST retried after a timeout must replay the stored response rather than
      // render the script twice.
      const accepted = await apiRequest<unknown>(
        'POST',
        `${API_V1}/influencers/${encodeURIComponent(id)}/videos`,
        { body, idempotent: true, signal: controller.signal },
      );

      const videoId = str(accepted, 'id');
      setAsking(false);
      onSpent();

      if (!videoId) {
        setRender({
          kind: 'failed',
          title: 'Looptake took the script but did not say where to find it.',
          body: 'The reply carried no video id, so there is nothing to poll. Read the list below in a minute: the render may still be running.',
        });
        setVideoNonce((nonce) => nonce + 1);
        return;
      }

      setRender({ kind: 'polling', videoId, attempt: 0 });

      for (let attempt = 1; attempt <= POLL_MAX_ATTEMPTS; attempt += 1) {
        await sleep(POLL_INTERVAL_MS, controller.signal);
        const data = await apiRequest<unknown>('GET', `${API_V1}/videos/${encodeURIComponent(videoId)}`, {
          signal: controller.signal,
        });
        const video = parseVideo(data);

        if (video?.status === 'ready') {
          setRender({ kind: 'ready', video });
          setVideoNonce((nonce) => nonce + 1);
          onSpent();
          return;
        }

        if (video?.status === 'failed') {
          setRender({
            kind: 'failed',
            title: 'The render failed.',
            body: 'The worker that detected it released what the render held, so it used nothing. Rendering again starts a fresh job rather than resuming this one.',
          });
          setVideoNonce((nonce) => nonce + 1);
          onSpent();
          return;
        }

        setRender({ kind: 'polling', videoId, attempt });
      }

      setRender({
        kind: 'failed',
        title: 'The render ran out of time.',
        body: `Looptake stopped watching after ${Math.round(
          (POLL_INTERVAL_MS * POLL_MAX_ATTEMPTS) / 60_000,
        )} minutes. It may still finish, and the list below will show it when it does.`,
      });
      setVideoNonce((nonce) => nonce + 1);
    } catch (error) {
      if (isAbort(error)) return;
      setRenderError(error);
      setRender({ kind: 'idle' });
      onSpent();
    }
  }, [duration, id, language, mode, onSpent, script]);

  if (person.data === null && person.pending) {
    return (
      <>
        <header className="lt-screen-head">
          <div>
            <h1 ref={headingRef} tabIndex={-1}>
              Loading the character
            </h1>
          </div>
        </header>
        <Loading label="Reading this influencer." rows={3} height="4rem" />
      </>
    );
  }

  if (!influencer) {
    return (
      <>
        <header className="lt-screen-head">
          <div>
            <p className="lt-label">
              <button type="button" className="lt-back" onClick={onBack}>
                All influencers
              </button>
            </p>
            <h1 ref={headingRef} tabIndex={-1}>
              This influencer could not be read
            </h1>
          </div>
        </header>
        <Failed error={person.error} onRetry={person.reload} title="The influencer did not load." />
      </>
    );
  }

  const portrait = safeUrl(influencer.imageUrl);
  const list = videos.data ?? [];

  return (
    <>
      <header className="lt-screen-head">
        <div>
          <p className="lt-label">
            <button type="button" className="lt-back" onClick={onBack}>
              All influencers
            </button>
          </p>
          <div className="lt-inf-title">
            <Monogram name={influencer.name} large />
            <div>
              <h1 ref={headingRef} tabIndex={-1}>
                {influencer.name}
              </h1>
              <p>
                <span className={influencer.status === 'ready' ? 'lt-badge lt-badge-good' : 'lt-badge'}>
                  {influencer.status}
                </span>{' '}
                <span className="lt-mono lt-faint">{influencer.id}</span>
              </p>
            </div>
          </div>
          {influencer.description && <p>{influencer.description}</p>}
        </div>
        {usage !== null && <p className="lt-label lt-faint">{usageLine(usage)}</p>}
      </header>

      <section className="lt-panel" aria-labelledby={`${ids}-about`}>
        <div className="lt-section-head">
          <h2 id={`${ids}-about`}>The character</h2>
          {influencer.accounts.length > 0 && (
            <p className="lt-label lt-faint">
              Publishes from{' '}
              {influencer.accounts.map((account) => `${account.handle} (${socialPlatformName(account.network)})`).join(', ')}
            </p>
          )}
        </div>

        <dl className="lt-kv lt-kv-row">
          <div>
            <dt>Niche</dt>
            <dd>{influencer.niche ?? 'Not set'}</dd>
          </div>
          <div>
            <dt>Gender</dt>
            <dd>{influencer.gender ?? 'Not set'}</dd>
          </div>
          <div>
            <dt>Age</dt>
            <dd className="lt-num">{influencer.age ?? 'Not set'}</dd>
          </div>
          <div>
            <dt>Ethnicity</dt>
            <dd>{influencer.ethnicity ?? 'Not set'}</dd>
          </div>
          <div>
            <dt>Voice</dt>
            <dd className="lt-mono">{influencer.voiceId ?? 'Not set'}</dd>
          </div>
          <div>
            <dt>Portrait</dt>
            <dd>
              {portrait ? (
                <a href={portrait} target="_blank" rel="noreferrer noopener">
                  Open the source image
                </a>
              ) : (
                'Not set'
              )}
            </dd>
          </div>
        </dl>

        {influencer.tags.length > 0 && (
          <ul className="lt-chips lt-inf-tags">
            {influencer.tags.map((tag) => (
              <li className="lt-chip" key={tag}>
                {tag}
              </li>
            ))}
          </ul>
        )}

        {/* Consent, shown before the render form. */}
        <div className="lt-consent">
          <p className="lt-label lt-faint">Consent</p>
          <p>
            <span
              className={
                influencer.consentPermitsRender ? 'lt-badge lt-badge-good' : 'lt-badge lt-badge-bad'
              }
            >
              {CONSENT_LABEL[influencer.consentStatus ?? 'unrecorded'] ?? influencer.consentStatus}
            </span>{' '}
            {consentNote(influencer)}
          </p>
          {influencer.consentStatus !== 'not_required' && influencer.consentPermitsRender && (
            <p>
              <button
                type="button"
                className="lt-btn lt-btn-quiet"
                onClick={() => {
                  setWithdrawError(null);
                  setWithdrawProblem('');
                  setWithdrawing(true);
                }}
              >
                Withdraw consent
              </button>
            </p>
          )}

          {/*
            Delete, beside Withdraw and worded to keep them apart: withdrawing keeps everything
            made; deleting frees the presenter slot and keeps nothing.
          */}
          <p>
            <button
              type="button"
              className="lt-btn lt-btn-quiet"
              onClick={() => {
                setDeleteError(null);
                setDeleting(true);
              }}
            >
              Delete presenter
            </button>
          </p>

          {/* The launched runs the withdrawal did not reach, from the same response. */}
          {stillRunning !== null && (
            <div
              className="lt-consent-runs"
              ref={runsRef}
              tabIndex={-1}
              role="group"
              aria-label="What the withdrawal did not stop"
            >
              {stillRunning.length === 0 ? (
                <p className="lt-note">
                  Consent is withdrawn, and no launched run is still scheduled to post as{' '}
                  {influencer.name}. Every path that would make something new from this likeness is
                  refused from now on.
                </p>
              ) : (
                <>
                  <div className="lt-alert">
                    <p>
                      <strong>
                        {stillRunning.length === 1
                          ? 'One run is'
                          : `${int(stillRunning.length)} runs are`}{' '}
                        still scheduled to publish as {influencer.name}.
                      </strong>{' '}
                      Withdrawing consent refuses every new request from this moment: a video, a
                      studio render, a post, a new run. It does not reach the posts a run that was
                      already launched has scheduled: those are written, dated, and published by
                      Looptake on their own timetable. Cancelling them is left to you rather than
                      done for you, because a month pulled out of a calendar is not something
                      anyone can put back.
                    </p>
                  </div>
                  <ul className="lt-rows">
                    {stillRunning.map((run) => (
                      <li className="lt-row lt-row-alert" key={run.id}>
                        <div className="lt-row-main">
                          <p className="lt-row-title">{run.name}</p>
                          <p className="lt-row-meta">
                            <span className="lt-badge">{run.status}</span>
                          </p>
                        </div>
                        {cancelledRuns[run.id] ? (
                          <p className="lt-row-meta">{cancelledRuns[run.id]}</p>
                        ) : (
                          /* `aria-disabled` rather than `disabled`, as the pager is: pressing this
                             is what makes it inert, and a disabled button drops the focus that was
                             on it. */
                          <button
                            type="button"
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            aria-busy={cancellingRun === run.id}
                            aria-disabled={cancellingRun !== null}
                            onClick={() => {
                              if (cancellingRun === null) void cancelRun(run.id);
                            }}
                          >
                            {cancellingRun === run.id ? 'Cancelling' : 'Cancel this run'}
                          </button>
                        )}
                      </li>
                    ))}
                  </ul>
                  {cancelRunError !== null && (
                    <p className="lt-alert" role="alert">
                      {apiErrorMessage(cancelRunError)}
                    </p>
                  )}
                </>
              )}
            </div>
          )}
        </div>
      </section>

      <form className="lt-panel lt-form" onSubmit={ask} noValidate aria-labelledby={`${ids}-render`}>
        <div className="lt-section-head">
          <h2 id={`${ids}-render`}>Render a video</h2>
          <p className="lt-label lt-faint">Uses the plan by the second</p>
        </div>

        <p className="lt-dim lt-panel-lede">
          {influencer.name} delivering your script to camera, lip-synced. The script is paced to the
          duration rather than cut to it, so a long script is read faster instead of stopping
          mid-sentence.
        </p>

        {renderError !== null && !asking && (
          <p className="lt-error lt-form-error" role="alert">
            {apiErrorMessage(renderError)}
          </p>
        )}

        <div className="lt-field">
          <label htmlFor={`${ids}-script`}>Script</label>
          <textarea
            id={`${ids}-script`}
            className="lt-input"
            rows={5}
            maxLength={TEAM_LIMITS.scriptCharacters}
            value={script}
            disabled={busy}
            placeholder="A stockout does not cost you one sale. It costs you the customer who came for it."
            aria-invalid={problems.script ? true : undefined}
            aria-describedby={problems.script ? `${ids}-script-msg` : `${ids}-script-hint`}
            onChange={(event) => setScript(event.target.value)}
          />
          {problems.script ? (
            <p className="lt-field-msg" id={`${ids}-script-msg`}>
              {problems.script}
            </p>
          ) : (
            <p className="lt-field-hint lt-faint" id={`${ids}-script-hint`}>
              <span className="lt-num">{words}</span> words, about{' '}
              <span className="lt-num">{spoken}</span> seconds at{' '}
              <span className="lt-num">{SPEAKING_RATE_WPM}</span> words a minute.
              {words > 0 && spoken > duration && (
                <>
                  {' '}
                  That is longer than the <span className="lt-num">{duration}</span> seconds you are
                  paying for, so it will be read faster to fit.
                </>
              )}
            </p>
          )}
        </div>

        <div className="lt-form-grid">
          <div className="lt-field">
            <label htmlFor={`${ids}-language`}>Language</label>
            <input
              id={`${ids}-language`}
              className="lt-input"
              list={`${ids}-languages`}
              value={language}
              maxLength={16}
              disabled={busy}
              aria-invalid={problems.language ? true : undefined}
              aria-describedby={
                problems.language ? `${ids}-language-msg` : `${ids}-language-hint`
              }
              onChange={(event) => setLanguage(event.target.value)}
            />
            <datalist id={`${ids}-languages`}>
              {LANGUAGES.map((tag) => (
                <option key={tag} value={tag} />
              ))}
            </datalist>
            {problems.language ? (
              <p className="lt-field-msg" id={`${ids}-language-msg`}>
                {problems.language}
              </p>
            ) : (
              <p className="lt-field-hint lt-faint" id={`${ids}-language-hint`}>
                BCP 47 tag for the voice and the captions.
              </p>
            )}
          </div>

          <div className="lt-field">
            <label htmlFor={`${ids}-mode`}>Render mode</label>
            <input
              id={`${ids}-mode`}
              className="lt-input"
              list={`${ids}-modes`}
              value={mode}
              maxLength={32}
              disabled={busy}
              placeholder="Their usual mode"
              onChange={(event) => setMode(event.target.value)}
            />
            <datalist id={`${ids}-modes`}>
              {MODES.map((value) => (
                <option key={value} value={value} />
              ))}
            </datalist>
            <p className="lt-field-hint lt-faint">Leave it empty to use the influencer&rsquo;s usual mode.</p>
          </div>
        </div>

        {/* Duration and price together; `<output>` announces the cost as the slider moves. */}
        <div className="lt-field lt-duration">
          <label htmlFor={`${ids}-duration`}>Duration</label>
          <div className="lt-duration-row">
            <input
              id={`${ids}-duration`}
              className="lt-range"
              type="range"
              min={MIN_DURATION}
              max={MAX_DURATION}
              step={1}
              value={duration}
              disabled={busy}
              aria-describedby={`${ids}-cost`}
              onChange={(event) => setDuration(Number.parseInt(event.target.value, 10) || MIN_DURATION)}
            />
            <output className="lt-duration-value lt-num" htmlFor={`${ids}-duration`}>
              {duration}s
            </output>
          </div>
          <p className="lt-cost" id={`${ids}-cost`} role="status">
            <span>
              <strong>
                <span className="lt-num">{duration}</span> seconds: <ShareNote items={renderItems} />
              </strong>
              {short && ". This month's usage is used up, so Looptake will refuse the call"}
            </span>
          </p>
        </div>

        <div className="lt-cluster lt-form-actions">
          <button type="submit" className="lt-btn lt-btn-primary" disabled={busy} aria-busy={busy}>
            {render.kind === 'sending'
              ? 'Sending the script'
              : render.kind === 'polling'
                ? 'Rendering'
                : 'Render'}
          </button>
          {render.kind === 'polling' && (
            <button
              type="button"
              className="lt-btn lt-btn-quiet"
              onClick={() => {
                pollRef.current?.abort();
                setRender({ kind: 'idle' });
                setVideoNonce((nonce) => nonce + 1);
              }}
            >
              Stop watching
            </button>
          )}
        </div>

        <div className="lt-render-status">
          {render.kind === 'sending' && <Working label="Handing the script to the renderer." />}

          {render.kind === 'polling' && (
            <Working
              label={`Rendering ${render.videoId}. This screen checks every ${
                POLL_INTERVAL_MS / 1000
              } seconds${render.attempt > 0 ? `, ${render.attempt} so far` : ''}. Leaving the page does not stop the render.`}
            />
          )}

          {render.kind === 'ready' && (
            <div className="lt-note">
              <p className="lt-note-head" ref={resultRef} tabIndex={-1}>
                The video is ready.
              </p>
              <p>
                <span className="lt-num">{render.video.durationS ?? duration}</span> seconds. The file is on Looptake&rsquo;s object store, which this page&rsquo;s content
                policy does not let it play inline, so it opens in a tab of its own.
              </p>
              {safeUrl(render.video.videoUrl) && (
                <p>
                  <a
                    className="lt-btn lt-btn-quiet lt-btn-sm"
                    href={safeUrl(render.video.videoUrl) as string}
                    target="_blank"
                    rel="noreferrer noopener"
                  >
                    Open the MP4
                  </a>
                </p>
              )}
            </div>
          )}

          {render.kind === 'failed' && (
            <div className="lt-error">
              <p className="lt-error-title" ref={resultRef} tabIndex={-1}>
                {render.title}
              </p>
              <p>{render.body}</p>
            </div>
          )}
        </div>
      </form>

      <section aria-labelledby={`${ids}-videos`}>
        <div className="lt-section-head">
          <h2 id={`${ids}-videos`}>Videos</h2>
          <p className="lt-label lt-faint">Newest first.</p>
        </div>

        {videos.data === null && videos.pending ? (
          <Loading label="Reading this influencer's videos." rows={4} height="5rem" />
        ) : videos.error ? (
          <Failed error={videos.error} onRetry={videos.reload} title="The videos did not load." />
        ) : list.length === 0 ? (
          videoPage > 1 ? (
            <Empty
              title="Nothing on this page"
              action={
                <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => setVideoPage(1)}>
                  Back to the first page
                </button>
              }
            >
              Page {videoPage} came back empty.
            </Empty>
          ) : (
            <Empty title="No videos yet">
              Nothing has been rendered for {influencer.name}. The panel above writes the first one:
              a script, a language and a duration.
            </Empty>
          )
        ) : (
          <>
            <ul className={videos.pending ? 'lt-rows lt-refreshing' : 'lt-rows'}>
              {list.map((video) => {
                const url = safeUrl(video.videoUrl);
                const word = VIDEO_STATUS[video.status];
                return (
                  <li className="lt-row" key={video.id}>
                    <div className="lt-row-main">
                      <p className="lt-row-title">
                        <span className={word.tone}>{word.label}</span>
                        <span className="lt-num">{video.durationS ?? 0}s</span>
                        <span className="lt-faint">{video.language ?? 'en'}</span>
                      </p>
                      {video.script && <p className="lt-video-script">{video.script}</p>}
                      <p className="lt-row-meta">
                        <span className="lt-mono">{video.id}</span>
                        <span>{dateLabel(video.createdAt)}</span>
                      </p>
                    </div>
                    <div className="lt-row-actions">
                      {url ? (
                        <a
                          className="lt-btn lt-btn-quiet lt-btn-sm"
                          href={url}
                          target="_blank"
                          rel="noreferrer noopener"
                        >
                          Open the MP4
                        </a>
                      ) : (
                        <span className="lt-label lt-faint">
                          {video.status === 'failed' ? 'Refunded automatically' : 'No file yet'}
                        </span>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>

            <nav className="lt-pager" aria-label="Video pages">
              {/* `aria-disabled`, not `disabled`: pressing Next is what turns Next off, and a
                  disabled button drops the focus that was on it. */}
              <div className="lt-cluster">
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  aria-disabled={videoPage === 1 || videos.pending}
                  onClick={() => {
                    if (videoPage > 1 && !videos.pending) {
                      setVideoPage((current) => Math.max(1, current - 1));
                    }
                  }}
                >
                  Previous
                </button>
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  aria-disabled={list.length < VIDEO_LIMIT || videos.pending}
                  onClick={() => {
                    if (list.length >= VIDEO_LIMIT && !videos.pending) {
                      setVideoPage((current) => current + 1);
                    }
                  }}
                >
                  Next
                </button>
              </div>
              <p className="lt-pager-count">
                Page <span className="lt-num">{videoPage}</span>
                {' · '}
                {list.length === VIDEO_LIMIT
                  ? `a full page of ${VIDEO_LIMIT} came back, so there is at least one more`
                  : 'last page: fewer came back than a full page holds'}
              </p>
            </nav>
          </>
        )}
      </section>

      <Confirm
        open={asking}
        busy={render.kind === 'sending'}
        error={renderError}
        title={`Render ${duration} seconds?`}
        confirmLabel="Render"
        busyLabel="Starting the render"
        cancelLabel="Not now"
        cost={<ShareNote items={renderItems} />}
        onCancel={() => {
          if (render.kind === 'sending') return;
          setAsking(false);
          setRenderError(null);
        }}
        onConfirm={() => void start()}
      >
        <p>
          <strong className="lt-num">{duration}</strong> seconds. Their share of the month is held
          when the render starts, and a failed render releases it automatically.
        </p>
        <p>
          {influencer.name} will say <strong className="lt-num">{words}</strong>{' '}
          {words === 1 ? 'word' : 'words'} in {language.trim() || 'en'}
          {spoken > duration ? ', read faster than usual to fit the duration you chose' : ''}.
        </p>
        {short && <p>This month&rsquo;s usage is used up, so Looptake will refuse the call.</p>}
      </Confirm>

      <Confirm
        open={withdrawing}
        busy={withdrawBusy}
        error={withdrawError}
        tone="danger"
        title={`Withdraw consent for ${influencer.name}?`}
        confirmLabel="Withdraw consent"
        busyLabel="Recording the withdrawal"
        cancelLabel="Not now"
        onCancel={() => {
          if (withdrawBusy) return;
          setWithdrawing(false);
          setWithdrawError(null);
        }}
        onConfirm={() => void withdraw()}
      >
        <p>
          No new video will render from this likeness afterwards. Videos already rendered are not
          deleted by this, and the character stays in your library as a record of what was made.
        </p>
        {/* Said before the button: launched runs keep publishing posts they already scheduled. */}
        <p>
          A run that is already launched keeps publishing the posts it has scheduled. Looptake lists
          any that are as soon as this is recorded, with a way to cancel each one; it will not
          cancel them for you.
        </p>
        <p>
          It cannot be undone from this screen: re-attesting needs the subject&rsquo;s release
          lodged through the API again.
        </p>
        <div className="lt-field">
          <label htmlFor={`${ids}-withdraw`}>Why, in your own words</label>
          <textarea
            id={`${ids}-withdraw`}
            className="lt-input"
            rows={3}
            maxLength={1000}
            value={withdrawStatement}
            disabled={withdrawBusy}
            placeholder="The subject asked us to stop using their likeness."
            aria-invalid={withdrawProblem ? true : undefined}
            aria-describedby={withdrawProblem ? `${ids}-withdraw-msg` : undefined}
            onChange={(event) => setWithdrawStatement(event.target.value)}
          />
          {withdrawProblem ? (
            <p className="lt-field-msg" id={`${ids}-withdraw-msg`}>
              {withdrawProblem}
            </p>
          ) : (
            <p className="lt-field-hint lt-faint">
              Recorded against the withdrawal and kept. It is the only place the reason for it will
              exist.
            </p>
          )}
        </div>
      </Confirm>

      <Confirm
        open={deleting}
        busy={deleteBusy}
        error={deleteError}
        tone="danger"
        title={`Delete ${influencer.name}?`}
        confirmLabel="Delete presenter"
        busyLabel="Deleting"
        cancelLabel="Keep it"
        onCancel={() => {
          if (deleteBusy) return;
          setDeleting(false);
          setDeleteError(null);
        }}
        onConfirm={() => void remove()}
        cost={
          /* The cost box, because what this press throws away is not the presenter. */
          <p>
            Every video rendered from {influencer.name} is deleted with it. What they used of the
            plan is not given back.
          </p>
        }
      >
        <p>
          This frees one of the team&apos;s {MAX_INFLUENCERS} presenter slots. The slot is what a presenter holds whether or
          not you are still using it, so deleting is the only way to get one back.
        </p>
        <p>
          Posts already published are not touched. They keep their video, their caption, their
          analytics and their place in your calendar. What they lose is the link back to{' '}
          {influencer.name}: once the presenter is gone, a post can no longer name who it was
          published as. Your activity log keeps the record of the deletion.
        </p>
        {influencer.consentStatus !== 'not_required' && (
          <p>
            The consent history for this likeness is deleted too, which is what makes this the right
            action when the subject has asked to be erased. The record that a release was attested,
            and the fingerprint of the document itself, stay in your activity log; the release stays
            in storage. Neither carries the subject&rsquo;s name.
          </p>
        )}
        <p>
          Nothing is given back, and it cannot be undone. Withdrawing consent instead stops new videos
          being made while keeping everything that already exists.
        </p>
      </Confirm>
    </>
  );
}
