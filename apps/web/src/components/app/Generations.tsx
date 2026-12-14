/**
 * The suggestion queue, as a table, for scanning, filtering and reading one suggestion in full.
 * Reviewing happens in Turbo; nothing here uses the plan or publishes.
 *
 * Status filters on the server; format filters only the loaded page, and the toolbar says so.
 * The pager has no total: Next is offered while pages come back full.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { API_V1, apiRequest, field } from '../../lib/api';
import { currentWorkspaceId, withWorkspace } from '../../lib/workspace';
import {
  formatName,
  keepCost,
  ruleLabel,
  secondsLabel,
  statusLabel,
  statusMeaning,
  toDeck,
  toSuggestion,
  toSuggestions,
  type Deck,
  type Suggestion,
} from '../../lib/generations';
import { FORMATS } from '../../data/formats';
import { dateTimeLabel, qs } from './format';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { Empty, Failed, Loading } from './ScreenState.tsx';

interface Props {
  /** The values `GET /generations` accepts for `status`, from the API registry. */
  readonly statuses: readonly string[];
  /** The `limit` this screen asks for, which is also the page-full test the pager uses. */
  readonly pageSize: number;
}

type Detail =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly suggestion: Suggestion; readonly deck: Deck | null }
  | { readonly kind: 'failed'; readonly error: unknown };

/** Which badge tone a status takes. Accepted and scheduled are progress; discarded is not. */
function statusTone(status: string): string {
  if (status === 'accepted' || status === 'scheduled') return 'lt-badge lt-badge-good';
  if (status === 'discarded') return 'lt-badge lt-badge-bad';
  return 'lt-badge';
}

/**
 * The brand-safety badge, or nothing. Only `flagged` and `withheld` are drawn.
 */
function reviewBadge(verdict: string | null): { label: string; tone: string } | null {
  if (verdict === 'withheld') return { label: 'Withheld', tone: 'lt-badge lt-badge-bad' };
  if (verdict === 'flagged') return { label: 'Flagged', tone: 'lt-badge' };
  return null;
}

export default function Generations({ statuses, pageSize }: Props) {
  const ids = useId();
  const statusId = `${ids}-status`;
  const formatId = `${ids}-format`;
  const tableId = `${ids}-table`;

  const [status, setStatus] = useState('');
  const [formatFilter, setFormatFilter] = useState('');
  const [page, setPage] = useState(1);
  const [reloads, setReloads] = useState(0);

  const [rows, setRows] = useState<readonly Suggestion[] | null>(null);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState<unknown>(null);
  const [announcement, setAnnouncement] = useState('');

  const [expanded, setExpanded] = useState<string | null>(null);
  const [details, setDetails] = useState<Readonly<Record<string, Detail>>>({});

  const regionRef = useRef<HTMLDivElement>(null);
  /** First load draws a skeleton; every load after it dims the answer already on screen. */
  const firstLoad = rows === null;

  useEffect(() => {
    const controller = new AbortController();
    setBusy(true);
    setError(null);

    const path = withWorkspace(
      `${API_V1}/generations${qs({ status, page, limit: pageSize })}`,
      currentWorkspaceId(),
    );

    apiRequest<unknown>('GET', path, { signal: controller.signal })
      .then((data) => {
        const list = toSuggestions(data);
        setRows(list);
        setBusy(false);
        setAnnouncement(
          list.length === 0
            ? `No suggestions on page ${page}.`
            : `${list.length} suggestions on page ${page}.`,
        );
      })
      .catch((cause: unknown) => {
        if (cause instanceof DOMException && cause.name === 'AbortError') return;
        setError(cause);
        setBusy(false);
      });

    return () => controller.abort();
  }, [page, pageSize, reloads, status]);

  const loadDetail = useCallback((id: string) => {
    setDetails((previous) => ({ ...previous, [id]: { kind: 'loading' } }));
    apiRequest<unknown>('GET', `${API_V1}/generations/${encodeURIComponent(id)}`)
      .then((data) => {
        const suggestion = toSuggestion(data);
        if (suggestion === null) {
          setDetails((previous) => ({ ...previous, [id]: { kind: 'failed', error: null } }));
          return;
        }
        setDetails((previous) => ({
          ...previous,
          [id]: { kind: 'ready', suggestion, deck: toDeck(field(data, 'deck')) },
        }));
      })
      .catch((cause: unknown) => {
        setDetails((previous) => ({ ...previous, [id]: { kind: 'failed', error: cause } }));
      });
  }, []);

  const toggle = useCallback(
    (id: string) => {
      setExpanded((current) => (current === id ? null : id));
      if (details[id] === undefined || details[id].kind === 'failed') loadDetail(id);
    },
    [details, loadDetail],
  );

  /*
    The format filter runs on the loaded page (the endpoint has none); the count says so.
  */
  const visible = useMemo(() => {
    if (rows === null) return [];
    return formatFilter === '' ? rows : rows.filter((row) => row.format === formatFilter);
  }, [formatFilter, rows]);

  const filtered = status !== '' || formatFilter !== '';
  const hasNextPage = rows !== null && rows.length === pageSize;

  const goToPage = useCallback(
    (next: number) => {
      if (next < 1) return;
      setPage(next);
      setExpanded(null);
      // A page change is this app's version of a route change: the rows are replaced wholesale,
      // so focus moves to the region that holds them instead of staying on a pager button that
      // may now be inert.
      setAnnouncement(`Loading page ${next}.`);
      regionRef.current?.focus();
    },
    [],
  );

  const clearFilters = useCallback(() => {
    setStatus('');
    setFormatFilter('');
    setPage(1);
  }, []);

  return (
    <div className="lt-screen lt-gen">
      <header className="lt-screen-head">
        <div>
          <h1>Suggestion queue</h1>
          <p>
            Everything Looptake has written for this brand, newest first. Reading is free; only
            keeping a Studio suggestion uses the plan, and that happens in Turbo.
          </p>
        </div>
        <a className="lt-btn lt-btn-primary" href="/app/turbo">
          Review in Turbo
        </a>
      </header>

      <p className="lt-sr-only" role="status" aria-live="polite">
        {announcement}
      </p>

      <div>
        {/* Named as a group, the way the analytics toolbar is. Both apply on change rather than
            behind an Apply press, so neither is a form, and without the label a screen reader
            meets two unexplained selects between the heading and the table. */}
        <div className="lt-toolbar" role="group" aria-label="Filters">
          <div className="lt-field">
            <label htmlFor={statusId}>Status</label>
            <select
              id={statusId}
              className="lt-select"
              value={status}
              onChange={(event) => {
                setStatus(event.target.value);
                setPage(1);
                setExpanded(null);
              }}
            >
              <option value="">Every status</option>
              {statuses.map((value) => (
                <option key={value} value={value}>
                  {statusLabel(value)}
                </option>
              ))}
            </select>
          </div>

          <div className="lt-field">
            <label htmlFor={formatId}>Format</label>
            <select
              id={formatId}
              className="lt-select"
              value={formatFilter}
              onChange={(event) => setFormatFilter(event.target.value)}
              aria-describedby={`${formatId}-hint`}
            >
              <option value="">Every format</option>
              {FORMATS.map((entry) => (
                <option key={entry.id} value={entry.id}>
                  {entry.name}
                </option>
              ))}
            </select>
          </div>

          <div className="lt-toolbar-spacer" />

          {filtered && (
            <button className="lt-btn lt-btn-quiet lt-btn-sm" type="button" onClick={clearFilters}>
              Clear filters
            </button>
          )}
          <button
            className="lt-btn lt-btn-quiet lt-btn-sm"
            type="button"
            onClick={() => setReloads((value) => value + 1)}
            aria-busy={busy}
          >
            Refresh
          </button>
        </div>

        <p className="lt-gen-hint lt-faint" id={`${formatId}-hint`}>
          Status is applied by Looptake across the whole queue. Format narrows the{' '}
          <span className="lt-num">{pageSize}</span> rows on this page, because the endpoint takes
          no format parameter.
        </p>
      </div>

      {error !== null && (
        <Failed
          error={error}
          title="The queue could not load."
          onRetry={() => setReloads((value) => value + 1)}
        />
      )}

      {error === null && firstLoad && busy && <Loading label="Loading the suggestion queue" rows={6} />}

      {error === null && rows !== null && rows.length === 0 && !filtered && page === 1 && (
        <Empty
          as="h2"
          media={EMPTY_MEDIA.generations}
          title="Nothing in the queue yet"
          action={
            <a className="lt-btn lt-btn-primary" href="/app/turbo">
              Generate the first batch
            </a>
          }
        >
          Looptake writes suggestions from your website, and generating them uses a little of the plan
          for the writing. Run a batch in Turbo and every suggestion in it, kept or skipped, shows up here.
        </Empty>
      )}

      {error === null && rows !== null && rows.length === 0 && (filtered || page > 1) && (
        <Empty
          as="h2"
          title="Nothing matches"
          action={
            filtered ? (
              <button className="lt-btn lt-btn-quiet" type="button" onClick={clearFilters}>
                Clear filters
              </button>
            ) : (
              <button className="lt-btn lt-btn-quiet" type="button" onClick={() => goToPage(1)}>
                Back to page 1
              </button>
            )
          }
        >
          {filtered
            ? `No ${status === '' ? '' : `${statusLabel(status).toLowerCase()} `}suggestions came back for this filter.`
            : `Page ${page} is empty. The queue is shorter than it was when this page was opened.`}
        </Empty>
      )}

      {error === null && rows !== null && rows.length > 0 && (
        <div>
          <div
            className={busy ? 'lt-table-wrap lt-refreshing' : 'lt-table-wrap'}
            role="region"
            aria-label="Suggestion queue"
            tabIndex={0}
            ref={regionRef}
            id={tableId}
          >
            <table className="lt-table">
              <thead>
                <tr>
                  <th scope="col">Hook</th>
                  <th scope="col">Format</th>
                  <th scope="col" className="lt-num">
                    Score
                  </th>
                  <th scope="col">Status</th>
                  <th scope="col">Written</th>
                  <th scope="col">
                    <span className="lt-sr-only">Details</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {/* The page loaded, the format menu hid all of it. Said inside the table, where
                    the rows would have been, rather than by leaving an empty grid on screen. */}
                {visible.length === 0 && (
                  <tr>
                    <td colSpan={6}>
                      No {formatName(formatFilter)} suggestions among the{' '}
                      <span className="lt-num">{rows.length}</span> rows on this page.{' '}
                      <button
                        className="lt-btn lt-btn-ghost lt-btn-sm"
                        type="button"
                        onClick={() => setFormatFilter('')}
                      >
                        Show every format
                      </button>
                    </td>
                  </tr>
                )}
                {visible.map((row) => {
                  const open = expanded === row.id;
                  const detail = details[row.id];
                  const cost = keepCost(row.format);
                  return [
                    <tr key={row.id}>
                      <td>
                        <span className="lt-cell-strong">{row.caption || 'No hook written'}</span>
                        {row.hashtags.length > 0 && (
                          <span className="lt-cell-sub">{row.hashtags.join(' ')}</span>
                        )}
                      </td>
                      <td>
                        <span className="lt-badge">{formatName(row.format)}</span>
                        <span className="lt-cell-sub">
                          {cost === 0
                            ? 'Turbo · free to keep'
                            : cost === null
                              ? 'Cost unknown'
                              : 'Studio · uses the plan'}
                        </span>
                      </td>
                      <td className="lt-num">{row.score === null ? '-' : row.score}</td>
                      <td>
                        <span className={statusTone(row.status)}>{statusLabel(row.status)}</span>
                        {(() => {
                          const badge = reviewBadge(row.reviewVerdict);
                          return badge === null ? null : (
                            <span className="lt-cell-sub">
                              <span className={badge.tone}>{badge.label}</span>
                            </span>
                          );
                        })()}
                      </td>
                      <td className="lt-num">{dateTimeLabel(row.createdAt)}</td>
                      <td>
                        <button
                          className="lt-btn lt-btn-quiet lt-btn-sm"
                          type="button"
                          onClick={() => toggle(row.id)}
                          aria-expanded={open}
                          /* Only while the target exists, so `aria-controls` never dangles. */
                          aria-controls={open ? `${ids}-detail-${row.id}` : undefined}
                        >
                          {open ? 'Hide' : 'Details'}
                        </button>
                      </td>
                    </tr>,
                    open ? (
                      <tr key={`${row.id}-detail`} id={`${ids}-detail-${row.id}`} className="lt-gen-detail-row">
                        <td colSpan={6}>
                          {detail === undefined || detail.kind === 'loading' ? (
                            <Loading label={`Reading ${row.caption || 'this suggestion'}`} rows={2} height="2rem" />
                          ) : detail.kind === 'failed' ? (
                            <Failed
                              error={detail.error}
                              title="That suggestion could not be read."
                              onRetry={() => loadDetail(row.id)}
                            />
                          ) : (
                            <dl className="lt-kv lt-gen-detail">
                              <div>
                                <dt>Status</dt>
                                <dd>
                                  {statusLabel(detail.suggestion.status)}
                                  {statusMeaning(detail.suggestion.status) !== null && (
                                    <span className="lt-cell-sub">
                                      {statusMeaning(detail.suggestion.status)}
                                    </span>
                                  )}
                                </dd>
                              </div>
                              {detail.suggestion.postCaption !== null && (
                                <div>
                                  <dt>Post caption</dt>
                                  <dd>{detail.suggestion.postCaption}</dd>
                                </div>
                              )}
                              {detail.suggestion.why !== null && (
                                <div>
                                  <dt>Why this one</dt>
                                  <dd>{detail.suggestion.why}</dd>
                                </div>
                              )}
                              {detail.suggestion.angle !== null && (
                                <div>
                                  <dt>Angle</dt>
                                  <dd>{detail.suggestion.angle}</dd>
                                </div>
                              )}
                              {detail.suggestion.findings.length > 0 && (
                                <div>
                                  <dt>Brand safety</dt>
                                  <dd>
                                    {detail.suggestion.reviewVerdict === 'withheld'
                                      ? 'This suggestion cannot be accepted until the copy changes.'
                                      : 'Worth a look before this publishes. It can still be accepted.'}
                                    <ul className="lt-gen-findings">
                                      {detail.suggestion.findings.map((finding, index) => (
                                        <li key={`${finding.rule}-${index}`}>
                                          <strong>{ruleLabel(finding.rule)}</strong>
                                          {/* The quote first, because the phrase is the thing the
                                              customer edits. A reason with nothing to point at is
                                              a block they can only respond to by regenerating. */}
                                          {finding.quote !== '' && (
                                            <span className="lt-gen-quote">“{finding.quote}”</span>
                                          )}
                                          <span className="lt-cell-sub">{finding.detail}</span>
                                        </li>
                                      ))}
                                    </ul>
                                  </dd>
                                </div>
                              )}
                              <div>
                                <dt>Deck</dt>
                                <dd>
                                  {detail.deck === null ? (
                                    'No deck yet. Studio formats render on Looptake rather than from a deck.'
                                  ) : (
                                    <>
                                      <span className="lt-num">{detail.deck.slides.length}</span>{' '}
                                      {detail.deck.slides.length === 1 ? 'slide' : 'slides'} ·{' '}
                                      <span className="lt-num">
                                        {secondsLabel(detail.deck.durationMs)}
                                      </span>
                                      s · {detail.deck.ratio} ·{' '}
                                      <span className="lt-num">{detail.deck.fps}</span> fps ·{' '}
                                      {detail.deck.background.kind} background
                                      <span className="lt-cell-sub">
                                        The rendered preview of this deck is on the card in Turbo.
                                      </span>
                                    </>
                                  )}
                                </dd>
                              </div>
                              <div>
                                <dt>Id</dt>
                                <dd className="lt-mono">{detail.suggestion.id}</dd>
                              </div>
                            </dl>
                          )}
                        </td>
                      </tr>
                    ) : null,
                  ];
                })}
              </tbody>
            </table>
          </div>

          <nav className="lt-pager" aria-label="Queue pages">
            {/* `aria-disabled`, not `disabled`, so focus stays on the pager buttons. */}
            <div className="lt-cluster">
              <button
                className="lt-btn lt-btn-quiet lt-btn-sm"
                type="button"
                aria-disabled={page === 1}
                onClick={() => {
                  if (page > 1) goToPage(page - 1);
                }}
              >
                Previous
              </button>
              <button
                className="lt-btn lt-btn-quiet lt-btn-sm"
                type="button"
                aria-disabled={!hasNextPage}
                onClick={() => {
                  if (hasNextPage) goToPage(page + 1);
                }}
              >
                Next
              </button>
            </div>
            <p className="lt-pager-count">
              Showing <span className="lt-num">{visible.length}</span> of{' '}
              <span className="lt-num">{rows.length}</span> rows on page{' '}
              <span className="lt-num">{page}</span>
              {formatFilter !== '' && ` · filtered to ${formatName(formatFilter)}`}
            </p>
          </nav>

          {!hasNextPage && (
            <p className="lt-gen-hint lt-faint">
              That is the end of the queue for this filter.
            </p>
          )}
        </div>
      )}
    </div>
  );
}
