/**
 * The trend library, from `GET /api/v1/trends`: formats, topics, sounds and hashtags that the
 * worker reads every day. Each row opens the Lab with a Brief request about it.
 */
import { useState } from 'react';
import { API_V1, apiRequest } from '../../lib/api';
import { TREND_KINDS, TREND_PLATFORMS, labLinkFor, type Trend, type TrendKind, type TrendPlatform } from '../../lib/trends';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { rows, str } from './parse';
import { agoLabel, qs } from './format';

/** One page. The library holds about a hundred rows a day per platform. */
const LIMIT = 50;

function toTrend(item: unknown): Trend | null {
  const id = str(item, 'id');
  const title = str(item, 'title');
  const kind = str(item, 'kind') as TrendKind | null;
  const platform = str(item, 'platform') as TrendPlatform | null;
  if (!id || !title || !kind || !platform) return null;
  return { id, title, kind, platform, metric: str(item, 'metric') ?? '', observedAt: str(item, 'observedAt') };
}

export default function Trends() {
  const [platform, setPlatform] = useState<TrendPlatform>('tiktok');
  const [kind, setKind] = useState<TrendKind>('format');

  const library = useLoad<readonly Trend[]>(
    (signal) =>
      apiRequest<unknown>('GET', `${API_V1}/trends${qs({ platform, kind, limit: LIMIT })}`, { signal }).then(
        (data) => rows(data).map(toTrend).filter((trend): trend is Trend => trend !== null),
      ),
    [platform, kind],
  );
  const trends = library.data ?? [];
  const about = TREND_KINDS.find((entry) => entry.id === kind);

  return (
    <div className="lt-screen">
      <section aria-labelledby="lt-trends">
        <div className="lt-section-head">
          <h2 id="lt-trends">{about?.label ?? 'Trends'}</h2>
          <div className="lt-trends-filters">
            <div className="lt-field">
              <label htmlFor="lt-trends-platform">Platform</label>
              <select
                id="lt-trends-platform"
                className="lt-select"
                value={platform}
                onChange={(event) => setPlatform(event.target.value as TrendPlatform)}
              >
                {TREND_PLATFORMS.map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="lt-field">
              <label htmlFor="lt-trends-kind">Show</label>
              <select
                id="lt-trends-kind"
                className="lt-select"
                value={kind}
                onChange={(event) => setKind(event.target.value as TrendKind)}
              >
                {TREND_KINDS.map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.label}
                  </option>
                ))}
              </select>
            </div>
          </div>
        </div>
        {about && <p className="lt-trend-meta">{about.summary}. Updated every day.</p>}

        {library.error != null && library.data === null ? (
          <Failed error={library.error} onRetry={library.reload} title="The trends could not be read." />
        ) : library.data === null ? (
          <Loading label="Reading the trends" rows={6} height="3rem" />
        ) : trends.length === 0 ? (
          <Empty title="Nothing here yet">
            The library fills once a day. Try another platform or kind, or come back tomorrow.
          </Empty>
        ) : (
          <ol className={library.pending ? 'lt-trend-list lt-refreshing' : 'lt-trend-list'}>
            {trends.map((trend, index) => (
              <li key={trend.id} className="lt-trend">
                <span className="lt-trend-rank" aria-hidden="true">
                  {index + 1}
                </span>
                <div className="lt-trend-body">
                  <p className="lt-trend-title">{trend.title}</p>
                  <p className="lt-trend-meta">
                    {trend.metric}
                    {trend.observedAt ? ` · seen ${agoLabel(trend.observedAt)}` : ''}
                  </p>
                </div>
                <a className="lt-btn lt-btn-quiet" href={labLinkFor(trend)}>
                  Make one<span className="lt-sr-only"> with {trend.title}</span>
                </a>
              </li>
            ))}
          </ol>
        )}
      </section>
    </div>
  );
}
