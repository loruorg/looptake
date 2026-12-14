/**
 * Who did what, from where, and when: `GET /audit` for a filtered page, and
 * `GET /audit/{targetType}/{id}` for one object's full, unpaged history. Owner-only, outside
 * `/api/v1`, and shows actor and IP address.
 *
 * Unknown actions still render, humanised.
 */
import { useState } from 'react';
import { SESSION_API, apiRequest, field } from '../../lib/api';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { rows, str } from './parse';
import { dateTimeLabel, humanise, qs } from './format';

const PAGE_SIZE = 25;

/**
 * The actions this product records, in filter order. Mirrors the action names in
 * `crates/core/src/consent.rs`.
 */
const ACTIONS: readonly { readonly id: string; readonly label: string }[] = [
  { id: '', label: 'Every action' },
  { id: 'influencer.created', label: 'Likeness created' },
  { id: 'influencer.deleted', label: 'Likeness deleted' },
  { id: 'influencer.consent.attested', label: 'Consent attested' },
  { id: 'influencer.consent.withdrawn', label: 'Consent withdrawn' },
  { id: 'influencer.consent.refused', label: 'Consent refused' },
];

interface Entry {
  readonly id: string;
  readonly action: string;
  readonly actorType: string;
  readonly actorLabel: string | null;
  readonly targetType: string | null;
  readonly targetId: string | null;
  readonly ipAddress: string | null;
  readonly recordedAt: string | null;
}

interface Target {
  readonly type: string;
  readonly id: string;
}

function toEntry(item: unknown): Entry | null {
  const id = str(item, 'id');
  if (id === null) return null;
  const actor = field(item, 'actor');
  const target = field(item, 'target');
  return {
    id,
    action: str(item, 'action') ?? '',
    actorType: str(actor, 'type') ?? 'system',
    actorLabel: str(actor, 'label'),
    targetType: str(target, 'type'),
    targetId: str(target, 'id'),
    ipAddress: str(item, 'ipAddress'),
    recordedAt: str(item, 'recordedAt'),
  };
}

function toEntries(data: unknown): readonly Entry[] {
  const out: Entry[] = [];
  for (const item of rows(data, 'entries')) {
    const entry = toEntry(item);
    if (entry !== null) out.push(entry);
  }
  return out;
}

function actionLabel(action: string): string {
  return ACTIONS.find((option) => option.id === action)?.label ?? humanise(action);
}

/**
 * What the actor column says. A system actor has no id or label and gets its own word.
 */
function actorLabel(entry: Entry): string {
  if (entry.actorType === 'system') return 'The system';
  return entry.actorLabel ?? humanise(entry.actorType);
}

function EntryRows({ entries }: { readonly entries: readonly Entry[] }) {
  return (
    <>
      {entries.map((entry) => (
        <tr key={entry.id}>
          <td>{dateTimeLabel(entry.recordedAt)}</td>
          <td>
            <span className="lt-badge">{actionLabel(entry.action)}</span>
          </td>
          <td>
            {actorLabel(entry)}
            {entry.ipAddress && <span className="lt-cell-sub lt-mono">{entry.ipAddress}</span>}
          </td>
        </tr>
      ))}
    </>
  );
}

export default function AuditLog() {
  const [action, setAction] = useState('');
  const [page, setPage] = useState(1);
  const [target, setTarget] = useState<Target | null>(null);

  const log = useLoad<readonly Entry[]>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/audit${qs({ action, page, limit: PAGE_SIZE })}`, {
        signal,
      }).then(toEntries),
    [action, page],
  );

  const history = useLoad<readonly Entry[]>(
    (signal) => {
      if (target === null) return Promise.resolve([] as readonly Entry[]);
      return apiRequest<unknown>(
        'GET',
        `${SESSION_API}/audit/${encodeURIComponent(target.type)}/${encodeURIComponent(target.id)}`,
        { signal },
      ).then(toEntries);
    },
    [target?.type ?? '', target?.id ?? ''],
  );

  const entries = log.data ?? [];
  // No total is available; a full page is the only sign of another one.
  const maybeMore = entries.length === PAGE_SIZE;

  return (
    <div className="lt-screen">
      {target !== null && (
        <section aria-labelledby="lt-audit-history">
          <div className="lt-section-head">
            <h2 id="lt-audit-history">Everything recorded about this {target.type}</h2>
            <button
              type="button"
              className="lt-btn lt-btn-quiet lt-btn-sm"
              onClick={() => setTarget(null)}
            >
              Back to the whole log
            </button>
          </div>
          <div className="lt-panel">
            <p className="lt-dim">
              <span className="lt-mono">{target.id}</span>
            </p>
            {history.error != null && history.data === null ? (
              <Failed
                error={history.error}
                onRetry={history.reload}
                title="That history could not load."
              />
            ) : history.data === null ? (
              <Loading label="Loading the history" rows={3} height="2.75rem" />
            ) : history.data.length === 0 ? (
              <Empty title="Nothing is recorded about it">
                The object exists and no audited action has been taken on it, or it belongs to
                another team.
              </Empty>
            ) : (
              <div className="lt-table-wrap" tabIndex={0} role="region" aria-label="Object history">
                <table className="lt-table">
                  <thead>
                    <tr>
                      <th scope="col">When</th>
                      <th scope="col">Action</th>
                      <th scope="col">Who</th>
                    </tr>
                  </thead>
                  <tbody>
                    <EntryRows entries={history.data} />
                  </tbody>
                </table>
              </div>
            )}
          </div>
        </section>
      )}

      <section aria-labelledby="lt-audit">
        <div className="lt-section-head">
          <h2 id="lt-audit">Activity</h2>
          <div className="lt-field lt-ledger-filter">
            <label htmlFor="lt-audit-action">Show</label>
            <select
              id="lt-audit-action"
              className="lt-select"
              value={action}
              onChange={(event) => {
                setAction(event.target.value);
                setPage(1);
              }}
            >
              {ACTIONS.map((option) => (
                <option key={option.id || 'all'} value={option.id}>
                  {option.label}
                </option>
              ))}
            </select>
          </div>
        </div>

        {log.error != null && log.data === null ? (
          <Failed error={log.error} onRetry={log.reload} title="The activity log could not load." />
        ) : log.data === null ? (
          <Loading label="Loading the activity log" rows={6} height="2.75rem" />
        ) : entries.length === 0 ? (
          <Empty title={action === '' ? 'Nothing recorded yet' : 'No actions of that kind'}>
            {action === ''
              ? 'This log records the actions that need a record afterwards: a likeness created or deleted, and every consent decision taken about one. It fills the first time somebody takes one.'
              : 'Nothing of that kind on this team yet. Switch the filter back to every action to see the whole log.'}
          </Empty>
        ) : (
          <div className={log.pending ? 'lt-refreshing' : undefined}>
            <div className="lt-table-wrap" tabIndex={0} role="region" aria-label="Activity log">
              <table className="lt-table">
                <thead>
                  <tr>
                    <th scope="col">When</th>
                    <th scope="col">Action</th>
                    <th scope="col">Who</th>
                    <th scope="col">What</th>
                  </tr>
                </thead>
                <tbody>
                  {entries.map((entry) => (
                    <tr key={entry.id}>
                      <td>{dateTimeLabel(entry.recordedAt)}</td>
                      <td>
                        <span className="lt-badge">{actionLabel(entry.action)}</span>
                      </td>
                      <td>
                        {actorLabel(entry)}
                        {entry.ipAddress && (
                          <span className="lt-cell-sub lt-mono">{entry.ipAddress}</span>
                        )}
                      </td>
                      <td>
                        {entry.targetType && entry.targetId ? (
                          <button
                            type="button"
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            onClick={() => {
                              const kind = entry.targetType;
                              const id = entry.targetId;
                              if (kind !== null && id !== null) setTarget({ type: kind, id });
                            }}
                          >
                            Whole history
                          </button>
                        ) : (
                          <span className="lt-dim">The team</span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>

            <nav className="lt-pager" aria-label="Activity pages">
              {/* `aria-disabled`, not `disabled`: pressing Next onto the last page is what
                  disables Next, and a disabled button drops the focus that was on it. */}
              <div className="lt-cluster">
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  onClick={() => {
                    if (page > 1) setPage(page - 1);
                  }}
                  aria-disabled={page <= 1}
                >
                  Previous
                </button>
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  onClick={() => {
                    if (maybeMore) setPage(page + 1);
                  }}
                  aria-disabled={!maybeMore}
                >
                  Next
                </button>
              </div>
              <p className="lt-pager-count" aria-live="polite">
                Page <span className="lt-num">{page}</span>,{' '}
                <span className="lt-num">{entries.length}</span>{' '}
                {entries.length === 1 ? 'entry' : 'entries'}
              </p>
            </nav>
          </div>
        )}
      </section>
    </div>
  );
}
