/**
 * What the queue is doing on this team's behalf, from `GET /api/session/jobs`.
 *
 * Shows running and failed work (a failed render uses nothing). Unknown job kinds are
 * humanised from their dotted name, not hidden. Re-reads every ten seconds while any row is
 * waiting or running, and stops when none is.
 */
import { useEffect, useMemo, useState } from 'react';
import { SESSION_API, apiRequest, field } from '../../lib/api';
import { badgeClass, type Tone } from '../../lib/posts';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { rows, str, num } from './parse';
import { dateTimeLabel, qs } from './format';

/** How many rows to ask for. A screen, not an export. Matches the endpoint's own default. */
const LIMIT = 50;

/** How often to re-read while something is still moving. */
const POLL_MS = 10_000;

/**
 * The four `job_queue.status` values, in filter order, with their labels. `dead` is shown as
 * **Failed**.
 */
const STATUSES: readonly { readonly id: string; readonly label: string }[] = [
  { id: '', label: 'Everything' },
  { id: 'pending', label: 'Waiting' },
  { id: 'running', label: 'Running' },
  { id: 'succeeded', label: 'Finished' },
  { id: 'dead', label: 'Failed' },
];

/**
 * What each kind of work is, in a customer's words. Not generated, so adding a job kind needs no
 * website change; unknown kinds use the fallback below.
 */
const WORK: Readonly<Record<string, string>> = {
  'content.render': 'Rendering a video',
  'studio.render': 'Rendering a studio format',
  'post.publish': 'Publishing a post',
  'media.ingest': 'Fetching your media',
  'brand.analyze': 'Reading your website',
  'brand.refresh': 'Re-reading your website',
  'automation.generate': 'Planning an automation',
  'automation.launch': 'Scheduling an automation',
  'influencer.preview': 'Rendering a presenter preview',
  'influencer.video': 'Rendering a talking-head video',
  'asset.probe': 'Measuring an upload',
  'webhook.deliver': 'Delivering a webhook',
  'analytics.poll': 'Collecting your analytics',
  'account.refresh': 'Refreshing a platform connection',
  'usage.period': 'Starting a new usage month',
  'usage.release': 'Releasing what a job held',
  'plan.ending': 'Reminder that the plan ends',
  'post.reconcile': 'Re-checking unfinished work',
};

interface Job {
  readonly id: string;
  readonly kind: string;
  readonly status: string;
  readonly attempts: number;
  readonly maxAttempts: number;
  readonly createdAt: string | null;
  readonly finishedAt: string | null;
  readonly lastError: string | null;
  readonly refs: readonly (readonly [string, string])[];
}

function toJob(item: unknown): Job | null {
  const id = str(item, 'id');
  if (id === null) return null;
  const refs = field(item, 'refs');
  return {
    id,
    kind: str(item, 'kind') ?? '',
    status: str(item, 'status') ?? 'pending',
    attempts: num(item, 'attempts'),
    maxAttempts: num(item, 'maxAttempts'),
    createdAt: str(item, 'createdAt'),
    finishedAt: str(item, 'finishedAt'),
    lastError: str(item, 'lastError'),
    refs:
      refs !== null && typeof refs === 'object'
        ? Object.entries(refs as Record<string, unknown>).flatMap(([name, value]) =>
            typeof value === 'string' ? [[name, value] as const] : [],
          )
        : [],
  };
}

function toJobs(data: unknown): readonly Job[] {
  const out: Job[] = [];
  for (const item of rows(data, 'jobs')) {
    const job = toJob(item);
    if (job !== null) out.push(job);
  }
  return out;
}

/**
 * The label for an unknown kind: `content.render` becomes "Content render".
 */
function workLabel(kind: string): string {
  const known = WORK[kind];
  if (known !== undefined) return known;
  const words = kind.replace(/[._-]+/g, ' ').trim();
  if (words === '') return 'Background work';
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function statusLabel(status: string): string {
  return STATUSES.find((option) => option.id === status)?.label ?? status;
}

/**
 * What the last column says when there is no error: a word per state, not a dash.
 */
function restLabel(status: string): string {
  if (status === 'succeeded') return 'Finished without an error';
  if (status === 'running') return 'Running now';
  return 'Waiting its turn';
}

function statusTone(status: string): Tone {
  if (status === 'dead') return 'bad';
  if (status === 'succeeded') return 'good';
  if (status === 'running') return 'live';
  return 'quiet';
}

export default function Jobs() {
  const [status, setStatus] = useState('');

  const queue = useLoad<readonly Job[]>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/jobs${qs({ status, limit: LIMIT })}`, {
        signal,
      }).then(toJobs),
    [status],
  );

  const jobs = queue.data ?? [];
  const moving = useMemo(
    () => jobs.some((job) => job.status === 'pending' || job.status === 'running'),
    [jobs],
  );

  const { reload } = queue;
  useEffect(() => {
    if (!moving) return undefined;
    const timer = setInterval(reload, POLL_MS);
    return () => clearInterval(timer);
  }, [moving, reload]);

  return (
    <div className="lt-screen">
      <section aria-labelledby="lt-jobs">
        <div className="lt-section-head">
          <h2 id="lt-jobs">Background work</h2>
          <div className="lt-field lt-ledger-filter">
            <label htmlFor="lt-jobs-status">Show</label>
            <select
              id="lt-jobs-status"
              className="lt-select"
              value={status}
              onChange={(event) => setStatus(event.target.value)}
            >
              {STATUSES.map((option) => (
                <option key={option.id || 'all'} value={option.id}>
                  {option.label}
                </option>
              ))}
            </select>
          </div>
        </div>

        {queue.error != null && queue.data === null ? (
          <Failed
            error={queue.error}
            onRetry={queue.reload}
            title="The queue could not be read."
          />
        ) : queue.data === null ? (
          <Loading label="Reading the queue" rows={5} height="2.75rem" />
        ) : jobs.length === 0 ? (
          <Empty title={status === '' ? 'Nothing queued' : 'Nothing in that state'}>
            {status === ''
              ? 'Renders, publishes, brand crawls and analytics runs all pass through here. This fills the first time you ask for one.'
              : 'Switch the filter back to everything to see the whole queue.'}
          </Empty>
        ) : (
          <div className={queue.pending ? 'lt-refreshing' : undefined}>
            <div className="lt-table-wrap" tabIndex={0} role="region" aria-label="Background work">
              <table className="lt-table">
                <thead>
                  <tr>
                    <th scope="col">Queued</th>
                    <th scope="col">Work</th>
                    <th scope="col">State</th>
                    <th scope="col">What happened</th>
                  </tr>
                </thead>
                <tbody>
                  {jobs.map((job) => (
                    <tr key={job.id}>
                      <td>
                        {dateTimeLabel(job.createdAt)}
                        {job.finishedAt !== null && (
                          <span className="lt-cell-sub">
                            finished {dateTimeLabel(job.finishedAt)}
                          </span>
                        )}
                      </td>
                      <td>
                        {workLabel(job.kind)}
                        {job.refs.map(([name, value]) => (
                          <span key={name} className="lt-cell-sub lt-mono">
                            {value}
                          </span>
                        ))}
                      </td>
                      <td>
                        <span className={badgeClass(statusTone(job.status))}>
                          {statusLabel(job.status)}
                        </span>
                        {job.attempts > 1 && (
                          <span className="lt-cell-sub">
                            attempt <span className="lt-num">{job.attempts}</span> of{' '}
                            <span className="lt-num">{job.maxAttempts}</span>
                          </span>
                        )}
                      </td>
                      <td>
                        {job.lastError !== null ? (
                          <span className="lt-job-error">{job.lastError}</span>
                        ) : (
                          <span className="lt-dim">{restLabel(job.status)}</span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {/* Says that failed work was not made and used nothing. */}
            <p className="lt-dim lt-jobs-note">
              Work that fails every attempt stops and releases what it held, so it uses nothing of
              the month. See <a href="/app/settings/billing">Plan and billing</a>.
            </p>
          </div>
        )}
      </section>
    </div>
  );
}
