/**
 * The home screen: a four-step checklist for a team that is not set up yet, otherwise a status
 * board (what needs a person, the next posts, last week's best post, the month's usage).
 *
 * `GET /me` and `GET /workspaces` load first, since a new team has no workspace. It avoids
 * `GET /generations` (a tight rate-limit group) and reads posts instead. Calendar and analytics
 * reads fail separately. Nothing here uses the plan or publishes; adding a website is free.
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { CSSProperties, FormEvent, ReactNode } from 'react';
import { API_V1, apiErrorMessage, apiRequest, field, needsAccount } from '../../lib/api';
import { currentWorkspaceId, withWorkspace, workspaceHref } from '../../lib/workspace';
import { badgeClass, browserTimeZone, formatStamp, type Tone } from '../../lib/posts';
import { socialPlatformName } from '../../data/platforms';
import { OUT_OF_USAGE, credits, isUsedUp, parseUsage, usageLine } from '../../lib/usage';
import type { Usage } from '../../lib/usage';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import type { EmptyMedia } from '../../data/toolMedia';
import { Empty, Failed, Loading, Working } from './ScreenState';
import { dateLabel, daysAgoDate, int, todayDate } from './format';
import { reducedMotion } from './media';

/** How far ahead the schedule panel looks. Two weeks is a cadence, not a calendar. */
const CALENDAR_DAYS = 14;

/** The most posts the "Next posts" row shows. */
const NEXT_POSTS = 6;

/** The window the best-post panel reads. Seven days, as the panel says out loud. */
const ANALYTICS_DAYS = 7;

/**
 * How many recent posts are sampled for "rendering" and "needs attention". A sample, not a count.
 */
const POSTS_SAMPLE = 20;

/** Brand analysis is a crawl plus a model pass. Five seconds apart, for three minutes. */
const ANALYZE_POLL_MS = 5_000;
const ANALYZE_POLL_MAX = 36;

// ─────────────────────────────── shapes ───────────────────────────────

type Load<T> =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly value: T }
  | { readonly kind: 'error'; readonly error: unknown };

interface AccountRow {
  readonly id: string;
  readonly platform: string;
  readonly handle: string;
  readonly status: string;
}

interface PostRow {
  readonly id: string;
  readonly status: string;
  readonly renderStatus: string | null;
  readonly scheduledTime: string | null;
}

interface AutomationRow {
  readonly id: string;
  readonly name: string;
  readonly status: string;
}

interface Core {
  /** Null when the team has no workspace at all. Everything scoped is empty in that case. */
  readonly workspaceId: string | null;
  readonly workspaceName: string | null;
  readonly websiteUrl: string | null;
  readonly brandRefreshedAt: string | null;
  readonly accounts: readonly AccountRow[];
  readonly posts: readonly PostRow[];
  readonly automations: readonly AutomationRow[];
  readonly usage: Usage | null;
}

interface ScheduledPost {
  readonly id: string;
  readonly scheduledTime: string;
  readonly caption: string | null;
  readonly thumbnailUrl: string | null;
  readonly waiting: boolean;
}

interface Schedule {
  readonly timezone: string | null;
  readonly posts: readonly ScheduledPost[];
}

interface BestPost {
  readonly platform: string;
  readonly publishedAt: string | null;
  readonly views: number;
  readonly likes: number | null;
}

// ─────────────────────────────── readers ───────────────────────────────

function str(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

/** Every number on this screen is a count. Counts are integers on the server too. */
function num(source: unknown, key: string): number | null {
  const value = field(source, key);
  return typeof value === 'number' && Number.isFinite(value) ? Math.trunc(value) : null;
}

function list(value: unknown): readonly unknown[] {
  return Array.isArray(value) ? value : [];
}

function accountsOf(value: unknown): readonly AccountRow[] {
  const out: AccountRow[] = [];
  for (const item of list(value)) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({
      id,
      platform: str(item, 'platform') ?? 'unknown',
      handle: str(item, 'handle') ?? str(item, 'displayName') ?? id,
      status: str(item, 'status') ?? 'connected',
    });
  }
  return out;
}

function postsOf(value: unknown): readonly PostRow[] {
  const out: PostRow[] = [];
  for (const item of list(value)) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({
      id,
      status: str(item, 'status') ?? 'draft',
      renderStatus: str(item, 'renderStatus'),
      scheduledTime: str(item, 'scheduledTime'),
    });
  }
  return out;
}

function automationsOf(value: unknown): readonly AutomationRow[] {
  const out: AutomationRow[] = [];
  for (const item of list(value)) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({ id, name: str(item, 'name') ?? id, status: str(item, 'status') ?? 'draft' });
  }
  return out;
}

// ─────────────────────────────── small helpers ───────────────────────────────

/**
 * What the person typed, as a URL. Only a missing scheme is added; the API validates the rest.
 */
function normalizeUrl(input: string): string | null {
  const trimmed = input.trim();
  if (trimmed.length === 0) return null;
  const candidate = /^https?:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
  try {
    const url = new URL(candidate);
    if (url.protocol !== 'https:' && url.protocol !== 'http:') return null;
    if (!url.hostname.includes('.')) return null;
    return url.toString();
  } catch {
    return null;
  }
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return url;
  }
}

/** A first name for a workspace, taken from the domain. Renaming it later is one field. */
function workspaceNameFor(url: string): string {
  const label = hostOf(url).split('.')[0] ?? '';
  return label.length > 0 ? label.charAt(0).toUpperCase() + label.slice(1) : 'My brand';
}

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

/** A status badge. The word carries the state; the tint is a second channel on top of it. */
function Badge({ label, tone }: { readonly label: string; readonly tone: Tone }) {
  return <span className={badgeClass(tone)}>{label}</span>;
}

/**
 * A loop that plays only while on screen, and never under reduced motion (the poster stays).
 * Decorative: the caller marks its container `aria-hidden`.
 */
function Loop({ poster, preview }: { readonly poster: string; readonly preview?: string }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const video = ref.current;
    if (!video || reducedMotion()) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry?.isIntersecting) void video.play().catch(() => {});
      else video.pause();
    });
    observer.observe(video);
    return () => observer.disconnect();
  }, []);
  return preview ? (
    <video ref={ref} src={preview} poster={poster} muted loop playsInline preload="none" />
  ) : (
    <img src={poster} alt="" loading="lazy" decoding="async" />
  );
}

/** Three cards fanned beside the setup head: the calendar the four steps lead to. */
function DashFan({ media }: { readonly media: readonly EmptyMedia[] }) {
  const cards = media.slice(0, 3);
  const middle = Math.floor(cards.length / 2);
  return (
    <div className="lt-dash-fan" aria-hidden="true">
      {cards.map((item, index) => (
        <figure key={item.poster} className="lt-dash-card" style={{ '--i': index - middle } as CSSProperties}>
          {index === middle ? <Loop poster={item.poster} preview={item.preview} /> : <img src={item.poster} alt="" loading="lazy" decoding="async" />}
        </figure>
      ))}
    </div>
  );
}

// ─────────────────────────────── the screen ───────────────────────────────

export default function Dashboard() {
  const [core, setCore] = useState<Load<Core>>({ kind: 'loading' });

  const abortRef = useRef<AbortController | null>(null);
  const failureRef = useRef<HTMLDivElement>(null);

  const loadCore = useCallback(async () => {
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    const signal = controller.signal;
    setCore({ kind: 'loading' });

    try {
      const [me, workspaces] = await Promise.all([
        apiRequest<unknown>('GET', `${API_V1}/me`, { signal }),
        apiRequest<unknown>('GET', `${API_V1}/workspaces`, { signal }),
      ]);

      const rows = list(workspaces);
      const selected = currentWorkspaceId() ?? str(field(me, 'defaultWorkspace'), 'id');
      /*
        `GET /workspaces` includes archived rows, so the fallback picks a live one explicitly.
        An archived workspace named in the URL or as default is still honoured.
      */
      const workspace =
        rows.find((row) => str(row, 'id') === selected) ??
        rows.find((row) => str(row, 'archivedAt') === null) ??
        rows[0] ??
        null;
      const workspaceId = str(workspace, 'id');

      // The three scoped reads only happen once there is something to scope them to.
      const [accounts, posts, automations] = workspaceId
        ? await Promise.all([
            apiRequest<unknown>('GET', withWorkspace(`${API_V1}/accounts`, workspaceId), { signal }),
            apiRequest<unknown>(
              'GET',
              withWorkspace(`${API_V1}/posts?limit=${POSTS_SAMPLE}`, workspaceId),
              { signal },
            ),
            apiRequest<unknown>(
              'GET',
              withWorkspace(`${API_V1}/automations?limit=10`, workspaceId),
              { signal },
            ),
          ])
        : [null, null, null];

      setCore({
        kind: 'ready',
        value: {
          workspaceId,
          workspaceName: str(workspace, 'name'),
          websiteUrl: str(workspace, 'websiteUrl'),
          brandRefreshedAt: str(workspace, 'brandRefreshedAt'),
          accounts: accountsOf(accounts),
          posts: postsOf(posts),
          automations: automationsOf(automations),
          usage: parseUsage(field(me, 'usage')),
        },
      });
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') return;
      setCore({ kind: 'error', error });
    }
  }, []);

  useEffect(() => {
    void loadCore();
    return () => abortRef.current?.abort();
  }, [loadCore]);

  /*
    A failure that replaces the screen announces nothing if focus is still on the button that
    triggered it. `Failed` renders a focusable `role="alert"`; this is what puts the caret in it.
  */
  useEffect(() => {
    if (core.kind === 'error') failureRef.current?.querySelector<HTMLElement>('.lt-error')?.focus();
  }, [core.kind]);

  if (core.kind === 'loading') {
    return (
      <div className="lt-screen lt-dash-screen">
        <header className="lt-screen-head">
          <div>
            <h1>Dashboard</h1>
            <p>Reading the team, the workspace and the next two weeks of schedule.</p>
          </div>
        </header>
        {/* The shape of the setup steps: a mark, a title and a line of text each. */}
        <div className="lt-dash-skel">
          <Loading label="Loading your dashboard." rows={0} />
          {Array.from({ length: 4 }, (_, index) => (
            <div key={index} className="lt-dash-skel-step" aria-hidden="true">
              <span className="lt-skel lt-dash-skel-mark" />
              <span className="lt-dash-skel-lines">
                <span className="lt-skel lt-dash-skel-title" />
                <span className="lt-skel lt-dash-skel-text" />
              </span>
            </div>
          ))}
        </div>
      </div>
    );
  }

  if (core.kind === 'error') {
    return (
      <div className="lt-screen lt-dash-screen">
        <header className="lt-screen-head">
          <div>
            <h1>Dashboard</h1>
          </div>
        </header>
        {/* `Failed` without `onRetry`: the action beside it already retries the whole screen. */}
        <div ref={failureRef} className="lt-dash-failure">
          <Failed error={core.error} title="This screen could not be loaded." />
          <p className="lt-cluster">
            {needsAccount(core.error) ? (
              <a className="lt-btn lt-btn-primary" href="/app/sign-in">
                Sign in
              </a>
            ) : (
              <button type="button" className="lt-btn lt-btn-primary" onClick={() => void loadCore()}>
                Load it again
              </button>
            )}
            <a className="lt-btn lt-btn-quiet" href="/app/settings">
              Open settings
            </a>
          </p>
        </div>
      </div>
    );
  }

  return <Loaded data={core.value} reload={loadCore} />;
}

// ─────────────────────────────── loaded ───────────────────────────────

interface Step {
  readonly id: string;
  readonly title: string;
  readonly done: boolean;
  readonly body: string;
  readonly cta: string;
  /** Null for the one step that happens here rather than on another screen. */
  readonly href: string | null;
  /** Shown under a step that is already done: what was found, and where to change it. */
  readonly detail?: ReactNode;
}

/**
 * The screen once the core read has answered. Split out so the board's requests live in a hook
 * that exists only when there is a board.
 */
function Loaded({ data, reload }: { readonly data: Core; readonly reload: () => void }) {
  const connected = data.accounts.filter((account) => account.status === 'connected');
  const expired = data.accounts.filter((account) => account.status !== 'connected');
  const launched = data.automations.filter(
    (automation) => automation.status === 'launched' || automation.status === 'completed',
  );

  const [analyze, setAnalyze] = useState<Analyze>({ kind: 'idle' });
  const websiteRef = useRef<HTMLInputElement>(null);
  const analyzeAbortRef = useRef<AbortController | null>(null);
  const ids = useId();

  useEffect(() => () => analyzeAbortRef.current?.abort(), []);

  const onWebsiteSubmit = useCallback(
    async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      if (analyze.kind === 'sending' || analyze.kind === 'reading') return;

      const raw = String(new FormData(event.currentTarget).get('website') ?? '');
      const url = normalizeUrl(raw);
      if (url === null) {
        setAnalyze({
          kind: 'invalid',
          message: 'That does not read as a web address. Something like looptake.com works.',
        });
        websiteRef.current?.focus();
        return;
      }

      analyzeAbortRef.current?.abort();
      const controller = new AbortController();
      analyzeAbortRef.current = controller;
      const signal = controller.signal;
      const host = hostOf(url);
      const before = data.brandRefreshedAt;
      setAnalyze({ kind: 'sending' });

      try {
        /*
          The first website creates the workspace and starts the crawl; later ones use
          `/brand/analyze`. Neither uses the plan.
        */
        let target = data.workspaceId;
        if (target === null) {
          const created = await apiRequest<unknown>('POST', `${API_V1}/workspaces`, {
            body: { name: workspaceNameFor(url), websiteUrl: url },
            signal,
          });
          target = str(created, 'id');
        } else {
          await apiRequest<unknown>('POST', `${API_V1}/brand/analyze`, {
            body: { url, workspaceId: target },
            signal,
          });
        }

        if (target === null) {
          setAnalyze({
            kind: 'failed',
            message:
              'Looptake accepted the website but did not say which workspace it landed in. Reload the page to see where it went.',
          });
          return;
        }

        setAnalyze({ kind: 'reading', host });

        /*
          Poll until the brand context changes, compared with the server timestamp read before the
          call (not the local clock).
        */
        for (let attempt = 0; attempt < ANALYZE_POLL_MAX; attempt += 1) {
          await sleep(ANALYZE_POLL_MS, signal);
          const workspace = await apiRequest<unknown>('GET', `${API_V1}/workspaces/${target}`, {
            signal,
          });
          const refreshed =
            str(field(workspace, 'brandContext'), 'refreshedAt') ??
            str(workspace, 'brandRefreshedAt');
          if (refreshed !== null && refreshed !== before) {
            // A full page load, so every part of the screen re-reads a workspace that now has a
            // brand context, and the address bar carries the workspace it belongs to.
            window.location.assign(workspaceHref(target));
            return;
          }
        }

        setAnalyze({ kind: 'slow', host });
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setAnalyze({ kind: 'failed', message: apiErrorMessage(error) });
      }
    },
    [analyze.kind, data.brandRefreshedAt, data.workspaceId],
  );

  const steps: readonly Step[] = [
    {
      id: 'accounts',
      title: 'Connect an account',
      done: data.accounts.length > 0,
      body: 'Connect ViceVox, then choose your TikTok, Instagram and YouTube accounts.',
      cta: 'Connect an account',
      href: '/app/accounts',
      detail:
        data.accounts.length > 0 ? (
          <p className="lt-label lt-faint lt-dash-detail">
            {connected.length} connected
            {expired.length > 0 && (
              <>
                {', '}
                {expired.length} not connected
              </>
            )}
            . <a href="/app/accounts">Manage accounts</a>
          </p>
        ) : null,
    },
    {
      id: 'website',
      title: 'Add your website',
      done: data.websiteUrl !== null,
      body: 'Looptake reads it once to learn what you sell, who buys it and how you talk.',
      cta: 'Read my site',
      href: null,
      detail:
        data.websiteUrl !== null ? (
          <p className="lt-label lt-faint lt-dash-detail">
            Reading <span className="lt-mono">{hostOf(data.websiteUrl)}</span>
            {data.brandRefreshedAt !== null && <>, last refreshed {dateLabel(data.brandRefreshedAt)}</>}
            . <a href="/app/settings">Change it</a>
          </p>
        ) : null,
    },
    {
      id: 'batch',
      title: 'Approve your first batch',
      done: data.posts.length > 0,
      body: 'Turbo writes suggestions for your brand. Keep the good ones and skip the rest.',
      cta: 'Open Turbo',
      href: '/app/turbo',
    },
    {
      id: 'automation',
      title: 'Launch an automation',
      done: launched.length > 0,
      body: 'It fills your calendar at the rhythm you set. Nothing publishes until you press launch.',
      cta: 'Create an automation',
      href: '/app/automations',
    },
  ];

  const nextStep = steps.find((step) => !step.done) ?? null;
  const doneCount = steps.filter((step) => step.done).length;

  if (nextStep === null) {
    return <Board data={data} expired={expired} />;
  }

  return (
    <div className="lt-screen lt-dash-screen">
      <header className="lt-screen-head lt-dash-hero">
        <div className="lt-dash-hero-text">
          <h1>Set up Looptake</h1>
          <p>
            Four steps. The first three take about five minutes.
          </p>
          <p className="lt-dash-progress">
            <span className="lt-meter-track lt-dash-track" aria-hidden="true">
              <span
                className="lt-meter-fill lt-dash-done"
                style={{ '--lt-meter-value': doneCount / steps.length } as CSSProperties}
              />
            </span>
            <span className="lt-label lt-dash-count">
              {doneCount} of {steps.length} done
            </span>
          </p>
        </div>
        <DashFan media={EMPTY_MEDIA.calendar} />
      </header>

      <ol className="lt-dash-steps">
        {steps.map((step, index) => {
          const isNext = step.id === nextStep.id;
          return (
            <li
              key={step.id}
              className="lt-panel lt-dash-step"
              data-done={step.done ? 'true' : 'false'}
              data-next={isNext ? 'true' : 'false'}
            >
              <p className="lt-dash-step-mark" aria-hidden="true">
                {step.done ? '✓' : null}
              </p>

              <div className="lt-dash-step-body">
                <div className="lt-section-head">
                  <h2>{step.title}</h2>
                  <Badge
                    label={step.done ? 'Done' : 'To do'}
                    tone={step.done ? 'good' : isNext ? 'warn' : 'quiet'}
                  />
                </div>

                <p className="lt-dim">{step.body}</p>

                {step.detail}

                {step.id === 'website' && !step.done && (
                  <WebsiteStep
                    state={analyze}
                    inputId={`${ids}-website`}
                    hintId={`${ids}-website-hint`}
                    inputRef={websiteRef}
                    emphasise={isNext}
                    onSubmit={onWebsiteSubmit}
                    onRecheck={reload}
                  />
                )}

                {step.href !== null && !step.done && (
                  <p className="lt-dash-cta">
                    <a
                      className={isNext ? 'lt-btn lt-btn-primary' : 'lt-btn lt-btn-quiet lt-btn-sm'}
                      href={step.href}
                    >
                      {step.cta}
                    </a>
                  </p>
                )}
              </div>
            </li>
          );
        })}
      </ol>

      <p className="lt-label lt-faint lt-dash-foot">
        Model calls use the plan. Scheduling and publishing use nothing, and a failed job uses
        nothing.{data.usage !== null && ` ${usageLine(data.usage)}.`}
      </p>
    </div>
  );
}

// ─────────────────────────────── the website step ───────────────────────────────

type Analyze =
  | { readonly kind: 'idle' }
  | { readonly kind: 'invalid'; readonly message: string }
  | { readonly kind: 'sending' }
  | { readonly kind: 'reading'; readonly host: string }
  | { readonly kind: 'slow'; readonly host: string }
  | { readonly kind: 'failed'; readonly message: string };

interface WebsiteStepProps {
  readonly state: Analyze;
  readonly inputId: string;
  readonly hintId: string;
  readonly inputRef: React.RefObject<HTMLInputElement | null>;
  readonly emphasise: boolean;
  readonly onSubmit: (event: FormEvent<HTMLFormElement>) => void;
  readonly onRecheck: () => void;
}

/**
 * Adding a website, the one checklist step done here. The submit button uses `aria-busy`, not
 * `disabled`, so focus is kept while the crawl runs.
 */
function WebsiteStep({
  state,
  inputId,
  hintId,
  inputRef,
  emphasise,
  onSubmit,
  onRecheck,
}: WebsiteStepProps) {
  const busy = state.kind === 'sending' || state.kind === 'reading';

  return (
    <form className="lt-dash-website" onSubmit={onSubmit} noValidate>
      <div className="lt-field">
        <label htmlFor={inputId}>Your website</label>
        <div className="lt-dash-website-row">
          <input
            id={inputId}
            ref={inputRef}
            className="lt-input"
            name="website"
            type="url"
            inputMode="url"
            autoComplete="url"
            placeholder="looptake.com"
            aria-invalid={state.kind === 'invalid' ? true : undefined}
            aria-describedby={state.kind === 'invalid' ? `${inputId}-msg` : hintId}
          />
          <button
            type="submit"
            className={emphasise ? 'lt-btn lt-btn-primary' : 'lt-btn lt-btn-quiet'}
            aria-busy={busy}
          >
            {state.kind === 'sending' ? 'Sending' : state.kind === 'reading' ? 'Reading' : 'Read my site'}
          </button>
        </div>
        {state.kind === 'invalid' ? (
          <p className="lt-field-msg" id={`${inputId}-msg`}>
            {state.message}
          </p>
        ) : (
          <p className="lt-field-hint lt-faint" id={hintId}>
            One crawl, free. Looptake reads the pages a visitor would read and nothing behind a
            login.
          </p>
        )}
      </div>

      {state.kind === 'reading' && (
        <Working
          label={`Reading ${state.host}. A first crawl takes a minute or two, and this page is watching for it.`}
        />
      )}

      {state.kind === 'slow' && (
        <div className="lt-note">
          <p>
            Looptake is still reading <span className="lt-mono">{state.host}</span>. The crawl keeps
            going without this page open.
          </p>
          <p>
            <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onRecheck}>
              Check again
            </button>
          </p>
        </div>
      )}

      {state.kind === 'failed' && (
        <div className="lt-error" role="alert">
          <p className="lt-error-title">The website was not accepted.</p>
          <p>{state.message}</p>
        </div>
      )}
    </form>
  );
}

// ─────────────────────────────── the status board ───────────────────────────────

interface BoardProps {
  readonly data: Core;
  readonly expired: readonly AccountRow[];
}

function Board({ data, expired }: BoardProps) {
  const [schedule, setSchedule] = useState<Load<Schedule>>({ kind: 'loading' });
  const [best, setBest] = useState<Load<BestPost | null>>({ kind: 'loading' });
  const workspaceId = data.workspaceId;

  const loadSchedule = useCallback(
    async (signal?: AbortSignal) => {
      setSchedule({ kind: 'loading' });
      try {
        const from = todayDate();
        // A negative offset is a date in the future: the same helper, read the other way.
        const to = daysAgoDate(-(CALENDAR_DAYS - 1));
        const payload = await apiRequest<unknown>(
          'GET',
          withWorkspace(`${API_V1}/calendar?from=${from}&to=${to}`, workspaceId),
          { signal },
        );

        const posts: ScheduledPost[] = [];
        for (const day of list(field(payload, 'days'))) {
          for (const post of list(field(day, 'posts'))) {
            const id = str(post, 'id');
            const scheduledTime = str(post, 'scheduledTime');
            if (id === null || scheduledTime === null) continue;
            if (str(post, 'status') === 'cancelled') continue;
            posts.push({
              id,
              scheduledTime,
              caption: str(post, 'caption'),
              thumbnailUrl: str(post, 'thumbnailUrl'),
              waiting: str(post, 'approvalStatus') === 'pending',
            });
          }
        }
        // The calendar groups by day; a day's posts are not promised in time order.
        posts.sort((a, b) => a.scheduledTime.localeCompare(b.scheduledTime));
        const now = Date.now();
        const upcoming = posts.filter((post) => {
          const at = new Date(post.scheduledTime).getTime();
          return !Number.isNaN(at) && at >= now;
        });

        setSchedule({
          kind: 'ready',
          value: {
            timezone: str(payload, 'timezone'),
            posts: upcoming,
          },
        });
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setSchedule({ kind: 'error', error });
      }
    },
    [workspaceId],
  );

  const loadBest = useCallback(
    async (signal?: AbortSignal) => {
      setBest({ kind: 'loading' });
      try {
        const from = daysAgoDate(ANALYTICS_DAYS);
        const to = todayDate();
        const payload = await apiRequest<unknown>(
          'GET',
          withWorkspace(
            `${API_V1}/analytics/posts?sort=views&order=desc&from=${from}&to=${to}&limit=1`,
            workspaceId,
          ),
          { signal },
        );
        const top = list(payload)[0];
        if (top === undefined) {
          setBest({ kind: 'ready', value: null });
          return;
        }
        setBest({
          kind: 'ready',
          value: {
            platform: str(top, 'platform') ?? 'unknown',
            publishedAt: str(top, 'publishedAt'),
            views: num(top, 'views') ?? 0,
            likes: num(top, 'likes'),
          },
        });
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setBest({ kind: 'error', error });
      }
    },
    [workspaceId],
  );

  useEffect(() => {
    const controller = new AbortController();
    void loadSchedule(controller.signal);
    void loadBest(controller.signal);
    return () => controller.abort();
  }, [loadSchedule, loadBest]);

  const rendering = data.posts.filter(
    (post) =>
      (post.renderStatus === 'pending' || post.renderStatus === 'rendering') &&
      post.status !== 'cancelled',
  );
  const attention = data.posts.filter(
    (post) =>
      post.status === 'failed' || post.status === 'partial' || post.renderStatus === 'failed',
  );
  const reviewing = data.automations.filter((automation) => automation.status === 'review');

  const zone = schedule.kind === 'ready' ? (schedule.value.timezone ?? browserTimeZone()) : browserTimeZone();

  /** What needs a person or is still on its way, each with the screen that deals with it. */
  const todo = [
    { count: expired.length, one: 'account is not connected', many: 'accounts are not connected', href: '/app/accounts#vicevox-connect', act: 'Connect' },
    { count: attention.length, one: 'post failed', many: 'posts failed', href: '/app/posts', act: 'Open' },
    { count: reviewing.length, one: 'automation waits for your review', many: 'automations wait for your review', href: '/app/automations', act: 'Review' },
    { count: rendering.length, one: 'video is rendering', many: 'videos are rendering', href: '/app/posts', act: 'Open' },
  ].filter((entry) => entry.count > 0);

  return (
    <div className="lt-screen lt-dash-screen">
      <header className="lt-screen-head">
        <h1>{data.workspaceName ?? 'Dashboard'}</h1>
        <p className="lt-cluster">
          <a className="lt-btn lt-btn-quiet" href="/app/calendar">
            Calendar
          </a>
          <a className="lt-btn lt-btn-primary" href="/app/create">
            New video
          </a>
        </p>
      </header>

      {todo.length > 0 && (
        <ul className="lt-dash-todo">
          {todo.map((entry) => (
            <li key={entry.one}>
              <span>
                <strong>{entry.count}</strong> {entry.count === 1 ? entry.one : entry.many}
              </span>
              <a href={entry.href}>{entry.act}</a>
            </li>
          ))}
        </ul>
      )}

      <section aria-labelledby="lt-dash-next">
        <div className="lt-section-head">
          <h2 id="lt-dash-next">Next posts</h2>
          {schedule.kind === 'ready' && schedule.value.posts.length > 0 && (
            <p className="lt-faint">
              {schedule.value.posts.length} in the next {CALENDAR_DAYS} days
            </p>
          )}
        </div>

        {schedule.kind === 'loading' && <Loading label="Reading the calendar." rows={1} height="16rem" />}

        {schedule.kind === 'error' && (
          <Failed
            error={schedule.error}
            title="The calendar could not be read."
            onRetry={() => void loadSchedule()}
          />
        )}

        {schedule.kind === 'ready' && schedule.value.posts.length === 0 && (
          <Empty
            title="Nothing is scheduled"
            media={EMPTY_MEDIA.calendar}
            action={
              <span className="lt-cluster">
                <a className="lt-btn lt-btn-primary lt-btn-sm" href="/app/automations">
                  Create an automation
                </a>
                <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/turbo">
                  Write one post
                </a>
              </span>
            }
          >
            An automation writes the posts and fills the calendar.
          </Empty>
        )}

        {schedule.kind === 'ready' && schedule.value.posts.length > 0 && (
          <ul className="lt-dash-posts">
            {schedule.value.posts.slice(0, NEXT_POSTS).map((post) => (
              <li key={post.id}>
                <a href={`/app/posts?post=${encodeURIComponent(post.id)}`}>
                  <span className="lt-dash-post-media" aria-hidden="true">
                    {post.thumbnailUrl !== null && <img src={post.thumbnailUrl} alt="" loading="lazy" decoding="async" />}
                  </span>
                  <time dateTime={post.scheduledTime}>
                    {formatStamp(post.scheduledTime, zone) ?? post.scheduledTime}
                  </time>
                  <span className="lt-dash-post-caption">{post.caption ?? 'No caption'}</span>
                  {post.waiting && <span className="lt-dash-post-note">Waits for approval</span>}
                </a>
              </li>
            ))}
          </ul>
        )}
      </section>

      <div className="lt-dash-figures">
        <section className="lt-panel" aria-labelledby="lt-dash-best">
          <h2 id="lt-dash-best">Best post, last {ANALYTICS_DAYS} days</h2>
          {best.kind === 'loading' && <Loading label="Reading performance." rows={1} height="3rem" />}
          {best.kind === 'error' && (
            <Failed
              error={best.error}
              title="Performance could not be read."
              onRetry={() => void loadBest()}
            />
          )}
          {best.kind === 'ready' &&
            (best.value === null ? (
              <p className="lt-dim">Nothing published this week.</p>
            ) : (
              <>
                <p className="lt-stat-value">{int(best.value.views)} views</p>
                <p className="lt-dim">
                  {socialPlatformName(best.value.platform)}
                  {best.value.likes !== null && `, ${int(best.value.likes)} likes`}
                  {best.value.publishedAt !== null && `, ${dateLabel(best.value.publishedAt)}`}
                </p>
              </>
            ))}
          <a className="lt-dash-link" href="/app/analytics">
            Analytics
          </a>
        </section>

        <section className="lt-panel" aria-labelledby="lt-dash-usage">
          <h2 id="lt-dash-usage">This month</h2>
          {data.usage === null ? (
            <p className="lt-dim">The month&rsquo;s usage could not be read.</p>
          ) : data.usage.billing === 'off' ? (
            <p className="lt-stat-value">{usageLine(data.usage).replace(' this month', '')}</p>
          ) : (
            <>
              <p className="lt-stat-value">
                {data.usage.balance ? `${credits(data.usage.balance.left)} credits left` : 'Credits'}
              </p>
              <p className="lt-dim">{isUsedUp(data.usage) ? OUT_OF_USAGE : usageLine(data.usage)}</p>
            </>
          )}
          <a className="lt-dash-link" href="/app/settings/billing">
            Plan and billing
          </a>
        </section>
      </div>
    </div>
  );
}
