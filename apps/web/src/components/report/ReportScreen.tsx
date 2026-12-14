/**
 * The page a person with no account opens from a shared performance report (`/report/{token}`).
 *
 * The site is static, so `/report/*` is rewritten (200) onto one prerendered `/report` page and the
 * token is read from `location.pathname` after mount. The API sends a workspace name, the link
 * label, a fixed period, totals, a per-network split and top posts, and no ids. `followers` is
 * always zero and is not shown. Every link failure is the same `NotFound` by design, so no reason
 * is named; network errors and a missing token are reported separately.
 */
import { useEffect, useState } from 'react';
import { ApiError, SESSION_API, apiRequest, field } from '../../lib/api';
import { browserTimeZone, count, formatStamp } from '../../lib/posts';
import { socialPlatformName } from '../../data/platforms';
import { list, num, str } from '../app/parse';
import { Loading } from '../app/ScreenState';
import { applyBranding, readBranding } from '../../lib/branding';
import type { PublicBranding } from '../../lib/branding';
import { BrandHeader, PoweredBy } from '../review/Branding';

// ─────────────────────────────── what the API sends ───────────────────────────────

/** The five counters every platform in this schema reports, in the site's fixed reading order. */
interface Metrics {
  readonly views: number;
  readonly likes: number;
  readonly comments: number;
  readonly shares: number;
  readonly saves: number;
}

/** The totals, which carry one counter the per-platform rows do not. */
interface Totals extends Metrics {
  /** Clicks on the attribution link a post carried, where it carried one. */
  readonly clicks: number;
}

interface PlatformRow extends Metrics {
  readonly platform: string;
}

interface TopPost extends Metrics {
  readonly platform: string;
  readonly publishedAt: string | null;
  readonly caption: string | null;
}

interface Report {
  /** The brand's own name. The one piece of identity the API will give this page. */
  readonly workspace: string | null;
  /** Who the link was minted for. It names the RECIPIENT, never the sender. */
  readonly sharedWith: string | null;
  /*
    `window` is not read: `periodStart`/`periodEnd` already give the recipient the period.
  */
  readonly periodStart: string | null;
  readonly periodEnd: string | null;
  readonly expiresAt: string | null;
  readonly totals: Totals;
  readonly byPlatform: readonly PlatformRow[];
  readonly topPosts: readonly TopPost[];
  readonly branding: PublicBranding;
}

function metrics(source: unknown): Metrics {
  return {
    views: num(source, 'views'),
    likes: num(source, 'likes'),
    comments: num(source, 'comments'),
    shares: num(source, 'shares'),
    saves: num(source, 'saves'),
  };
}

function parseReport(data: unknown): Report {
  // Through `field` rather than an index, for the reason `parse.ts` opens with: a cast to an
  // interface is a promise the compiler cannot keep, and a renamed member has to render as a
  // zero rather than as a crash in front of somebody who cannot report it to anyone.
  const totals = field(data, 'totals');

  return {
    workspace: str(data, 'workspace'),
    sharedWith: str(data, 'sharedWith'),
    periodStart: str(data, 'periodStart'),
    periodEnd: str(data, 'periodEnd'),
    expiresAt: str(data, 'expiresAt'),
    totals: { ...metrics(totals), clicks: num(totals, 'clicks') },
    byPlatform: list(data, 'byPlatform').map((row) => ({
      platform: str(row, 'platform') ?? '',
      ...metrics(row),
    })),
    topPosts: list(data, 'topPosts').map((row) => ({
      platform: str(row, 'platform') ?? '',
      publishedAt: str(row, 'publishedAt'),
      caption: str(row, 'caption'),
      ...metrics(row),
    })),
    branding: readBranding(data),
  };
}

// ─────────────────────────────── failures, in this reader's words ───────────────────────────────

/**
 * The sentence for a failure, written for somebody with no account (not `apiErrorMessage`, whose
 * operator copy is false here). No 401/403 is possible; a 429 gets its own words.
 */
function readerErrorMessage(error: unknown): string {
  if (!(error instanceof ApiError)) {
    return 'Something failed in this browser before the request was sent. Reload the page and open your link again.';
  }
  switch (error.type) {
    case 'network_error':
      return 'The request never reached Looptake. Check the connection on this device and try again.';
    case 'rate_limited':
      return error.retryAfterSeconds !== null
        ? `Looptake is turning requests away for a moment. Try again in ${count(error.retryAfterSeconds)} seconds.`
        : 'Looptake is turning requests away for a moment. Wait a little and try again.';
    default:
      return 'Looptake failed on its side. Nothing about your link has changed, and trying again is safe.';
  }
}

// ─────────────────────────────── the address bar ───────────────────────────────

/**
 * The token from the path, or null. Exactly one segment after `/report`, passed to the API
 * undecoded. `/report`, `/report/` and `/report.html` give null.
 */
export function tokenFromPath(pathname: string): string | null {
  const match = /^\/report\/([^/]+)$/.exec(pathname.replace(/\/+$/, ''));
  return match === null ? null : match[1];
}

// ─────────────────────────────── screen state ───────────────────────────────

type Screen =
  | { readonly kind: 'reading' }
  /** The address has no token in it. A fact about the URL, not about the server. */
  | { readonly kind: 'no-token' }
  /** The API answered not-found, which is every refusal it has and names none of them. */
  | { readonly kind: 'closed' }
  /** The request did not complete. Not an answer about the link. */
  | { readonly kind: 'unreachable'; readonly error: unknown }
  | { readonly kind: 'open'; readonly report: Report };

/** The tiles, in the order the dashboard uses, minus the follower count the API cannot measure. */
const TILES: readonly { readonly key: keyof Totals; readonly label: string }[] = [
  { key: 'views', label: 'Views' },
  { key: 'likes', label: 'Likes' },
  { key: 'comments', label: 'Comments' },
  { key: 'shares', label: 'Shares' },
  { key: 'saves', label: 'Saves' },
  { key: 'clicks', label: 'Link clicks' },
];

/** The five counters a per-platform row and a post row both carry. */
const COLUMNS: readonly { readonly key: keyof Metrics; readonly label: string }[] = [
  { key: 'views', label: 'Views' },
  { key: 'likes', label: 'Likes' },
  { key: 'comments', label: 'Comments' },
  { key: 'shares', label: 'Shares' },
  { key: 'saves', label: 'Saves' },
];

// ─────────────────────────────── the screen ───────────────────────────────

export default function ReportScreen() {
  const [screen, setScreen] = useState<Screen>({ kind: 'reading' });

  /*
    The reader's timezone, read after mount to avoid a hydration mismatch.
  */
  const [localZone, setLocalZone] = useState<string | null>(null);
  useEffect(() => setLocalZone(browserTimeZone()), []);
  const zone = localZone ?? 'UTC';

  useEffect(() => {
    const token = tokenFromPath(window.location.pathname);
    if (token === null) {
      setScreen({ kind: 'no-token' });
      return;
    }

    const controller = new AbortController();
    void (async () => {
      try {
        const data = await apiRequest<unknown>('GET', `${SESSION_API}/report/${token}`, {
          signal: controller.signal,
        });
        const report = parseReport(data);
        applyBranding(report.branding);
        setScreen({ kind: 'open', report });
      } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        // `not_found` is every refusal this endpoint has and it names none of them. Anything else
        // is a failure to get an answer at all, which is a different sentence.
        if (error instanceof ApiError && error.type === 'not_found') {
          setScreen({ kind: 'closed' });
          return;
        }
        setScreen({ kind: 'unreachable', error });
      }
    })();

    return () => controller.abort();
  }, []);

  if (screen.kind === 'reading') {
    return <Loading label="Opening the report" rows={4} />;
  }

  if (screen.kind === 'no-token') {
    return (
      <div className="lt-error">
        <p className="lt-error-title">This address has no report in it</p>
        <p>
          A shared report link ends in a long code, and this one does not. Open the full address
          exactly as it was sent to you, without trimming anything off the end.
        </p>
      </div>
    );
  }

  if (screen.kind === 'closed') {
    return (
      <div className="lt-error">
        <p className="lt-error-title">This link is not working</p>
        <p>
          It may have been withdrawn by whoever sent it, or it may have run out: these links are
          made to last a short time and stop on their own. Looptake will not say which, for anybody,
          so there is nothing further this page can tell you. Ask the person who sent it for a
          fresh link.
        </p>
      </div>
    );
  }

  if (screen.kind === 'unreachable') {
    return (
      <div className="lt-error" role="alert">
        <p className="lt-error-title">The report could not be loaded</p>
        <p>{readerErrorMessage(screen.error)}</p>
      </div>
    );
  }

  const { report } = screen;
  const from = formatStamp(report.periodStart, zone);
  const to = formatStamp(report.periodEnd, zone);
  const expires = formatStamp(report.expiresAt, zone);
  const brand = report.workspace ?? 'this brand';

  return (
    <div className="lt-rp">
      <BrandHeader branding={report.branding} />
      <header className="lt-rp-head">
        {report.sharedWith !== null && (
          <p className="lt-rp-for">Shared with {report.sharedWith}</p>
        )}
        <h2>How {brand} performed</h2>
        <p>
          {from !== null && to !== null
            ? `Every published post between ${from} and ${to}, counted the last time Looptake read them.`
            : 'Every published post in the period this link covers, counted the last time Looptake read them.'}
        </p>
        {expires !== null && (
          <p className="lt-faint">
            The period is fixed and does not move. This link stops working on {expires}.
          </p>
        )}
      </header>

      <section aria-labelledby="lt-rp-totals">
        <h3 id="lt-rp-totals" className="lt-label">
          Totals for the period
        </h3>
        <div className="lt-stats">
          {TILES.map((tile) => (
            <div className="lt-stat" key={tile.key}>
              <p className="lt-stat-label">{tile.label}</p>
              <p className="lt-stat-value">{count(report.totals[tile.key])}</p>
            </div>
          ))}
        </div>
      </section>

      {report.byPlatform.length > 0 && (
        <section aria-labelledby="lt-rp-platforms">
          <h3 id="lt-rp-platforms" className="lt-label">
            By network
          </h3>
          <div className="lt-table-wrap">
            <table className="lt-table">
              <thead>
                <tr>
                  <th scope="col">Network</th>
                  {COLUMNS.map((column) => (
                    <th scope="col" key={column.key}>
                      {column.label}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {report.byPlatform.map((row) => (
                  <tr key={row.platform}>
                    <th scope="row">{socialPlatformName(row.platform)}</th>
                    {COLUMNS.map((column) => (
                      <td className="lt-num" key={column.key}>
                        {count(row[column.key])}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}

      <section aria-labelledby="lt-rp-posts">
        <h3 id="lt-rp-posts" className="lt-label">
          Most watched posts
        </h3>
        {report.topPosts.length === 0 ? (
          <p>
            Nothing published in this period, or no counts have been read for it yet. The totals
            above are the whole answer for now.
          </p>
        ) : (
          <div className="lt-table-wrap">
            <table className="lt-table">
              <thead>
                <tr>
                  <th scope="col">Post</th>
                  {COLUMNS.map((column) => (
                    <th scope="col" key={column.key}>
                      {column.label}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {report.topPosts.map((post, index) => {
                  const published = formatStamp(post.publishedAt, zone);
                  return (
                    <tr key={`${post.platform}-${index}`}>
                      <th scope="row" className="lt-rp-post">
                        {/* The caption as published; rows come only from published targets. */}
                        <span className="lt-cell-strong">{post.caption ?? 'Untitled post'}</span>
                        <span className="lt-cell-sub">
                          {socialPlatformName(post.platform)}
                          {published !== null && ` · ${published}`}
                        </span>
                      </th>
                      {COLUMNS.map((column) => (
                        <td className="lt-num" key={column.key}>
                          {count(post[column.key])}
                        </td>
                      ))}
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <PoweredBy branding={report.branding} />
    </div>
  );
}
