/**
 * Workspaces (brands) and the brand context every generation is written from.
 *
 * Re-reading (`POST /brand/analyze`, 202, free) replaces the context the next batch uses, so it
 * confirms and polls `GET /workspaces/{id}` until `refreshedAt` moves. Archive, restore and make
 * default act on rows. Archiving withholds scheduled posts at publish time and reports the counts;
 * making a default repoints every request that omits `workspaceId`.
 */
import { useEffect, useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { API_V1, SESSION_API, apiRequest, field } from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import ApprovalSwitch from './ApprovalSwitch';
import SpendCaps from './SpendCaps';
import Confirm from './Confirm';
import { Empty, Failed, Loading, Working } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, num, rows, str, strings } from './parse';
import { dateTimeLabel, initials } from './format';

/** How often the workspace is re-read while an analysis is running. */
const POLL_MS = 5_000;

/**
 * How long the screen polls before it stops and says so: three minutes. The crawl continues.
 */
const POLL_CEILING_MS = 3 * 60 * 1_000;

/** The pastel a workspace's monogram takes, by its place in the list. */
const MARK_TONES = ['lavender', 'sky', 'mint', 'peach', 'butter', 'rose'] as const;

interface WorkspaceRow {
  readonly id: string;
  readonly name: string;
  readonly websiteUrl: string | null;
  readonly isDefault: boolean;
  /** Null while the workspace still accepts work. `GET /workspaces` returns archived rows too. */
  readonly archivedAt: string | null;
  readonly brandRefreshedAt: string | null;
  readonly approvalRequired: boolean;
}

/** Which lifecycle call a confirm is standing in front of. */
type Pending =
  | { readonly kind: 'archive'; readonly row: WorkspaceRow }
  | { readonly kind: 'default'; readonly row: WorkspaceRow };

interface BrandContext {
  readonly identity: string | null;
  readonly audience: string | null;
  readonly tone: string | null;
  readonly valueProps: readonly string[];
  readonly contentAngles: readonly string[];
  readonly keywords: readonly string[];
  readonly competitors: readonly string[];
  readonly palette: readonly string[];
  readonly sourceUrl: string | null;
  readonly refreshedAt: string | null;
}

interface WorkspaceDetail {
  readonly id: string;
  readonly name: string;
  readonly websiteUrl: string | null;
  readonly brand: BrandContext | null;
}

function toRows(data: unknown): readonly WorkspaceRow[] {
  const out: WorkspaceRow[] = [];
  for (const item of rows(data)) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({
      id,
      name: str(item, 'name') ?? id,
      websiteUrl: str(item, 'websiteUrl'),
      isDefault: bool(item, 'isDefault'),
      archivedAt: str(item, 'archivedAt'),
      brandRefreshedAt: str(item, 'brandRefreshedAt'),
      approvalRequired: bool(item, 'approvalRequired', false),
    });
  }
  return out;
}

function toDetail(data: unknown): WorkspaceDetail {
  const brandRaw = field(data, 'brandContext');
  const brand =
    brandRaw === undefined || brandRaw === null
      ? null
      : {
          identity: str(brandRaw, 'identity'),
          audience: str(brandRaw, 'audience'),
          tone: str(brandRaw, 'tone'),
          valueProps: strings(brandRaw, 'valueProps'),
          contentAngles: strings(brandRaw, 'contentAngles'),
          keywords: strings(brandRaw, 'keywords'),
          competitors: strings(brandRaw, 'competitors'),
          palette: strings(brandRaw, 'palette'),
          sourceUrl: str(brandRaw, 'sourceUrl'),
          refreshedAt: str(brandRaw, 'refreshedAt'),
        };
  return {
    id: str(data, 'id') ?? '',
    name: str(data, 'name') ?? '',
    websiteUrl: str(data, 'websiteUrl'),
    brand,
  };
}

export default function Workspaces() {
  const list = useLoad<readonly WorkspaceRow[]>(
    (signal) => apiRequest<unknown>('GET', `${API_V1}/workspaces`, { signal }).then(toRows),
    [],
  );

  const [selected, setSelected] = useState<string | null>(null);
  const fromUrl = useMemo(() => currentWorkspaceId(), []);
  const workspaces = list.data ?? [];

  // The selection follows the URL when there is one, then the default workspace, then the first
  // row. It is only chosen once: re-choosing on every reload would drag a person back to the
  // default workspace every time the list refreshed under them.
  useEffect(() => {
    if (selected !== null || workspaces.length === 0) return;
    // An archived workspace is never chosen for you. It can still be selected by hand — reading
    // its brand context is part of deciding whether to restore it — but opening the screen on one
    // would show a person the brand they stopped working in.
    const preferred =
      workspaces.find((row) => row.id === fromUrl) ??
      workspaces.find((row) => row.isDefault) ??
      workspaces.find((row) => row.archivedAt === null) ??
      workspaces[0];
    setSelected(preferred.id);
  }, [workspaces, selected, fromUrl]);

  const detail = useLoad<WorkspaceDetail | null>(
    (signal) =>
      selected === null
        ? Promise.resolve(null)
        : apiRequest<unknown>('GET', `${API_V1}/workspaces/${selected}`, { signal }).then(toDetail),
    [selected],
  );

  /*
    Which seat is reading, for the approval requirement below. Read once here, not per row; null
    draws nothing until known.
  */
  const seat = useLoad<string | null>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/team`, { signal }).then((data) =>
        str(data, 'yourRole'),
      ),
    [],
  );

  const [confirmAnalyze, setConfirmAnalyze] = useState(false);
  /**
   * Discard the derived context. The only fix for a first crawl of the wrong address when the
   * right one cannot be read, since a failed crawl writes nothing.
   */
  const [confirmClear, setConfirmClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [clearError, setClearError] = useState<unknown>(null);
  const [analyzeError, setAnalyzeError] = useState<unknown>(null);
  const [starting, setStarting] = useState(false);
  /** When the current analysis was asked for. Null when nothing is running. */
  const [analyzingSince, setAnalyzingSince] = useState<number | null>(null);
  const [analyzeNote, setAnalyzeNote] = useState<string | null>(null);

  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<unknown>(null);
  const [newName, setNewName] = useState('');
  const [newUrl, setNewUrl] = useState('');
  const detailHeading = useRef<HTMLHeadingElement>(null);

  /** The archive / make-default confirm, and the row it is about. */
  const [pending, setPending] = useState<Pending | null>(null);
  const [lifecycleBusy, setLifecycleBusy] = useState(false);
  const [lifecycleError, setLifecycleError] = useState<unknown>(null);
  const [lifecycleNote, setLifecycleNote] = useState<string | null>(null);

  const live = workspaces.filter((row) => row.archivedAt === null);

  // Read once into locals. Narrowing a property access does not survive into the callbacks
  // below, and `reload` is the stable half of the loader, which is what the poll effect wants in
  // its dependency list.
  const current = detail.data;
  const brand = current?.brand ?? null;
  const reloadDetail = detail.reload;
  const refreshedAt = brand?.refreshedAt ?? null;

  /*
    The poll: done when `brandContext.refreshedAt` passes the time of the call.
  */
  useEffect(() => {
    if (analyzingSince === null) return;

    const moved = refreshedAt !== null && new Date(refreshedAt).getTime() > analyzingSince;
    if (moved) {
      setAnalyzingSince(null);
      setAnalyzeNote('The brand context has been rebuilt from the site as it reads today.');
      return;
    }

    if (Date.now() - analyzingSince > POLL_CEILING_MS) {
      setAnalyzingSince(null);
      setAnalyzeNote(
        'The crawl is taking longer than usual. It keeps running on our side; reload this screen in a few minutes.',
      );
      return;
    }

    const timer = window.setTimeout(() => reloadDetail(), POLL_MS);
    return () => window.clearTimeout(timer);
  }, [analyzingSince, refreshedAt, reloadDetail]);

  async function analyze() {
    if (selected === null) return;
    setStarting(true);
    setAnalyzeError(null);
    try {
      await apiRequest('POST', `${API_V1}/brand/analyze`, {
        body: {
          workspaceId: selected,
          ...(current?.websiteUrl ? { url: current.websiteUrl } : {}),
        },
      });
      setConfirmAnalyze(false);
      setAnalyzeNote(null);
      setAnalyzingSince(Date.now());
      queueMicrotask(() => detailHeading.current?.focus());
    } catch (cause) {
      setAnalyzeError(cause);
    } finally {
      setStarting(false);
    }
  }

  async function clearBrand() {
    if (selected === null) return;
    setClearing(true);
    setClearError(null);
    try {
      await apiRequest('DELETE', `${API_V1}/brand?workspaceId=${encodeURIComponent(selected)}`);
      setConfirmClear(false);
      setAnalyzeNote(null);
      await detail.reload();
      queueMicrotask(() => detailHeading.current?.focus());
    } catch (cause) {
      setClearError(cause);
    } finally {
      setClearing(false);
    }
  }

  /**
   * Run one lifecycle call (one POST, no body, reload the list) and report it. Archiving reports
   * how many posts and automations were withheld.
   */
  async function lifecycle(row: WorkspaceRow, action: 'archive' | 'restore' | 'default') {
    setLifecycleBusy(true);
    setLifecycleError(null);
    try {
      const answer = await apiRequest<unknown>(
        'POST',
        `${API_V1}/workspaces/${row.id}/${action}`,
        { body: {} },
      );
      setPending(null);
      list.reload();
      if (action === 'archive') {
        const posts = num(answer, 'withheldPosts');
        const automations = num(answer, 'withheldAutomations');
        setLifecycleNote(
          posts + automations === 0
            ? `${row.name} is archived. Nothing was scheduled in it, and nothing was deleted: restore it and it carries on.`
            : `${row.name} is archived. ${countLabel(posts, 'scheduled post')} and ${countLabel(automations, 'launched automation')} will not run while it is. None of it was cancelled: restore the workspace and it publishes on the slots it already holds.`,
        );
      } else if (action === 'restore') {
        setLifecycleNote(
          `${row.name} is back. Anything that was waiting publishes on the slot it kept. It is not the default again; set that below if you want it.`,
        );
      } else {
        setLifecycleNote(
          `${row.name} is now the default. Every call that does not name a workspace lands here, including calls from every API key and every script on this team.`,
        );
      }
    } catch (cause) {
      setLifecycleError(cause);
    } finally {
      setLifecycleBusy(false);
    }
  }

  async function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (creating) return;
    setCreating(true);
    setCreateError(null);
    try {
      const created = await apiRequest<unknown>('POST', `${API_V1}/workspaces`, {
        body: {
          name: newName.trim(),
          ...(newUrl.trim() ? { websiteUrl: newUrl.trim() } : {}),
        },
      });
      const id = str(created, 'id');
      setNewName('');
      setNewUrl('');
      list.reload();
      if (id !== null) setSelected(id);
      setAnalyzeNote(
        newUrl.trim()
          ? 'Workspace created. The first crawl of the site is already queued.'
          : 'Workspace created. Add a website to it and read the site to build a brand context.',
      );
    } catch (cause) {
      setCreateError(cause);
    } finally {
      setCreating(false);
    }
  }

  return (
    <div className="lt-screen lt-settings-screen lt-ws-screen">
      <section aria-labelledby="lt-ws-list">
        <div className="lt-section-head">
          <h2 id="lt-ws-list">Workspaces</h2>
          {workspaces.length > 0 && (
            <p className="lt-label lt-faint">
              {/* Live workspaces, because that is what the limit counts: archiving frees the slot
                  and restoring needs one back. Counting the archived rows here would tell a
                  customer they are at their limit while `POST /workspaces` accepts another. */}
              <span className="lt-num">{live.length}</span> of the team&apos;s limit in use
              {workspaces.length > live.length && (
                <> · {workspaces.length - live.length} archived</>
              )}
            </p>
          )}
        </div>

        {lifecycleNote !== null && (
          <div className="lt-note" role="status">
            <p>{lifecycleNote}</p>
          </div>
        )}

        {list.error != null && list.data === null ? (
          <Failed error={list.error} onRetry={list.reload} title="The workspaces could not load." />
        ) : list.data === null ? (
          <Loading label="Loading workspaces" rows={2} />
        ) : workspaces.length === 0 ? (
          <Empty title="No workspaces yet">
            A workspace is one brand: its website, its brand context, its accounts and everything
            it publishes. Create the first one below.
          </Empty>
        ) : (
          <ul className={list.pending ? 'lt-rows lt-settings-list lt-refreshing' : 'lt-rows lt-settings-list'}>
            {workspaces.map((row, index) => (
              <li
                key={row.id}
                className={row.archivedAt === null ? 'lt-row' : 'lt-row lt-row-muted'}
                data-selected={selected === row.id ? 'true' : undefined}
              >
                <span
                  className="lt-mono-mark lt-mono-square"
                  data-tone={row.archivedAt === null ? MARK_TONES[index % MARK_TONES.length] : undefined}
                  aria-hidden="true"
                >
                  {initials(row.name)}
                </span>
                <div className="lt-row-main">
                  <p className="lt-row-title">
                    {row.name}
                    {row.isDefault && <span className="lt-badge">Default</span>}
                    {row.archivedAt !== null && <span className="lt-badge">Archived</span>}
                    {row.archivedAt === null && row.brandRefreshedAt === null && (
                      <span className="lt-badge lt-badge-warn">
                        <span className="lt-badge-glyph" aria-hidden="true">
                          !
                        </span>
                        No brand context
                      </span>
                    )}
                  </p>
                  <p className="lt-row-meta">
                    <span>{row.websiteUrl ?? 'No website set'}</span>
                    <span>
                      {row.archivedAt !== null
                        ? `Archived ${dateTimeLabel(row.archivedAt)}`
                        : row.brandRefreshedAt === null
                          ? 'Never read'
                          : `Read ${dateTimeLabel(row.brandRefreshedAt)}`}
                    </span>
                  </p>
                  {row.archivedAt !== null && (
                    <p className="lt-row-meta lt-faint">
                      Nothing here publishes while it is archived, and nothing in it was cancelled.
                    </p>
                  )}
                </div>
                <div className="lt-row-actions">
                  <button
                    type="button"
                    className="lt-btn lt-btn-quiet lt-btn-sm"
                    aria-pressed={selected === row.id}
                    onClick={() => setSelected(row.id)}
                  >
                    {selected === row.id ? 'Showing' : 'Show brand context'}
                  </button>
                  {row.archivedAt !== null ? (
                    <button
                      type="button"
                      className="lt-btn lt-btn-quiet lt-btn-sm"
                      aria-busy={lifecycleBusy}
                      onClick={() => void lifecycle(row, 'restore')}
                    >
                      Restore
                    </button>
                  ) : (
                    <>
                      {/* Only offered where it can be honoured: an archived workspace cannot hold
                          the default, and the workspace that already has it has nothing to do. */}
                      {!row.isDefault && (
                        <button
                          type="button"
                          className="lt-btn lt-btn-quiet lt-btn-sm"
                          onClick={() => {
                            setLifecycleError(null);
                            setPending({ kind: 'default', row });
                          }}
                        >
                          Make default
                        </button>
                      )}
                      <button
                        type="button"
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        onClick={() => {
                          setLifecycleError(null);
                          setPending({ kind: 'archive', row });
                        }}
                      >
                        Archive
                      </button>
                    </>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/*
        The approval requirement for the selected workspace (it is per workspace). Drawn once a
        workspace is selected and the seat is known.
      */}
      {current !== null && seat.data !== null && (
        <section aria-labelledby="lt-ws-approval">
          <div className="lt-section-head">
            <h2 id="lt-ws-approval">Approvals</h2>
          </div>
          <ApprovalSwitch
            workspaceId={current.id}
            key={current.id}
            workspaceName={current.name}
            role={seat.data}
            required={(list.data ?? []).find((row) => row.id === current.id)?.approvalRequired ?? false}
          />
        </section>
      )}

      {current !== null && <SpendCaps workspaceId={current.id} />}

      <section aria-labelledby="lt-ws-brand">
        <div className="lt-section-head">
          <h2 id="lt-ws-brand" tabIndex={-1} ref={detailHeading}>
            Brand context{current ? `: ${current.name}` : ''}
          </h2>
          {current && (
            <div className="lt-row-actions">
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                onClick={() => {
                  setAnalyzeError(null);
                  setConfirmAnalyze(true);
                }}
                disabled={analyzingSince !== null}
              >
                Re-read my website
              </button>
              {brand !== null && (
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  onClick={() => {
                    setClearError(null);
                    setConfirmClear(true);
                  }}
                  disabled={analyzingSince !== null}
                >
                  Start over
                </button>
              )}
            </div>
          )}
        </div>

        {analyzeNote !== null && (
          <div className="lt-note" role="status">
            <p>{analyzeNote}</p>
          </div>
        )}

        {analyzingSince !== null && (
          <div className="lt-panel lt-analyzing">
            <Working label="Reading the website and rebuilding the brand context" />
            <p className="lt-label lt-faint">
              This runs on our side, so you can leave the screen. Suggestions generated after it
              finishes are written from the new reading; anything already scheduled is untouched.
            </p>
          </div>
        )}

        {detail.error != null && current === null ? (
          <Failed
            error={detail.error}
            onRetry={detail.reload}
            title="The brand context could not load."
          />
        ) : selected === null ? (
          <Empty title="Nothing selected">
            Choose a workspace above to read the brand context its suggestions are written from.
          </Empty>
        ) : current === null ? (
          <Loading label="Loading the brand context" rows={3} />
        ) : brand === null ? (
          <Empty
            title="This workspace has not been read yet"
            action={
              current.websiteUrl ? (
                <button
                  type="button"
                  className="lt-btn lt-btn-primary"
                  onClick={() => setConfirmAnalyze(true)}
                >
                  Read {current.websiteUrl}
                </button>
              ) : undefined
            }
          >
            {current.websiteUrl
              ? 'The site has not been crawled yet, so suggestions for this workspace have nothing brand-specific to draw on.'
              : 'This workspace has no website on it. Add one when you create a workspace, and Looptake reads it to build the context every suggestion is written from.'}
          </Empty>
        ) : (
          <div className={detail.pending ? 'lt-panel lt-brand-panel lt-refreshing' : 'lt-panel lt-brand-panel'}>
            <dl className="lt-kv lt-brand">
              <div>
                <dt>Identity</dt>
                <dd>{brand.identity ?? 'Not derived'}</dd>
              </div>
              <div>
                <dt>Audience</dt>
                <dd>{brand.audience ?? 'Not derived'}</dd>
              </div>
              <div>
                <dt>Tone</dt>
                <dd>{brand.tone ?? 'Not derived'}</dd>
              </div>
              <ChipList label="Value propositions" items={brand.valueProps} />
              <ChipList label="Content angles" items={brand.contentAngles} />
              <ChipList label="Keywords" items={brand.keywords} />
              <ChipList label="Competitors" items={brand.competitors} />
              {brand.palette.length > 0 && (
                <div>
                  <dt>Palette</dt>
                  <dd>
                    <ul className="lt-chips lt-swatches">
                      {brand.palette.map((colour) => (
                        <li key={colour} className="lt-chip lt-swatch">
                          {/* The swatch is the brand's colour, so it is data rather than a token.
                              The hex is printed beside it: a colour with no label is a value
                              nobody can copy, quote or check. */}
                          <span
                            className="lt-swatch-dot"
                            style={{ backgroundColor: colour }}
                            aria-hidden="true"
                          />
                          <span className="lt-mono">{colour}</span>
                        </li>
                      ))}
                    </ul>
                  </dd>
                </div>
              )}
              <div>
                <dt>Read from</dt>
                <dd>
                  {brand.sourceUrl ?? current.websiteUrl ?? 'Not recorded'}
                  <span className="lt-cell-sub">
                    Last read {dateTimeLabel(brand.refreshedAt)}
                  </span>
                </dd>
              </div>
            </dl>
          </div>
        )}
      </section>

      <section aria-labelledby="lt-ws-new">
        <div className="lt-section-head">
          <h2 id="lt-ws-new">Add a workspace</h2>
        </div>

        <form className="lt-panel lt-ws-new" onSubmit={create} noValidate>
          <div className="lt-ws-new-row">
            <div className="lt-field">
              <label htmlFor="lt-ws-name">Brand name</label>
              <input
                id="lt-ws-name"
                className="lt-input"
                value={newName}
                maxLength={80}
                required
                onChange={(event) => setNewName(event.target.value)}
              />
            </div>
            <div className="lt-field">
              <label htmlFor="lt-ws-url">
                Website <span className="lt-faint">(optional)</span>
              </label>
              <input
                id="lt-ws-url"
                className="lt-input"
                type="url"
                inputMode="url"
                placeholder="https://"
                value={newUrl}
                onChange={(event) => setNewUrl(event.target.value)}
                aria-describedby="lt-ws-url-hint"
              />
            </div>
          </div>

          {createError != null && (
            <Failed error={createError} title="The workspace was not created." />
          )}

          <div className="lt-settings-foot">
            <p id="lt-ws-url-hint">
              A workspace created with a website queues its first crawl straight away, so the brand
              context is being built by the time this screen updates. Reading the site uses a little
              of the plan. Every team may hold up to 100 workspaces.
            </p>
            <button type="submit" className="lt-btn lt-btn-primary lt-btn-sm" aria-busy={creating}>
              {creating ? 'Creating' : 'Create workspace'}
            </button>
          </div>
        </form>
      </section>

      {/*
        One confirm for archive and make default. Restore needs none.
      */}
      <Confirm
        open={pending !== null}
        title={
          pending?.kind === 'archive'
            ? `Archive ${pending.row.name}?`
            : `Make ${pending?.row.name ?? 'this workspace'} the default?`
        }
        confirmLabel={pending?.kind === 'archive' ? 'Archive this workspace' : 'Make it the default'}
        busyLabel={pending?.kind === 'archive' ? 'Archiving' : 'Setting'}
        busy={lifecycleBusy}
        error={lifecycleError}
        cost={
          pending?.kind === 'archive' ? (
            <>
              <strong>Nothing is deleted.</strong> The workspace, its posts, its content and its
              usage history all stay exactly where they are, and restoring puts it back.
            </>
          ) : (
            <>
              <strong>Free.</strong> This only decides where a call that does not name a
              workspace lands.
            </>
          )
        }
        onCancel={() => {
          if (lifecycleBusy) return;
          setPending(null);
          setLifecycleError(null);
        }}
        onConfirm={() => {
          if (pending === null) return;
          void lifecycle(pending.row, pending.kind === 'archive' ? 'archive' : 'default');
        }}
      >
        {pending?.kind === 'archive' ? (
          <>
            <p>
              Scheduled posts in {pending.row.name} stop publishing, and a launched automation
              stops scheduling. Neither is cancelled: every post keeps its slot, and restoring the
              workspace publishes them on the times they already hold.
            </p>
            <p>
              Its connected accounts stay connected; disconnect them separately if you want the
              tokens gone. Its slot is freed, so you can create another brand in its place.
            </p>
            {pending.row.isDefault && (
              <p>
                This is the team&apos;s default workspace. It can only be archived if it is the
                last active one; otherwise choose the new default first.
              </p>
            )}
          </>
        ) : (
          <p>
            Every request that does not name a workspace lands in {pending?.row.name} from then
            on, including calls from API keys and scripts that were written before today. Anything
            already scheduled elsewhere is untouched.
          </p>
        )}
      </Confirm>

      <Confirm
        open={confirmClear}
        title="Throw this brand context away?"
        confirmLabel="Delete the context"
        busyLabel="Deleting"
        busy={clearing}
        error={clearError}
        onCancel={() => {
          if (clearing) return;
          setConfirmClear(false);
          setClearError(null);
        }}
        onConfirm={() => void clearBrand()}
      >
        <p>
          The identity, audience, tone, value propositions, angles, keywords, competitors and
          palette Looptake read from {current?.websiteUrl ?? 'the site'} are removed, and this
          workspace goes back to having no context at all.
        </p>
        <p>
          <strong>Nothing else is deleted.</strong> The workspace, its accounts, its posts and
          everything already published are untouched. Suggestions generated from now on have
          nothing brand-specific to draw on until the site is read again.
        </p>
        <p>
          Do this when the first crawl read the wrong address and the right one cannot be crawled:
          a page built entirely in the browser, a site behind a login, a domain that has moved. When
          the right site <em>can</em> be read, Re-read my website replaces the context in one step
          and is the better button.
        </p>
      </Confirm>

      <Confirm
        open={confirmAnalyze}
        title="Re-read this website?"
        confirmLabel="Read the site again"
        busyLabel="Starting"
        busy={starting}
        error={analyzeError}
        cost={
          <>
            <strong>A little of the plan.</strong> A used-up month stops the analysis before it starts.
          </>
        }
        onCancel={() => {
          if (starting) return;
          setConfirmAnalyze(false);
          setAnalyzeError(null);
        }}
        onConfirm={() => void analyze()}
      >
        <p>
          Looptake crawls {current?.websiteUrl ?? 'the site on this workspace'} again and
          replaces the identity, audience, tone, value propositions, angles, keywords,
          competitors and palette with what it reads today.
        </p>
        <p>
          Every batch generated afterwards is written from the new reading. Suggestions you have
          already accepted, posts already scheduled and anything already published are untouched.
        </p>
      </Confirm>
    </div>
  );
}

/** `1 scheduled post` / `12 scheduled posts`, so the receipt reads like a sentence. */
function countLabel(count: number, noun: string): string {
  return `${count} ${noun}${count === 1 ? '' : 's'}`;
}

function ChipList({ label, items }: { readonly label: string; readonly items: readonly string[] }) {
  if (items.length === 0) return null;
  return (
    <div>
      <dt>{label}</dt>
      <dd>
        <ul className="lt-chips">
          {items.map((item) => (
            <li key={item} className="lt-chip">
              {item}
            </li>
          ))}
        </ul>
      </dd>
    </div>
  );
}
