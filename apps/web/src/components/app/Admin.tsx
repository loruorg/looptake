/**
 * Platform admin console. Reads and writes `/api/admin`, which answers 403 for everyone but
 * platform admins. Every mutation asks for a reason, and the API logs it.
 */
import '../../lib/blob';
import { useCallback, useId, useState } from 'react';
import type { ReactNode } from 'react';

type Submit = { preventDefault(): void };
import { ApiError, apiRequest, field } from '../../lib/api';
import Confirm from './Confirm';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import type { Loaded } from './useLoad';
import { bool, num, rows, str } from './parse';
import { dateTimeLabel, humanise, int, qs } from './format';

const ADMIN_API = '/api/admin';
const LIMIT = 50;

/* ── Data ─────────────────────────────────────────────────────────────── */

interface User {
  readonly id: string;
  readonly email: string;
  readonly displayName: string | null;
  readonly platformAdmin: boolean;
  readonly disabledAt: string | null;
  readonly deletedAt: string | null;
  readonly createdAt: string | null;
  readonly lastLoginAt: string | null;
}

interface Team {
  readonly id: string;
  readonly name: string;
  readonly slug: string | null;
  readonly plan: string;
  readonly subscriptionStatus: string | null;
  /** This period's provider cost, in micro-USD. */
  readonly usageMicros: number;
  readonly members: number;
  readonly createdAt: string | null;
}

interface Job {
  readonly id: string;
  readonly teamId: string | null;
  readonly kind: string;
  readonly status: string;
  readonly attempts: number;
  readonly maxAttempts: number;
  readonly lastError: string | null;
  readonly runAt: string | null;
}

interface Flag {
  readonly key: string;
  readonly value: unknown;
  readonly updatedAt: string | null;
  readonly updatedBy: string | null;
}

function toUser(item: unknown): User {
  return {
    id: str(item, 'id') ?? '',
    email: str(item, 'email') ?? '',
    displayName: str(item, 'displayName'),
    platformAdmin: bool(item, 'platformAdmin'),
    disabledAt: str(item, 'disabledAt'),
    deletedAt: str(item, 'deletedAt'),
    createdAt: str(item, 'createdAt'),
    lastLoginAt: str(item, 'lastLoginAt'),
  };
}

function toTeam(item: unknown): Team {
  return {
    id: str(item, 'id') ?? '',
    name: str(item, 'name') ?? '',
    slug: str(item, 'slug'),
    plan: str(item, 'plan') ?? 'free',
    subscriptionStatus: str(item, 'subscriptionStatus'),
    usageMicros: num(item, 'usageMicros'),
    members: num(item, 'members'),
    createdAt: str(item, 'createdAt'),
  };
}

function toJob(item: unknown): Job {
  return {
    id: str(item, 'id') ?? '',
    teamId: str(item, 'teamId'),
    kind: str(item, 'kind') ?? '',
    status: str(item, 'status') ?? '',
    attempts: num(item, 'attempts'),
    maxAttempts: num(item, 'maxAttempts'),
    lastError: str(item, 'lastError'),
    runAt: str(item, 'runAt'),
  };
}

function get<T>(path: string, signal: AbortSignal, map: (data: unknown) => T): Promise<T> {
  return apiRequest<unknown>('GET', `${ADMIN_API}${path}`, { signal }).then(map);
}

function post(path: string, body: Record<string, unknown>): Promise<unknown> {
  return apiRequest<unknown>('POST', `${ADMIN_API}${path}`, { body });
}

function put(path: string, body: Record<string, unknown>): Promise<unknown> {
  return apiRequest<unknown>('PUT', `${ADMIN_API}${path}`, { body });
}

/** Micro-USD as dollars and cents. Operators see amounts; customers never do. */
function micros(value: number): string {
  return `$${(value / 1_000_000).toFixed(2)}`;
}

const PLAN_IDS = ['free', 'starter', 'plus', 'ultra', 'team', 'scale', 'enterprise'] as const;

const enc = encodeURIComponent;

function denied(error: unknown): boolean {
  return error instanceof ApiError && (error.status === 401 || error.status === 403);
}

function short(id: string | null): ReactNode {
  if (id === null) return <span className="lt-dim">-</span>;
  return (
    <span className="lt-mono" title={id}>
      {id.slice(0, 8)}
    </span>
  );
}

/* ── Shared pieces ────────────────────────────────────────────────────── */

type Mood = 'idle' | 'happy' | 'think' | 'work' | 'sleep' | 'wow' | 'sad';

function Blob({ mood, size = 96 }: { readonly mood: Mood; readonly size?: number }) {
  return <lt-blob mood={mood} size={size} aria-hidden />;
}

function BlobState({
  mood,
  title,
  children,
  action,
}: {
  readonly mood: Mood;
  readonly title: string;
  readonly children?: ReactNode;
  readonly action?: ReactNode;
}) {
  return (
    <div className="lt-state lt-admin-state">
      <Blob mood={mood} />
      <h3>{title}</h3>
      {children && <p>{children}</p>}
      {action}
    </div>
  );
}

/** Loading, error and empty states for one read, with the mascot. */
function View<T>({
  load,
  what,
  empty,
  children,
}: {
  readonly load: Loaded<T>;
  readonly what: string;
  readonly empty?: (data: T) => boolean;
  readonly children: (data: T) => ReactNode;
}) {
  if (load.error != null && load.data === null) {
    return (
      <div className="lt-admin-state">
        <Blob mood="sad" />
        <Failed error={load.error} onRetry={load.reload} title={`${what} did not load.`} />
      </div>
    );
  }
  if (load.data === null) {
    return (
      <div className="lt-admin-state">
        <Blob mood="work" />
        <Loading label={`Loading ${what.toLowerCase()}`} rows={4} height="2.5rem" />
      </div>
    );
  }
  if (empty?.(load.data)) return <BlobState mood="sleep" title="Nothing here" />;
  return <div className={load.pending ? 'lt-refreshing' : undefined}>{children(load.data)}</div>;
}

function Table({ label, head, children }: { readonly label: string; readonly head: readonly string[]; readonly children: ReactNode }) {
  return (
    <div className="lt-table-wrap" tabIndex={0} role="region" aria-label={label}>
      <table className="lt-table">
        <thead>
          <tr>
            {head.map((h) => (
              <th key={h} scope="col">
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </div>
  );
}

/** A mutation waiting for its reason. `run` returns the success message. */
interface Ask {
  readonly title: string;
  readonly body?: ReactNode;
  readonly confirmLabel: string;
  readonly tone?: 'danger' | 'primary';
  readonly run: (reason: string) => Promise<string>;
}

type AskFn = (ask: Ask) => void;

function ReasonDialog({
  ask,
  onClose,
  onDone,
}: {
  readonly ask: Ask | null;
  readonly onClose: () => void;
  readonly onDone: (message: string) => void;
}) {
  const id = useId();
  const [reason, setReason] = useState('');
  const [missing, setMissing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const confirm = () => {
    if (ask === null) return;
    const text = reason.trim();
    if (text === '') {
      setMissing(true);
      return;
    }
    setBusy(true);
    setError(null);
    ask.run(text).then(
      (message) => {
        setBusy(false);
        onDone(message);
      },
      (cause: unknown) => {
        setBusy(false);
        setError(cause);
      },
    );
  };

  return (
    <Confirm
      open={ask !== null}
      title={ask?.title ?? ''}
      confirmLabel={ask?.confirmLabel ?? 'Confirm'}
      tone={ask?.tone ?? 'primary'}
      busy={busy}
      error={error}
      onConfirm={confirm}
      onCancel={onClose}
    >
      {ask?.body && <p>{ask.body}</p>}
      <div className="lt-field">
        <label htmlFor={id}>Reason</label>
        <textarea
          id={id}
          className="lt-input"
          rows={3}
          maxLength={500}
          value={reason}
          aria-invalid={missing}
          aria-describedby={missing ? `${id}-msg` : undefined}
          onChange={(event) => {
            setReason(event.target.value);
            setMissing(false);
          }}
        />
        {missing && (
          <p className="lt-field-msg" id={`${id}-msg`}>
            Add a reason.
          </p>
        )}
      </div>
    </Confirm>
  );
}

function Search({ label, onSearch }: { readonly label: string; readonly onSearch: (q: string) => void }) {
  const id = useId();
  const [draft, setDraft] = useState('');
  return (
    <form
      className="lt-toolbar"
      role="search"
      onSubmit={(event) => {
        event.preventDefault();
        onSearch(draft.trim());
      }}
    >
      <div className="lt-field">
        <label htmlFor={id}>{label}</label>
        <input id={id} className="lt-input" type="search" value={draft} onChange={(e) => setDraft(e.target.value)} />
      </div>
      <button type="submit" className="lt-btn lt-btn-quiet">
        Search
      </button>
    </form>
  );
}

/* ── Overview ─────────────────────────────────────────────────────────── */

function Overview({ data }: { readonly data: unknown }) {
  const at = (group: string, key: string) => num(field(data, group), key);
  const tiles: readonly [string, number][] = [
    ['Users', at('users', 'total')],
    ['New in 24 h', at('users', 'newLast24h')],
    ['Admins', at('users', 'admins')],
    ['Disabled', at('users', 'disabled')],
    ['Teams', at('teams', 'total')],
    ['Paying subscriptions', at('subscriptions', 'active')],
    ['Jobs pending', at('jobs', 'pending')],
    ['Jobs running', at('jobs', 'running')],
    ['Jobs dead', at('jobs', 'dead')],
    ['Generations in 24 h', at('generations', 'last24h')],
  ];
  return (
    <div className="lt-stats">
      {tiles.map(([label, value]) => (
        <div key={label} className="lt-stat">
          <p className="lt-stat-label">{label}</p>
          <p className="lt-stat-value">{int(value)}</p>
        </div>
      ))}
    </div>
  );
}

/* ── Users ────────────────────────────────────────────────────────────── */

function userStatus(user: User): ReactNode {
  if (user.deletedAt) return <span className="lt-badge lt-badge-bad">Deleted</span>;
  if (user.disabledAt) return <span className="lt-badge lt-badge-warn">Disabled</span>;
  return <span className="lt-badge lt-badge-good">Active</span>;
}

function Users({ ask }: { readonly ask: AskFn }) {
  const [q, setQ] = useState('');
  const [open, setOpen] = useState<string | null>(null);
  const list = useLoad((signal) => get(`/users${qs({ q, limit: LIMIT })}`, signal, (d) => rows(d, 'users').map(toUser)), [q]);

  return (
    <div className="lt-screen">
      {open !== null && <UserDetail id={open} ask={ask} onBack={() => setOpen(null)} onChange={list.reload} />}
      <Search label="Email or name" onSearch={setQ} />
      <View load={list} what="Users" empty={(d) => d.length === 0}>
        {(users) => (
          <Table label="Users" head={['Email', 'Status', 'Created', 'Last sign-in', '']}>
            {users.map((user) => (
              <tr key={user.id}>
                <td>
                  <span className="lt-cell-strong">{user.email}</span>
                  {user.platformAdmin && <span className="lt-badge"> Admin</span>}
                  {user.displayName && <span className="lt-cell-sub">{user.displayName}</span>}
                </td>
                <td>{userStatus(user)}</td>
                <td>{dateTimeLabel(user.createdAt)}</td>
                <td>{dateTimeLabel(user.lastLoginAt)}</td>
                <td>
                  <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => setOpen(user.id)}>
                    Open
                  </button>
                </td>
              </tr>
            ))}
          </Table>
        )}
      </View>
    </div>
  );
}

function UserDetail({
  id,
  ask,
  onBack,
  onChange,
}: {
  readonly id: string;
  readonly ask: AskFn;
  readonly onBack: () => void;
  readonly onChange: () => void;
}) {
  const detail = useLoad(
    (signal) =>
      get(`/users/${enc(id)}`, signal, (d) => ({
        user: toUser(field(d, 'user')),
        teams: rows(d, 'teams'),
        sessions: num(d, 'liveSessions'),
      })),
    [id],
  );

  const act = (path: string, done: string) => async (reason: string) => {
    await post(`/users/${enc(id)}/${path}`, { reason });
    detail.reload();
    onChange();
    return done;
  };

  return (
    <section className="lt-panel lt-admin-detail" aria-label="User">
      <View load={detail} what="User">
        {({ user, teams, sessions }) => (
          <>
            <div className="lt-section-head">
              <h2>{user.email}</h2>
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onBack}>
                Close
              </button>
            </div>
            <dl className="lt-kv lt-admin-kv">
              <div>
                <dt>Status</dt>
                <dd>{userStatus(user)}</dd>
              </div>
              <div>
                <dt>Name</dt>
                <dd>{user.displayName ?? '-'}</dd>
              </div>
              <div>
                <dt>Live sessions</dt>
                <dd>{int(sessions)}</dd>
              </div>
              <div>
                <dt>Last sign-in</dt>
                <dd>{dateTimeLabel(user.lastLoginAt)}</dd>
              </div>
              <div>
                <dt>ID</dt>
                <dd className="lt-mono">{user.id}</dd>
              </div>
            </dl>
            {teams.length > 0 && (
              <Table label="Teams of this user" head={['Team', 'Role']}>
                {teams.map((team) => (
                  <tr key={str(team, 'id') ?? ''}>
                    <td>{str(team, 'name')}</td>
                    <td>{humanise(str(team, 'role') ?? '')}</td>
                  </tr>
                ))}
              </Table>
            )}
            <div className="lt-cluster">
              {user.disabledAt ? (
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  onClick={() => ask({ title: `Enable ${user.email}?`, confirmLabel: 'Enable', run: act('enable', 'User enabled.') })}
                >
                  Enable
                </button>
              ) : (
                <button
                  type="button"
                  className="lt-btn lt-btn-quiet lt-btn-sm"
                  onClick={() =>
                    ask({
                      title: `Disable ${user.email}?`,
                      body: 'They cannot sign in until enabled again.',
                      confirmLabel: 'Disable',
                      tone: 'danger',
                      run: act('disable', 'User disabled.'),
                    })
                  }
                >
                  Disable
                </button>
              )}
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                onClick={() =>
                  ask({
                    title: 'Sign out everywhere?',
                    body: `Ends all ${int(sessions)} live sessions of ${user.email}.`,
                    confirmLabel: 'Revoke sessions',
                    tone: 'danger',
                    run: async (reason) => {
                      const data = await post(`/users/${enc(id)}/revoke-sessions`, { reason });
                      detail.reload();
                      return `${int(num(data, 'revoked'))} sessions revoked.`;
                    },
                  })
                }
              >
                Revoke sessions
              </button>
            </div>
          </>
        )}
      </View>
    </section>
  );
}

/* ── Teams ────────────────────────────────────────────────────────────── */

function Teams({ ask }: { readonly ask: AskFn }) {
  const [q, setQ] = useState('');
  const [open, setOpen] = useState<string | null>(null);
  const list = useLoad((signal) => get(`/teams${qs({ q, limit: LIMIT })}`, signal, (d) => rows(d, 'teams').map(toTeam)), [q]);

  return (
    <div className="lt-screen">
      {open !== null && <TeamDetail id={open} ask={ask} onBack={() => setOpen(null)} onChange={list.reload} />}
      <Search label="Team name or slug" onSearch={setQ} />
      <View load={list} what="Teams" empty={(d) => d.length === 0}>
        {(teams) => (
          <Table label="Teams" head={['Team', 'Plan', 'Members', 'Created', '']}>
            {teams.map((team) => (
              <tr key={team.id}>
                <td>
                  <span className="lt-cell-strong">{team.name}</span>
                  {team.slug && <span className="lt-cell-sub lt-mono">{team.slug}</span>}
                </td>
                <td>{humanise(team.plan)}</td>
                <td className="lt-num">{int(team.members)}</td>
                <td>{dateTimeLabel(team.createdAt)}</td>
                <td>
                  <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => setOpen(team.id)}>
                    Open
                  </button>
                </td>
              </tr>
            ))}
          </Table>
        )}
      </View>
    </div>
  );
}

function TeamDetail({
  id,
  ask,
  onBack,
  onChange,
}: {
  readonly id: string;
  readonly ask: AskFn;
  readonly onBack: () => void;
  readonly onChange: () => void;
}) {
  const ids = useId();
  const [plan, setPlan] = useState<string>('enterprise');
  const [seats, setSeats] = useState('');
  const [until, setUntil] = useState('');
  const [credits, setCredits] = useState('');
  const [parallel, setParallel] = useState('');
  const [planBad, setPlanBad] = useState<string | null>(null);
  const detail = useLoad(
    (signal) =>
      get(`/teams/${enc(id)}`, signal, (d) => ({
        team: toTeam(field(d, 'team')),
        members: rows(d, 'members'),
        usage: rows(d, 'usage'),
      })),
    [id],
  );

  const refresh = () => {
    detail.reload();
    onChange();
  };

  const setTeamPlan = (event: Submit, team: Team) => {
    event.preventDefault();
    const body: Record<string, unknown> = { plan };
    if (plan !== 'free') {
      const end = new Date(until);
      if (Number.isNaN(end.getTime()) || end.getTime() <= Date.now()) {
        setPlanBad('Pick a date in the future.');
        return;
      }
      body.until = end.toISOString();
      if (seats.trim()) body.seats = Number(seats);
      if (credits.trim()) body.credits = Number(credits);
      if (parallel.trim()) body.parallelJobs = Number(parallel);
      if (plan === 'enterprise' && (!credits.trim() || !parallel.trim())) {
        setPlanBad('Enterprise needs monthly credits and jobs at once.');
        return;
      }
    }
    ask({
      title: plan === 'free' ? `Remove the plan of ${team.name}?` : `Give ${team.name} ${humanise(plan)}?`,
      body: plan === 'free' ? 'The team falls back to Free now.' : `Until ${dateTimeLabel(String(body.until))}.`,
      confirmLabel: plan === 'free' ? 'Remove the plan' : 'Set the plan',
      tone: plan === 'free' ? 'danger' : 'primary',
      run: async (reason) => {
        const data = await put(`/teams/${enc(id)}/plan`, { ...body, reason });
        refresh();
        return `The team is on ${humanise(str(data, 'plan') ?? 'free')}.`;
      },
    });
  };

  return (
    <section className="lt-panel lt-admin-detail" aria-label="Team">
      <View load={detail} what="Team">
        {({ team, members, usage }) => (
          <>
            <div className="lt-section-head">
              <h2>{team.name}</h2>
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={onBack}>
                Close
              </button>
            </div>
            <dl className="lt-kv lt-admin-kv">
              <div>
                <dt>Plan</dt>
                <dd>
                  {humanise(team.plan)}
                  {team.subscriptionStatus && ` (${humanise(team.subscriptionStatus)})`}
                </dd>
              </div>
              <div>
                <dt>This period</dt>
                <dd>{micros(team.usageMicros)} provider cost</dd>
              </div>
              <div>
                <dt>ID</dt>
                <dd className="lt-mono">{team.id}</dd>
              </div>
            </dl>

            <div className="lt-form-row">
              <form className="lt-toolbar" onSubmit={(e) => setTeamPlan(e, team)}>
                <div className="lt-field">
                  <label htmlFor={`${ids}-plan`}>Plan</label>
                  <select id={`${ids}-plan`} className="lt-select" value={plan} onChange={(e) => setPlan(e.target.value)}>
                    {PLAN_IDS.map((value) => (
                      <option key={value} value={value}>
                        {humanise(value)}
                      </option>
                    ))}
                  </select>
                </div>
                {plan !== 'free' && (
                  <>
                    <div className="lt-field">
                      <label htmlFor={`${ids}-until`}>Until</label>
                      <input
                        id={`${ids}-until`}
                        className="lt-input"
                        type="date"
                        value={until}
                        onChange={(e) => {
                          setUntil(e.target.value);
                          setPlanBad(null);
                        }}
                      />
                    </div>
                    <div className="lt-field">
                      <label htmlFor={`${ids}-seats`}>Seats</label>
                      <input id={`${ids}-seats`} className="lt-input" type="number" min={1} value={seats} onChange={(e) => setSeats(e.target.value)} />
                    </div>
                    <div className="lt-field">
                      <label htmlFor={`${ids}-credits`}>Credits a month</label>
                      <input id={`${ids}-credits`} className="lt-input" type="number" min={0} step={1} value={credits} onChange={(e) => setCredits(e.target.value)} />
                    </div>
                    <div className="lt-field">
                      <label htmlFor={`${ids}-parallel`}>Jobs at once</label>
                      <input id={`${ids}-parallel`} className="lt-input" type="number" min={1} value={parallel} onChange={(e) => setParallel(e.target.value)} />
                    </div>
                  </>
                )}
                {planBad && <p className="lt-field-msg">{planBad}</p>}
                <button type="submit" className="lt-btn lt-btn-quiet">
                  Set plan
                </button>
              </form>
            </div>

            <h3>Members</h3>
            {members.length === 0 ? (
              <p className="lt-dim">No members.</p>
            ) : (
              <Table label="Members" head={['Email', 'Role']}>
                {members.map((m) => (
                  <tr key={str(m, 'userId') ?? ''}>
                    <td>{str(m, 'email')}</td>
                    <td>{humanise(str(m, 'role') ?? '')}</td>
                  </tr>
                ))}
              </Table>
            )}

            <h3>Usage</h3>
            {usage.length === 0 ? (
              <p className="lt-dim">No entries.</p>
            ) : (
              <Table label="Usage ledger" head={['When', 'Type', 'Lane', 'Model', 'Provider cost', 'Note']}>
                {usage.map((row) => (
                  <tr key={str(row, 'id') ?? ''}>
                    <td>{dateTimeLabel(str(row, 'createdAt'))}</td>
                    <td>{humanise(str(row, 'type') ?? '')}</td>
                    <td>{humanise(str(row, 'lane') ?? '')}</td>
                    <td className="lt-mono">{str(row, 'model') ?? ''}</td>
                    <td className="lt-num">{micros(num(row, 'micros'))}</td>
                    <td>{str(row, 'note') ?? ''}</td>
                  </tr>
                ))}
              </Table>
            )}
          </>
        )}
      </View>
    </section>
  );
}

/* ── Jobs ─────────────────────────────────────────────────────────────── */

const JOB_STATUSES = ['', 'pending', 'running', 'succeeded', 'dead'] as const;

function jobBadge(status: string): string {
  if (status === 'succeeded') return 'lt-badge lt-badge-good';
  if (status === 'dead') return 'lt-badge lt-badge-bad';
  if (status === 'running') return 'lt-badge lt-badge-warn';
  return 'lt-badge';
}

function Jobs({ ask }: { readonly ask: AskFn }) {
  const ids = useId();
  const [status, setStatus] = useState('dead');
  const [kind, setKind] = useState('');
  const [kindDraft, setKindDraft] = useState('');
  const list = useLoad(
    (signal) => get(`/jobs${qs({ status, kind, limit: LIMIT })}`, signal, (d) => rows(d, 'jobs').map(toJob)),
    [status, kind],
  );

  const act = (job: Job, verb: 'retry' | 'cancel') =>
    ask({
      title: verb === 'retry' ? `Retry ${job.kind}?` : `Cancel ${job.kind}?`,
      confirmLabel: verb === 'retry' ? 'Retry' : 'Cancel job',
      tone: verb === 'retry' ? 'primary' : 'danger',
      run: async (reason) => {
        await post(`/jobs/${enc(job.id)}/${verb}`, { reason });
        list.reload();
        return verb === 'retry' ? 'Job queued again.' : 'Job cancelled.';
      },
    });

  return (
    <div className="lt-screen">
      <form
        className="lt-toolbar"
        onSubmit={(event) => {
          event.preventDefault();
          setKind(kindDraft.trim());
        }}
      >
        <div className="lt-field">
          <label htmlFor={`${ids}-status`}>Status</label>
          <select id={`${ids}-status`} className="lt-select" value={status} onChange={(e) => setStatus(e.target.value)}>
            {JOB_STATUSES.map((s) => (
              <option key={s || 'all'} value={s}>
                {s ? humanise(s) : 'Any'}
              </option>
            ))}
          </select>
        </div>
        <div className="lt-field">
          <label htmlFor={`${ids}-kind`}>Kind</label>
          <input id={`${ids}-kind`} className="lt-input" value={kindDraft} onChange={(e) => setKindDraft(e.target.value)} />
        </div>
        <button type="submit" className="lt-btn lt-btn-quiet">
          Filter
        </button>
      </form>
      <View load={list} what="Jobs" empty={(d) => d.length === 0}>
        {(jobs) => (
          <Table label="Jobs" head={['Kind', 'Status', 'Tries', 'Team', 'Run at', 'Last error', '']}>
            {jobs.map((job) => (
              <tr key={job.id}>
                <td className="lt-mono">{job.kind}</td>
                <td>
                  <span className={jobBadge(job.status)}>{humanise(job.status)}</span>
                </td>
                <td className="lt-num">
                  {job.attempts}/{job.maxAttempts}
                </td>
                <td>{short(job.teamId)}</td>
                <td>{dateTimeLabel(job.runAt)}</td>
                <td className="lt-admin-clip" title={job.lastError ?? undefined}>
                  {job.lastError ?? ''}
                </td>
                <td>
                  {job.status === 'dead' && (
                    <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => act(job, 'retry')}>
                      Retry
                    </button>
                  )}
                  {job.status === 'pending' && (
                    <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => act(job, 'cancel')}>
                      Cancel
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </Table>
        )}
      </View>
    </div>
  );
}

/* ── Logs ─────────────────────────────────────────────────────────────── */

function Audit() {
  const ids = useId();
  const [filter, setFilter] = useState({ teamId: '', action: '' });
  const [draft, setDraft] = useState(filter);
  const list = useLoad(
    (signal) => get(`/audit${qs({ ...filter, limit: LIMIT })}`, signal, (d) => rows(d, 'entries')),
    [filter.teamId, filter.action],
  );

  return (
    <div className="lt-screen">
      <form
        className="lt-toolbar"
        onSubmit={(event) => {
          event.preventDefault();
          setFilter({ teamId: draft.teamId.trim(), action: draft.action.trim() });
        }}
      >
        <div className="lt-field">
          <label htmlFor={`${ids}-team`}>Team ID</label>
          <input id={`${ids}-team`} className="lt-input" value={draft.teamId} onChange={(e) => setDraft({ ...draft, teamId: e.target.value })} />
        </div>
        <div className="lt-field">
          <label htmlFor={`${ids}-action`}>Action</label>
          <input id={`${ids}-action`} className="lt-input" value={draft.action} onChange={(e) => setDraft({ ...draft, action: e.target.value })} />
        </div>
        <button type="submit" className="lt-btn lt-btn-quiet">
          Filter
        </button>
      </form>
      <View load={list} what="Audit log" empty={(d) => d.length === 0}>
        {(entries) => (
          <Table label="Team audit log" head={['When', 'Team', 'Action', 'Who', 'Target']}>
            {entries.map((e) => (
              <tr key={str(e, 'id') ?? ''}>
                <td>{dateTimeLabel(str(e, 'createdAt'))}</td>
                <td>{short(str(e, 'teamId'))}</td>
                <td>
                  <span className="lt-badge">{str(e, 'action')}</span>
                </td>
                <td>{str(e, 'actorLabel') ?? humanise(str(e, 'actorType') ?? 'system')}</td>
                <td>
                  {str(e, 'targetType') ?? ''} {short(str(e, 'targetId'))}
                </td>
              </tr>
            ))}
          </Table>
        )}
      </View>
    </div>
  );
}

function Actions() {
  const list = useLoad((signal) => get(`/actions${qs({ limit: LIMIT })}`, signal, (d) => rows(d, 'entries')), []);
  return (
    <View load={list} what="Admin actions" empty={(d) => d.length === 0}>
      {(entries) => (
        <Table label="Admin actions" head={['When', 'Admin', 'Action', 'Target', 'Reason']}>
          {entries.map((e) => (
            <tr key={str(e, 'id') ?? ''}>
              <td>{dateTimeLabel(str(e, 'createdAt'))}</td>
              <td>{str(e, 'actorEmail') ?? '-'}</td>
              <td>
                <span className="lt-badge">{str(e, 'action')}</span>
              </td>
              <td>
                {str(e, 'targetType') ?? ''} {short(str(e, 'targetId'))}
              </td>
              <td>{str(e, 'reason')}</td>
            </tr>
          ))}
        </Table>
      )}
    </View>
  );
}

/* ── Flags ────────────────────────────────────────────────────────────── */

function Flags({ ask }: { readonly ask: AskFn }) {
  const ids = useId();
  const [key, setKey] = useState('');
  const [value, setValue] = useState('');
  const [bad, setBad] = useState<string | null>(null);
  const list = useLoad(
    (signal) =>
      get('/flags', signal, (d) =>
        rows(d, 'flags').map<Flag>((f) => ({
          key: str(f, 'key') ?? '',
          value: field(f, 'value'),
          updatedAt: str(f, 'updatedAt'),
          updatedBy: str(f, 'updatedBy'),
        })),
      ),
    [],
  );

  const save = (event: Submit) => {
    event.preventDefault();
    const name = key.trim();
    if (name === '') {
      setBad('Enter a key.');
      return;
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(value);
    } catch {
      setBad('Value must be JSON, for example true, 5 or "on".');
      return;
    }
    ask({
      title: `Set ${name}?`,
      body: <code className="lt-mono">{JSON.stringify(parsed)}</code>,
      confirmLabel: 'Set flag',
      run: async (reason) => {
        await apiRequest('PUT', `${ADMIN_API}/flags/${enc(name)}`, { body: { value: parsed, reason } });
        list.reload();
        return `${name} saved.`;
      },
    });
  };

  return (
    <div className="lt-screen">
      <form className="lt-toolbar" onSubmit={save}>
        <div className="lt-field">
          <label htmlFor={`${ids}-key`}>Key</label>
          <input id={`${ids}-key`} className="lt-input lt-mono" value={key} onChange={(e) => { setKey(e.target.value); setBad(null); }} />
        </div>
        <div className="lt-field">
          <label htmlFor={`${ids}-value`}>Value (JSON)</label>
          <input id={`${ids}-value`} className="lt-input lt-mono" value={value} onChange={(e) => { setValue(e.target.value); setBad(null); }} />
        </div>
        <button type="submit" className="lt-btn lt-btn-quiet">
          Set
        </button>
        {bad && <p className="lt-field-msg" role="alert">{bad}</p>}
      </form>
      <View load={list} what="Flags" empty={(d) => d.length === 0}>
        {(flags) => (
          <Table label="Flags" head={['Key', 'Value', 'Updated', 'By', '']}>
            {flags.map((flag) => (
              <tr key={flag.key}>
                <td className="lt-mono">{flag.key}</td>
                <td className="lt-mono lt-admin-clip">{JSON.stringify(flag.value)}</td>
                <td>{dateTimeLabel(flag.updatedAt)}</td>
                <td>{flag.updatedBy ?? '-'}</td>
                <td>
                  <button
                    type="button"
                    className="lt-btn lt-btn-quiet lt-btn-sm"
                    onClick={() => {
                      setKey(flag.key);
                      setValue(JSON.stringify(flag.value));
                      setBad(null);
                    }}
                  >
                    Edit
                  </button>
                </td>
              </tr>
            ))}
          </Table>
        )}
      </View>
    </div>
  );
}

/* ── Screen ───────────────────────────────────────────────────────────── */

const TABS = [
  ['overview', 'Overview'],
  ['users', 'Users'],
  ['teams', 'Teams'],
  ['jobs', 'Jobs'],
  ['audit', 'Audit log'],
  ['actions', 'Admin actions'],
  ['flags', 'Flags'],
] as const;

type Tab = (typeof TABS)[number][0];

export default function Admin() {
  const [tab, setTab] = useState<Tab>('overview');
  const [ask, setAsk] = useState<Ask | null>(null);
  const [askId, setAskId] = useState(0);
  const [flash, setFlash] = useState<string | null>(null);
  const overview = useLoad((signal) => get('/overview', signal, (d) => d), []);

  const open = useCallback<AskFn>((next) => {
    setFlash(null);
    setAskId((n) => n + 1);
    setAsk(next);
  }, []);
  const close = useCallback(() => setAsk(null), []);

  if (denied(overview.error)) {
    return (
      <BlobState mood="sad" title="Not available">
        This page is for platform admins.
      </BlobState>
    );
  }
  if (overview.data === null) {
    return <View load={overview} what="Admin">{() => null}</View>;
  }

  return (
    <div className="lt-screen">
      <div className="lt-admin-tabs" role="tablist" aria-label="Admin sections">
        {TABS.map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={tab === id}
            className={`lt-btn lt-btn-sm ${tab === id ? 'lt-btn-primary' : 'lt-btn-quiet'}`}
            onClick={() => {
              setTab(id);
              if (id === 'overview') overview.reload();
            }}
          >
            {label}
          </button>
        ))}
      </div>

      {flash && (
        <div className="lt-note lt-admin-flash" role="status">
          <Blob mood="happy" size={48} />
          <p>{flash}</p>
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => setFlash(null)}>
            Dismiss
          </button>
        </div>
      )}

      <div role="tabpanel">
        {tab === 'overview' && <Overview data={overview.data} />}
        {tab === 'users' && <Users ask={open} />}
        {tab === 'teams' && <Teams ask={open} />}
        {tab === 'jobs' && <Jobs ask={open} />}
        {tab === 'audit' && <Audit />}
        {tab === 'actions' && <Actions />}
        {tab === 'flags' && <Flags ask={open} />}
      </div>

      <ReasonDialog
        key={askId}
        ask={ask}
        onClose={close}
        onDone={(message) => {
          setAsk(null);
          setFlash(message);
        }}
      />
    </div>
  );
}
