/**
 * `--wait`: turn a 202 into a finished job. Polling backs off, gives up at a deadline (exit
 * TIMEOUT), and refuses up front to wait for a post scheduled past the deadline.
 */
import { timeoutError } from './exit.mjs';

/**
 * Terminal for a post: posted, partial, failed, cancelled. A `renderStatus` of `failed` also ends
 * the wait, since the post will never publish.
 */
export const TERMINAL_POST_STATUSES = Object.freeze(['posted', 'partial', 'failed', 'cancelled']);
export const FAILED_POST_STATUSES = Object.freeze(['failed', 'cancelled']);

export const TERMINAL_RENDER_STATUSES = Object.freeze(['ready', 'failed']);
export const TERMINAL_VIDEO_STATUSES = Object.freeze(['ready', 'failed']);

/**
 * The one status an automation is working in. `generate` says to poll until the status leaves
 * `generating`, so anything else is terminal.
 */
export const AUTOMATION_WORKING_STATUS = 'generating';

/**
 * Where a finished generation may land: `review` (after `generate`) or `launched` (after
 * `extend`). Anything else (`cancelled`, or back to `draft` with nothing generated) is a failure
 * exit.
 */
export const GENERATED_AUTOMATION_STATUSES = Object.freeze(['review', 'launched']);

/**
 * True once the status is present and not `generating`. A missing status is not terminal: the 202
 * body may be thinner than the resource.
 */
export const automationSettled = (data) =>
  typeof data?.status === 'string' && data.status !== AUTOMATION_WORKING_STATUS;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * The waiters, keyed by resource shape. `poll` builds the follow-up request itself rather than
 * using the absolute `statusUrl`, so a custom `LOOPTAKE_API_BASE` is respected.
 */
export const WAITERS = Object.freeze({
  post: {
    id: 'post',
    noun: 'post',
    endpoint: 'get-post',
    poll: (data) => ({ method: 'GET', path: `/posts/${data.id}` }),
    terminal: (data) => TERMINAL_POST_STATUSES.includes(data.status) || data.renderStatus === 'failed',
    failed: (data) => FAILED_POST_STATUSES.includes(data.status) || data.renderStatus === 'failed',
    progress: (data) => `status ${data.status}${data.renderStatus ? `, render ${data.renderStatus}` : ''}`,
    scheduledAt: (data) => data.scheduledTime ?? null,
  },
  content: {
    id: 'content',
    noun: 'render',
    endpoint: 'get-content',
    poll: (data) => ({ method: 'GET', path: `/content/${data.contentId ?? data.id}` }),
    terminal: (data) => TERMINAL_RENDER_STATUSES.includes(data.renderStatus),
    failed: (data) => data.renderStatus === 'failed',
    progress: (data) => `render ${data.renderStatus}`,
  },
  video: {
    id: 'video',
    noun: 'video',
    endpoint: 'get-video',
    poll: (data) => ({ method: 'GET', path: `/videos/${data.id}` }),
    terminal: (data) => TERMINAL_VIDEO_STATUSES.includes(data.status),
    failed: (data) => data.status === 'failed',
    progress: (data) => `status ${data.status}`,
  },
  /** A batch from `looptake bulk`. */
  bulk: {
    id: 'bulk',
    noun: 'batch',
    endpoint: 'get-videos-bulk',
    poll: (data) => ({ method: 'GET', path: `/videos/bulk/${data.batchId}` }),
    terminal: (data) => data.done === true,
    failed: (data) => data.total > 0 && data.failed === data.total,
    progress: (data) => `${data.ready ?? 0}/${data.total ?? 0} ready, ${data.progress ?? 0}%`,
  },
  /** A prompt-first video from `looptake create`. */
  creation: {
    id: 'creation',
    noun: 'video',
    endpoint: 'get-video',
    poll: (data) => ({ method: 'GET', path: `/videos/${data.id}` }),
    terminal: (data) => TERMINAL_VIDEO_STATUSES.includes(data.status),
    failed: (data) => data.status === 'failed',
    progress: (data) => `${data.stage ?? data.status} ${data.progress ?? 0}%`,
  },
  /**
   * Watching a running automation (`automations get <id> --wait`): only `cancelled` fails.
   */
  automation: {
    id: 'automation',
    noun: 'automation',
    endpoint: 'get-automation',
    poll: (data) => ({ method: 'GET', path: `/automations/${data.id}` }),
    terminal: automationSettled,
    failed: (data) => data.status === 'cancelled',
    progress: (data) => `status ${data.status}`,
  },
  /**
   * Waiting on a generation this command started (`automations generate`, `extend`): any landing
   * that is not a generated run fails.
   */
  automationGenerate: {
    id: 'automationGenerate',
    noun: 'automation',
    endpoint: 'get-automation',
    poll: (data) => ({ method: 'GET', path: `/automations/${data.id}` }),
    terminal: automationSettled,
    failed: (data) => !GENERATED_AUTOMATION_STATUSES.includes(data.status),
    progress: (data) => `status ${data.status}`,
  },
  /** A run in the Lab (`lab run`, `lab get`). */
  labRun: {
    id: 'labRun',
    noun: 'run',
    endpoint: 'get-lab-run',
    poll: (data) => ({ method: 'GET', path: `/lab/runs/${data.id}` }),
    terminal: (data) => typeof data?.status === 'string' && !['queued', 'running'].includes(data.status),
    failed: (data) => data.status === 'failed',
    progress: (data) => `status ${data.status}`,
  },
  /** A production works while it is `running`. `approval` ends the wait: a person has to look. */
  production: {
    id: 'production',
    noun: 'production',
    endpoint: 'get-production',
    poll: (data) => ({ method: 'GET', path: `/productions/${data.id}` }),
    terminal: (data) => typeof data?.status === 'string' && data.status !== 'running',
    failed: (data) => data.status === 'failed',
    progress: (data) => {
      const stage = data.stages?.find((s) => ['queued', 'running'].includes(s.status))?.stage;
      return `status ${data.status}${stage ? `, stage ${stage}` : ''}`;
    },
  },
  brand: {
    id: 'brand',
    noun: 'brand analysis',
    endpoint: 'get-workspace',
    poll: (data) => ({ method: 'GET', path: `/workspaces/${data.workspaceId ?? data.id}` }),
    // There is no status field to read, so the finish line is the timestamp moving past the
    // moment the analysis was requested.
    terminal: (data, context) => {
      const refreshed = data.brandContext?.refreshedAt;
      if (!refreshed) return false;
      return Date.parse(refreshed) > context.startedAt;
    },
    failed: () => false,
    progress: (data) => `brand context refreshed ${data.brandContext?.refreshedAt ?? 'never'}`,
  },
});

/** Caps the growth so a long render is polled every 15s rather than every 4 minutes. */
export const MAX_POLL_INTERVAL_MS = 15_000;
const BACKOFF_FACTOR = 1.6;

export function nextDelay(previous) {
  return Math.min(Math.round(previous * BACKOFF_FACTOR), MAX_POLL_INTERVAL_MS);
}

/**
 * Would waiting for this resource block past the deadline anyway?
 *
 * Returns a reason string when the wait should be refused, or null when polling makes sense.
 * The check runs before the first poll so nothing is spent finding out.
 */
export function refusalReason(waiter, data, { deadline, now = Date.now() }) {
  const scheduled = waiter.scheduledAt?.(data);
  if (!scheduled) return null;
  const at = Date.parse(scheduled);
  if (Number.isNaN(at) || at <= now) return null;
  if (at <= deadline) return null;
  const hours = Math.round((at - now) / 36e5);
  const when = hours >= 48 ? `${Math.round(hours / 24)} days` : `${hours} hours`;
  return `scheduled ${when} from now (${scheduled}), which is past the --timeout budget`;
}

/**
 * Poll until terminal, or throw a timeout error.
 *
 * @param {object} args
 * @param {(request: object) => Promise<object>} args.request  Performs one poll, returns the envelope.
 * @param {object} args.pollRequest
 * @param {(data: object, context: object) => boolean} args.terminal
 * @param {number} args.deadline        Epoch ms.
 * @param {number} args.intervalMs      First delay; backs off from there.
 * @param {(info: object) => void} [args.onTick]
 * @param {object} [args.context]
 */
export async function pollUntilTerminal({ request, pollRequest, terminal, deadline, intervalMs, onTick = () => {}, context = {} }) {
  let delay = Math.max(intervalMs, 50);
  let polls = 0;
  let last = null;

  for (;;) {
    const remaining = deadline - Date.now();
    if (remaining <= 0) {
      throw timeoutError(
        `gave up waiting after ${polls} poll${polls === 1 ? '' : 's'}`,
        last ? 'The job is still running. Re-run the read command to check on it.' : undefined,
      );
    }

    await sleep(Math.min(delay, remaining));
    polls += 1;

    const envelope = await request(pollRequest);
    last = envelope;
    const done = terminal(envelope.data ?? {}, context);
    onTick({ polls, envelope, done, delay });
    if (done) return envelope;

    delay = nextDelay(delay);
  }
}
