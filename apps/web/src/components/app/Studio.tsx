/**
 * The content studio: fourteen render endpoints, one screen, forms generated from
 * `data/api-spec.ts` so they cannot drift from the API (at the cost of shipping the registry).
 *
 * Every submit is confirmed with the price. The download poll treats 409 as progress (the first
 * call starts packaging). The month's usage is re-read from the API, never computed here.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
import {
  API_V1,
  ApiError,
  apiErrorMessage,
  apiRequest,
  field,
  needsAccount,
} from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import { endpointsFor, STUDIO_ENDPOINT_COUNT } from '../../data/api-spec';
import type { Endpoint, Field } from '../../data/api-spec';
import { unitUsd } from '../../data/plans';
import { isUsedUp, parseUsage, usageLine } from '../../lib/usage';
import type { Usage } from '../../lib/usage';
import { num, str } from './parse';
import { int } from './format';
import Confirm from './Confirm.tsx';
import ShareNote from './ShareNote';
import { flatItems } from './useShare';
import { Empty, LoopMark } from './ScreenState.tsx';
import { RunVerifyPrompt } from './VerifyPrompt';

/** The `POST /content/*` endpoints, in registry order. `STUDIO_ENDPOINT_COUNT` is how many. */
const STUDIO_ENDPOINTS = endpointsFor('studio');

/** What one studio render uses of the plan, at the provider's price. */
const STUDIO_ITEMS = flatItems('studio_render', unitUsd('studio_render'));

/**
 * Render polling: every three seconds for up to five minutes. The content id is printed either
 * way, so the work can be found later.
 */
const POLL_INTERVAL_MS = 3_000;
const POLL_MAX_ATTEMPTS = 100;

/** The download poll. Fewer attempts, because by now the media exists or is being written. */
const DOWNLOAD_INTERVAL_MS = 3_000;
const DOWNLOAD_MAX_ATTEMPTS = 20;

/**
 * Fields whose value is prose and needs a textarea. A field missing here gets a single-line input,
 * which still works.
 */
const PROSE_FIELDS: ReadonlySet<string> = new Set([
  'script',
  'prompt',
  'caption',
  'scene',
  'appearance',
  'instruction',
]);

type GroupId = 'brand' | 'script' | 'media';

/**
 * What a format asks of you, derived from its required fields.
 */
function groupOf(endpoint: Endpoint): GroupId {
  const required = (endpoint.body ?? []).filter((f) => f.required);
  if (required.length === 0) return 'brand';
  return required.some((f) => f.format === 'uri') ? 'media' : 'script';
}

const GROUPS: readonly { readonly id: GroupId; readonly title: string; readonly blurb: string }[] = [
  {
    id: 'brand',
    title: 'Nothing required',
    blurb:
      'Written from the brand context Looptake read off your website. A prompt steers one; leaving it out is a valid choice.',
  },
  {
    id: 'script',
    title: 'You write the script',
    blurb:
      'A presenter delivers your words. Write them the way you would say them out loud, not the way you would write them down.',
  },
  {
    id: 'media',
    title: 'You bring the footage',
    blurb:
      'These build on files you already have. Every URL has to be publicly reachable when you press the button, because that is when Looptake fetches it.',
  },
];

type FormValues = Record<string, string | boolean>;

interface Reservation {
  readonly endpoint: Endpoint;
  readonly body: Record<string, unknown>;
}

type BalanceState =
  | { readonly kind: 'loading' }
  | {
      readonly kind: 'ready';
      /** Null when `GET /me` answered without a usage document. */
      readonly usage: Usage | null;
      readonly workspaceId: string | null;
      readonly workspaceName: string | null;
    }
  | { readonly kind: 'error'; readonly error: unknown };

type ActiveJob =
  | { readonly kind: 'submitting'; readonly endpoint: Endpoint }
  | {
      readonly kind: 'rendering';
      readonly endpoint: Endpoint;
      readonly contentId: string;
      readonly attempt: number;
    }
  | {
      readonly kind: 'downloading';
      readonly endpoint: Endpoint;
      readonly contentId: string;
      readonly attempt: number;
    };

interface DoneJob {
  readonly key: string;
  readonly endpoint: Endpoint;
  readonly contentId: string | null;
  readonly outcome: 'ready' | 'failed';
  readonly headline: string;
  readonly detail: string;
  readonly downloadUrl: string | null;
  readonly bytes: number | null;
  readonly expiresAt: string | null;
}

// ── reading what came back ──────────────────────────────────────────────────

/** The id a 202 hands back. The studio answers `contentId`; `GET /content/{id}` answers `id`. */
function contentIdOf(data: unknown): string | null {
  return str(data, 'contentId') ?? str(data, 'id');
}

function renderStatusOf(data: unknown): string | null {
  return str(data, 'renderStatus') ?? str(data, 'status');
}

/**
 * A URL that is safe to put in an `href`: http or https only, even from our own API.
 */
function safeUrl(candidate: unknown): string | null {
  if (typeof candidate !== 'string' || candidate.length === 0) return null;
  try {
    const parsed = new URL(candidate, window.location.origin);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? candidate : null;
  } catch {
    return null;
  }
}

/** A promise that settles after `ms`, or rejects the moment the caller gives up. */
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

// ── naming and formatting ───────────────────────────────────────────────────

/** `character-swap` → `Character swap`. Derived, so a new endpoint needs no second name. */
function slugTitle(endpoint: Endpoint): string {
  const slug = endpoint.path.split('/').pop() ?? endpoint.path;
  const words = slug.split('-').join(' ');
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** `characterImageUrl` → `Character image URL`. */
function labelFor(name: string): string {
  const spaced = name
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/\bUrl\b/gi, 'URL')
    .replace(/\bId\b/g, 'id');
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

/** Decimal rather than binary units, because that is what a CDN reports a file as. */
function bytesLabel(bytes: number): string {
  if (bytes < 1_000) return `${int(bytes)} B`;
  if (bytes < 1_000_000) return `${Math.round(bytes / 1_000)} KB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** A wall-clock time in the reader's own zone. A signed link expires locally or not at all. */
function timeLabel(iso: string): string | null {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return null;
  return new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit' }).format(at);
}

// ── the generated form ──────────────────────────────────────────────────────

function initialValues(endpoint: Endpoint): FormValues {
  const values: FormValues = {};
  for (const spec of endpoint.body ?? []) {
    if (spec.type === 'boolean') values[spec.name] = spec.default === true;
    else values[spec.name] = spec.default === undefined ? '' : String(spec.default);
  }
  return values;
}

/**
 * Validation, limited to what the API also enforces: required, `uri`, and integer ranges.
 */
function validate(endpoint: Endpoint, values: FormValues): Record<string, string> {
  const errors: Record<string, string> = {};

  for (const spec of endpoint.body ?? []) {
    const raw = values[spec.name];
    if (typeof raw === 'boolean') continue;
    const value = (raw ?? '').trim();

    if (value === '') {
      if (spec.required) errors[spec.name] = 'This one is required. The render cannot start without it.';
      continue;
    }

    if (spec.format === 'uri') {
      let parsed: URL | null = null;
      try {
        parsed = new URL(value);
      } catch {
        parsed = null;
      }
      if (parsed === null || (parsed.protocol !== 'https:' && parsed.protocol !== 'http:')) {
        errors[spec.name] = 'Use a full URL starting with https:// that Looptake can fetch.';
      }
      continue;
    }

    if (spec.type === 'integer') {
      if (!/^\d+$/.test(value)) {
        errors[spec.name] = 'Use a whole number.';
        continue;
      }
      const parsed = Number.parseInt(value, 10);
      if (spec.min !== undefined && parsed < spec.min) {
        errors[spec.name] = `The lowest this accepts is ${spec.min}.`;
      } else if (spec.max !== undefined && parsed > spec.max) {
        errors[spec.name] = `The highest this accepts is ${spec.max}.`;
      }
      continue;
    }

    if (spec.values?.length && !spec.values.includes(value)) {
      errors[spec.name] = `Pick one of: ${spec.values.join(', ')}.`;
    }
  }

  return errors;
}

/** The request body: typed values, and nothing at all for a field left blank. */
function bodyFrom(endpoint: Endpoint, values: FormValues): Record<string, unknown> {
  const body: Record<string, unknown> = {};

  for (const spec of endpoint.body ?? []) {
    const raw = values[spec.name];

    if (typeof raw === 'boolean') {
      body[spec.name] = raw;
      continue;
    }

    const value = (raw ?? '').trim();
    if (value === '') continue;

    if (spec.type === 'integer') body[spec.name] = Number.parseInt(value, 10);
    else if (spec.type === 'array') {
      body[spec.name] = value
        .split('\n')
        .map((line) => line.trim())
        .filter((line) => line.length > 0);
    } else body[spec.name] = value;
  }

  return body;
}

export default function Studio() {
  const ids = useId();
  const panelHeadingId = `${ids}-panel`;
  const sessionHeadingId = `${ids}-session`;

  const [balance, setBalance] = useState<BalanceState>({ kind: 'loading' });
  const [selected, setSelected] = useState<Endpoint | null>(null);
  const [values, setValues] = useState<FormValues>({});
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [active, setActive] = useState<ActiveJob | null>(null);
  const [done, setDone] = useState<readonly DoneJob[]>([]);

  const jobAbort = useRef<AbortController | null>(null);
  const balanceAbort = useRef<AbortController | null>(null);
  const reservation = useRef<Reservation | null>(null);
  const cardRefs = useRef(new Map<string, HTMLButtonElement>());
  const fieldRefs = useRef(new Map<string, HTMLElement>());
  const resultRefs = useRef(new Map<string, HTMLElement>());
  const openedFrom = useRef<string | null>(null);
  const panelHeading = useRef<HTMLHeadingElement>(null);
  const formErrorRef = useRef<HTMLParagraphElement>(null);
  const statusRef = useRef<HTMLDivElement>(null);

  const grouped = useMemo(
    () =>
      GROUPS.map((group) => ({
        ...group,
        endpoints: STUDIO_ENDPOINTS.filter((endpoint) => groupOf(endpoint) === group.id),
      })),
    [],
  );

  const busy = active !== null;

  /**
   * The workspace named in the address bar, if any, read on mount (no `window` on the server).
   */
  const [selectedWorkspace, setSelectedWorkspace] = useState<string | null>(null);
  useEffect(() => setSelectedWorkspace(currentWorkspaceId()), []);

  const refreshBalance = useCallback(async () => {
    balanceAbort.current?.abort();
    const controller = new AbortController();
    balanceAbort.current = controller;

    // The previous number stays on screen while the next one is in flight. A balance that blinks
    // back to a skeleton after every render reads as a number nobody is sure of.
    setBalance((previous) => (previous.kind === 'ready' ? previous : { kind: 'loading' }));

    try {
      const me = await apiRequest<unknown>('GET', `${API_V1}/me`, { signal: controller.signal });
      setBalance({
        kind: 'ready',
        usage: parseUsage(field(me, 'usage')),
        workspaceId: str(field(me, 'defaultWorkspace'), 'id'),
        workspaceName: str(field(me, 'defaultWorkspace'), 'name'),
      });
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') return;
      setBalance({ kind: 'error', error });
    }
  }, []);

  useEffect(() => {
    void refreshBalance();
    return () => {
      jobAbort.current?.abort();
      balanceAbort.current?.abort();
    };
  }, [refreshBalance]);

  /*
    When a job starts, focus moves to the status region.
  */
  useEffect(() => {
    if (active?.kind === 'submitting') statusRef.current?.focus();
  }, [active?.kind]);

  /*
    A finished job moves focus to its result, unless the person is typing. The newest entry is
    found by key, not position. The status strip is a live region either way.
  */
  useEffect(() => {
    const newest = done[0];
    if (!newest) return;
    const focused = document.activeElement;
    const typing =
      focused instanceof HTMLElement &&
      (focused.tagName === 'INPUT' || focused.tagName === 'TEXTAREA' || focused.isContentEditable);
    if (!typing) resultRefs.current.get(newest.key)?.focus();
  }, [done]);

  const finish = useCallback((entry: DoneJob) => {
    setActive(null);
    setDone((previous) => [entry, ...previous]);
  }, []);

  /**
   * Submit, poll to a terminal render status, then poll the download to a 200. One async sequence;
   * it keeps running if the view changes.
   */
  const run = useCallback(
    async (endpoint: Endpoint, body: Record<string, unknown>) => {
      jobAbort.current?.abort();
      const controller = new AbortController();
      jobAbort.current = controller;

      const key = `${endpoint.id}-${Date.now()}`;
      setActive({ kind: 'submitting', endpoint });

      try {
        const accepted = await apiRequest<unknown>('POST', `${API_V1}${endpoint.path}`, {
          body,
          signal: controller.signal,
          // The registry says this endpoint honours the header, and this call spends money: a
          // retry after a timeout replays the stored answer instead of rendering twice.
          idempotent: endpoint.idempotent,
        });

        const contentId = contentIdOf(accepted);
        if (contentId === null) {
          finish({
            key,
            endpoint,
            contentId: null,
            outcome: 'failed',
            headline: 'Looptake accepted the job but did not say where to find it.',
            detail:
              'The reply carried no content id, so there is nothing to poll. That is a fault on our side. Check the asset library before starting it again.',
            downloadUrl: null,
            bytes: null,
            expiresAt: null,
          });
          void refreshBalance();
          return;
        }

        // The render holds part of the month from here on, so the figure on screen is stale.
        void refreshBalance();
        setActive({ kind: 'rendering', endpoint, contentId, attempt: 0 });

        let ready = false;
        for (let attempt = 1; attempt <= POLL_MAX_ATTEMPTS; attempt += 1) {
          await sleep(POLL_INTERVAL_MS, controller.signal);
          const content = await apiRequest<unknown>('GET', `${API_V1}/content/${contentId}`, {
            signal: controller.signal,
          });
          const status = renderStatusOf(content);

          if (status === 'ready') {
            ready = true;
            break;
          }

          if (status === 'failed') {
            finish({
              key,
              endpoint,
              contentId,
              outcome: 'failed',
              headline: 'The render failed.',
              detail: 'The worker that detected it released what the render held, so it used nothing. A second attempt starts a fresh render rather than resuming this one.',
              downloadUrl: null,
              bytes: null,
              expiresAt: null,
            });
            void refreshBalance();
            return;
          }

          setActive({ kind: 'rendering', endpoint, contentId, attempt });
        }

        if (!ready) {
          finish({
            key,
            endpoint,
            contentId,
            outcome: 'failed',
            headline: 'Looptake stopped waiting.',
            detail: `This screen watched for ${Math.round((POLL_INTERVAL_MS * POLL_MAX_ATTEMPTS) / 60_000)} minutes. The render may still finish: it keeps this content id, and the piece appears in your library when it does.`,
            downloadUrl: null,
            bytes: null,
            expiresAt: null,
          });
          void refreshBalance();
          return;
        }

        setActive({ kind: 'downloading', endpoint, contentId, attempt: 0 });

        /*
          The download poll. The first call starts packaging and answers 409, so 409 means progress.
        */
        for (let attempt = 1; attempt <= DOWNLOAD_MAX_ATTEMPTS; attempt += 1) {
          try {
            const media = await apiRequest<unknown>(
              'GET',
              `${API_V1}/content/${contentId}/download`,
              { signal: controller.signal },
            );
            const url = safeUrl(field(media, 'url'));
            const bytes = num(media, 'bytes', 0);
            finish({
              key,
              endpoint,
              contentId,
              outcome: 'ready',
              headline: `${slugTitle(endpoint)} is ready.`,
              detail: url
                ? 'The link below is signed and short-lived. Download it or leave it: the piece stays in your library either way.'
                : 'The render finished, but Looptake returned no download link. The piece is in your library under this content id.',
              downloadUrl: url,
              bytes: bytes > 0 ? bytes : null,
              expiresAt: str(media, 'expiresAt'),
            });
            void refreshBalance();
            return;
          } catch (error) {
            if (error instanceof ApiError && error.type === 'conflict') {
              setActive({ kind: 'downloading', endpoint, contentId, attempt });
              await sleep(DOWNLOAD_INTERVAL_MS, controller.signal);
              continue;
            }
            throw error;
          }
        }

        finish({
          key,
          endpoint,
          contentId,
          outcome: 'ready',
          headline: `${slugTitle(endpoint)} rendered, and the file is still being packaged.`,
          detail:
            'The render finished. The download was still being prepared when this screen stopped asking for it. Open the piece from your library in a minute.',
          downloadUrl: null,
          bytes: null,
          expiresAt: null,
        });
        void refreshBalance();
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        const broke = error instanceof ApiError && error.type === 'usage_limit_reached';
        finish({
          key,
          endpoint,
          contentId: null,
          outcome: 'failed',
          headline: broke ? "This month's usage cannot cover this render." : 'The render did not start.',
          detail: apiErrorMessage(error),
          downloadUrl: null,
          bytes: null,
          expiresAt: null,
        });
        void refreshBalance();
      }
    },
    [finish, refreshBalance],
  );

  const openFormat = useCallback((endpoint: Endpoint) => {
    openedFrom.current = endpoint.id;
    fieldRefs.current.clear();
    setSelected(endpoint);
    setValues(initialValues(endpoint));
    setFieldErrors({});
    setFormError(null);
    // The heading takes focus rather than the first input: a person arriving here has to be told
    // which of fourteen forms opened before being dropped into a field.
    queueMicrotask(() => panelHeading.current?.focus());
  }, []);

  const closeFormat = useCallback(() => {
    const from = openedFrom.current;
    setSelected(null);
    setFieldErrors({});
    setFormError(null);
    queueMicrotask(() => {
      if (from) cardRefs.current.get(from)?.focus();
    });
  }, []);

  const onSubmit = useCallback(
    (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      if (selected === null) return;

      if (busy) {
        setFormError(
          'A render is already running. This screen runs one at a time.',
        );
        queueMicrotask(() => formErrorRef.current?.focus());
        return;
      }

      const errors = validate(selected, values);
      setFieldErrors(errors);
      const names = Object.keys(errors);
      if (names.length > 0) {
        setFormError(
          names.length === 1
            ? 'One field needs fixing before this can be sent.'
            : `${names.length} fields need fixing before this can be sent.`,
        );
        const first = (selected.body ?? []).find((spec) => errors[spec.name])?.name;
        queueMicrotask(() => {
          if (first) fieldRefs.current.get(first)?.focus();
          else formErrorRef.current?.focus();
        });
        return;
      }

      setFormError(null);
      reservation.current = { endpoint: selected, body: bodyFrom(selected, values) };
      setConfirming(true);
    },
    [busy, selected, values],
  );

  const confirmSpend = useCallback(() => {
    const pending = reservation.current;
    setConfirming(false);
    if (pending === null) return;
    void run(pending.endpoint, pending.body);
  }, [run]);

  const cancelSpend = useCallback(() => setConfirming(false), []);

  // ── one field, rendered from its registry entry ───────────────────────────

  function setValue(name: string, value: string | boolean) {
    setValues((previous) => ({ ...previous, [name]: value }));
    setFieldErrors((previous) => {
      if (!previous[name]) return previous;
      const next = { ...previous };
      delete next[name];
      return next;
    });
  }

  function registerField(name: string, node: HTMLElement | null) {
    if (node) fieldRefs.current.set(name, node);
    else fieldRefs.current.delete(name);
  }

  function renderField(spec: Field): ReactNode {
    const controlId = `${ids}-${spec.name}`;
    const hintId = `${controlId}-hint`;
    const errorId = `${controlId}-error`;
    const message = fieldErrors[spec.name];
    const describedBy = message ? `${hintId} ${errorId}` : hintId;
    const raw = values[spec.name];
    const text = typeof raw === 'string' ? raw : '';

    const hint = (
      <>
        <p className="lt-field-hint lt-faint" id={hintId}>
          {spec.description}
          {spec.type === 'array' ? ' One value per line.' : ''}
        </p>
        {message ? (
          <p className="lt-field-msg" id={errorId}>
            {message}
          </p>
        ) : null}
      </>
    );

    if (spec.type === 'boolean') {
      return (
        <div className="lt-studio-check" key={spec.name}>
          <input
            id={controlId}
            type="checkbox"
            checked={raw === true}
            ref={(node) => {
              registerField(spec.name, node);
            }}
            aria-describedby={describedBy}
            onChange={(event) => setValue(spec.name, event.target.checked)}
          />
          <label htmlFor={controlId}>{labelFor(spec.name)}</label>
          <div className="lt-studio-check-hint">{hint}</div>
        </div>
      );
    }

    const label = (
      <label htmlFor={controlId}>
        {labelFor(spec.name)}{' '}
        {spec.required ? (
          <span className="lt-studio-req">Required</span>
        ) : (
          <span className="lt-faint">optional</span>
        )}
      </label>
    );

    if (spec.values?.length) {
      return (
        <div className="lt-field" key={spec.name}>
          {label}
          <select
            id={controlId}
            className="lt-select"
            value={text}
            ref={(node) => {
              registerField(spec.name, node);
            }}
            aria-describedby={describedBy}
            aria-invalid={message ? true : undefined}
            onChange={(event) => setValue(spec.name, event.target.value)}
          >
            {!spec.required && <option value="">Not set</option>}
            {spec.values.map((option) => (
              <option key={option} value={option}>
                {option}
              </option>
            ))}
          </select>
          {hint}
        </div>
      );
    }

    if (spec.type === 'array' || PROSE_FIELDS.has(spec.name)) {
      return (
        <div className="lt-field" key={spec.name}>
          {label}
          <textarea
            id={controlId}
            className="lt-input"
            rows={spec.type === 'array' ? 3 : 4}
            value={text}
            ref={(node) => {
              registerField(spec.name, node);
            }}
            aria-describedby={describedBy}
            aria-invalid={message ? true : undefined}
            onChange={(event) => setValue(spec.name, event.target.value)}
          />
          {hint}
        </div>
      );
    }

    const isUri = spec.format === 'uri';
    const isNumber = spec.type === 'integer';

    return (
      <div className="lt-field" key={spec.name}>
        {label}
        <input
          id={controlId}
          className="lt-input"
          /* `type="url"` gets the right keyboard on a phone. A number stays `text` with a numeric
             input mode: `type="number"` adds a spinner nobody wants on a duration and accepts
             `1e3` as a value. */
          type={isUri ? 'url' : 'text'}
          inputMode={isNumber ? 'numeric' : isUri ? 'url' : undefined}
          placeholder={isUri ? 'https://' : undefined}
          value={text}
          ref={(node) => {
            registerField(spec.name, node);
          }}
          aria-describedby={describedBy}
          aria-invalid={message ? true : undefined}
          onChange={(event) => setValue(spec.name, event.target.value)}
        />
        {hint}
      </div>
    );
  }

  // ── the screen ────────────────────────────────────────────────────────────

  const usage = balance.kind === 'ready' ? balance.usage : null;
  const short = usage !== null && isUsedUp(usage);

  /*
    The studio endpoints take no `workspaceId` (checked against the registry), so renders go to the
    default workspace; the screen says so when another is selected.
  */
  const scoped = (selected?.body ?? []).some((spec) => spec.name === 'workspaceId');
  const otherWorkspace =
    !scoped &&
    balance.kind === 'ready' &&
    selectedWorkspace !== null &&
    balance.workspaceId !== null &&
    selectedWorkspace !== balance.workspaceId;
  const filedUnder = balance.kind === 'ready' ? (balance.workspaceName ?? 'your default workspace') : 'your default workspace';

  return (
    <div className="lt-screen lt-studio">
      <header className="lt-screen-head">
        <div>
          <h1>Content studio</h1>
          <p>
            {STUDIO_ENDPOINT_COUNT} renders that generate media. Each one uses part of your plan,
            says how much before you press anything, and uses nothing if it fails. Nothing here
            publishes to an account.
          </p>
        </div>
      </header>

      {/* The studio bar: the month's usage and the running job, sticky at the top. */}
      <div className="lt-studio-bar">
        <p className="lt-studio-credits">
          <span className="lt-stat-label">This month</span>
          {balance.kind === 'loading' ? (
            <>
              <span className="lt-skel lt-studio-credits-skel" aria-hidden="true" />
              <span className="lt-sr-only">Reading the month's usage.</span>
            </>
          ) : usage !== null ? (
            <span className="lt-studio-figure lt-num">{usageLine(usage)}</span>
          ) : (
            <span className="lt-studio-figure lt-studio-unknown">Unknown</span>
          )}
          <span className="lt-label lt-faint">
            Re-read after every render
          </span>
        </p>

        <div
          className="lt-studio-status"
          role="status"
          aria-live="polite"
          tabIndex={-1}
          ref={statusRef}
        >
          {active === null ? (
            /* The last outcome, not a blank idle line, once there has been one: this strip is the
               live region, so it is what announces a render that finished while the reader was
               somewhere else on the screen. */
            done[0] ? (
              <p className="lt-label">
                <span
                  className={done[0].outcome === 'ready' ? 'lt-badge lt-badge-good' : 'lt-badge lt-badge-bad'}
                >
                  {done[0].outcome === 'ready' ? 'Ready' : 'Not rendered'}
                </span>{' '}
                {done[0].headline} Nothing else is running.
              </p>
            ) : (
              <p className="lt-label lt-faint">
                No render is running. Nothing runs until you confirm, and a render that fails uses
                nothing.
              </p>
            )
          ) : (
            <p className="lt-working lt-studio-working">
              <LoopMark />
              <span>
                <strong>{slugTitle(active.endpoint)}</strong>
                {active.kind === 'submitting' && ' is going to the renderer.'}
                {active.kind === 'rendering' && (
                  <>
                    {' is rendering as '}
                    <span className="lt-mono">{active.contentId}</span>. This screen checks every{' '}
                    <span className="lt-num">{POLL_INTERVAL_MS / 1000}</span> seconds and will not
                    lose it while you wait.
                  </>
                )}
                {active.kind === 'downloading' && (
                  <>
                    {' finished. Looptake is packaging the file for '}
                    <span className="lt-mono">{active.contentId}</span>. Asking for a download is
                    what starts that, so a short wait here is the normal path rather than a fault.
                  </>
                )}
              </span>
            </p>
          )}
        </div>

        {short && (
          <a className="lt-btn lt-btn-quiet lt-btn-sm lt-studio-topup" href="/app/settings/billing">
            Plan and billing
          </a>
        )}
      </div>

      {balance.kind === 'error' && (
        <div className="lt-error" role="alert">
          <p className="lt-error-title">The month's usage could not be read.</p>
          <p>{apiErrorMessage(balance.error)}</p>
          <p>
            You can still start a render. The API decides whether the month can cover it, not this
            screen.
          </p>
          {needsAccount(balance.error) ? (
            <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/sign-in">
              Sign in
            </a>
          ) : (
            <button
              type="button"
              className="lt-btn lt-btn-quiet lt-btn-sm"
              onClick={() => void refreshBalance()}
            >
              Try again
            </button>
          )}
        </div>
      )}

      {selected === null ? (
        <div className="lt-studio-gallery">
          {grouped.map((group) => (
            <section key={group.id} aria-labelledby={`${ids}-${group.id}`}>
              <div className="lt-section-head">
                <h2 id={`${ids}-${group.id}`}>{group.title}</h2>
                <p className="lt-label lt-faint lt-studio-count">
                  <span className="lt-num">{group.endpoints.length}</span> renders
                </p>
              </div>
              <p className="lt-dim lt-studio-group-blurb">{group.blurb}</p>
              <ul className="lt-studio-grid">
                {group.endpoints.map((endpoint) => {
                  const required = (endpoint.body ?? []).filter((f) => f.required).length;
                  return (
                    <li key={endpoint.id}>
                      <button
                        type="button"
                        className="lt-studio-card"
                        ref={(node) => {
                          if (node) cardRefs.current.set(endpoint.id, node);
                          else cardRefs.current.delete(endpoint.id);
                        }}
                        onClick={() => openFormat(endpoint)}
                      >
                        <span className="lt-studio-card-title">{slugTitle(endpoint)}</span>
                        <span className="lt-dim lt-studio-card-summary">{endpoint.summary}</span>
                        <span className="lt-studio-card-foot">
                          <span className="lt-badge">Uses your plan</span>
                          <span className="lt-label lt-faint">
                            {required === 0
                              ? 'no required fields'
                              : `${required} required field${required === 1 ? '' : 's'}`}
                          </span>
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </section>
          ))}
        </div>
      ) : (
        <section className="lt-panel lt-studio-panel" aria-labelledby={panelHeadingId}>
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm lt-studio-back" onClick={closeFormat}>
            All formats
          </button>

          <h2 id={panelHeadingId} tabIndex={-1} ref={panelHeading}>
            {slugTitle(selected)}
          </h2>
          <p className="lt-dim lt-studio-panel-lede">{selected.description}</p>

          <p className="lt-cost lt-studio-cost">
            <ShareNote items={STUDIO_ITEMS} />
            <span className="lt-faint">
              Held when you confirm on the next step. A render that fails uses nothing.
            </span>
          </p>

          {otherWorkspace && (
            <p className="lt-label lt-faint lt-studio-scope">
              This endpoint takes no workspace field, so the piece is filed under {filedUnder} even
              though the address bar names another workspace.
            </p>
          )}

          <form className="lt-studio-form" onSubmit={onSubmit} noValidate>
            {formError && (
              <p className="lt-error lt-studio-form-error" ref={formErrorRef} tabIndex={-1} role="alert">
                {formError}
              </p>
            )}
            <RunVerifyPrompt />

            {(selected.body ?? []).map(renderField)}

            <div className="lt-cluster lt-studio-actions">
              <button type="submit" className="lt-btn lt-btn-primary" aria-busy={busy}>
                Review and render
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-quiet"
                onClick={() => {
                  setValues(initialValues(selected));
                  setFieldErrors({});
                  setFormError(null);
                }}
              >
                Reset fields
              </button>
            </div>

            {/* Stated before the press; the button stays enabled. */}
            {busy && (
              <p className="lt-label lt-faint">
                A render is already running. This screen runs one at a time.
              </p>
            )}
          </form>
        </section>
      )}

      <section aria-labelledby={sessionHeadingId}>
        <div className="lt-section-head">
          <h2 id={sessionHeadingId}>This session</h2>
          {done.length > 0 && (
            <p className="lt-label lt-faint">
              <span className="lt-num">{done.length}</span> started from this tab
            </p>
          )}
        </div>

        {done.length === 0 ? (
          <Empty
            title="Nothing rendered from this tab yet"
            action={
              <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/assets">
                Open the asset library
              </a>
            }
          >
            Pick a format above. Looptake shows the fields it needs, states the price, and asks once
            more before it spends anything. A finished piece stays in your library whether or not
            you download it here, and the library is where the clips and images these formats draw
            on are kept.
          </Empty>
        ) : (
          <ul className="lt-rows">
            {done.map((entry) => {
              const expiry = entry.expiresAt === null ? null : timeLabel(entry.expiresAt);
              /* One focus target per result: the download link when there is one, the headline
                 when there is not. Whichever renders is the thing worth arriving on. */
              const register = (node: HTMLElement | null) => {
                if (node) resultRefs.current.set(entry.key, node);
                else resultRefs.current.delete(entry.key);
              };

              return (
                <li
                  key={entry.key}
                  className={entry.outcome === 'failed' ? 'lt-row lt-row-alert' : 'lt-row'}
                >
                  <div className="lt-row-main">
                    <p className="lt-row-title">
                      <span
                        className={entry.outcome === 'ready' ? 'lt-badge lt-badge-good' : 'lt-badge lt-badge-bad'}
                      >
                        {entry.outcome === 'ready' ? 'Ready' : 'Not rendered'}
                      </span>
                      {entry.downloadUrl === null ? (
                        <span
                          tabIndex={-1}
                          ref={(node) => {
                            register(node);
                          }}
                        >
                          {entry.headline}
                        </span>
                      ) : (
                        <span>{entry.headline}</span>
                      )}
                    </p>
                    <p className="lt-dim lt-studio-detail">{entry.detail}</p>
                    <p className="lt-row-meta">
                      <span>{slugTitle(entry.endpoint)}</span>
                      {entry.contentId && <span className="lt-mono">{entry.contentId}</span>}
                      {entry.bytes !== null && <span className="lt-num">{bytesLabel(entry.bytes)}</span>}
                      {expiry && <span>link expires {expiry}</span>}
                    </p>
                  </div>

                  {entry.downloadUrl && (
                    <div className="lt-row-actions">
                      <a
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        href={entry.downloadUrl}
                        download
                        ref={(node) => {
                          register(node);
                        }}
                      >
                        Download the file
                      </a>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* Mounted only with a format chosen, so the dialog never carries a fallback title that
          describes no render. `confirming` cannot be true without one. */}
      {selected !== null && (
        <Confirm
          open={confirming}
          title={`Render ${slugTitle(selected).toLowerCase()}?`}
          cost={<ShareNote items={STUDIO_ITEMS} />}
          confirmLabel={short ? 'Send it anyway' : 'Render'}
          cancelLabel="Cancel"
          onConfirm={confirmSpend}
          onCancel={cancelSpend}
        >
          <p>
            This starts one render and holds its share of the month. If it fails, the worker that
            detects the failure releases it without you asking.
          </p>
          <p>
            Nothing is published to TikTok, Instagram or YouTube by this. The finished piece goes
            to your library, and scheduling it is a separate, deliberate step.
          </p>
          {short && (
            <p className="lt-studio-warn">
              This month's usage is used up, so Looptake will refuse the render.{' '}
              <a href="/app/settings/billing">Upgrade, or wait for the reset</a>.
            </p>
          )}
          {otherWorkspace && <p>The piece is filed under {filedUnder}.</p>}
        </Confirm>
      )}
    </div>
  );
}
