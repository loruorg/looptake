/**
 * Apps: one-click apps, effects and camera moves. `?id=<app or effect>` opens the runner; the
 * grid lists what this instance can run (the server leaves out presets no model here serves),
 * with a trending row, categories and search. A camera move opens Create with the move chosen.
 */
import { useEffect, useMemo, useState } from 'react';
import { CAMERA_MOVES } from '../../../data/cameraMoves';
import type { AppView } from '../../../lib/apps';
import { listApps, listEffects, searchApps } from '../../../lib/apps';
import { Empty, Failed, Loading } from '../ScreenState';
import { useLoad } from '../useLoad';
import AppRunner from './AppRunner';
import PresetCard from './PresetCard';
import { useCostUnit } from '../../../lib/cost';

const CATEGORIES = [
  { id: 'all', label: 'All' },
  { id: 'characters', label: 'Characters' },
  { id: 'ads', label: 'Ads' },
  { id: 'photo', label: 'Photo' },
  { id: 'video', label: 'Video' },
  { id: 'voice', label: 'Voice' },
  { id: 'fun', label: 'Fun' },
  { id: 'effects', label: 'Effects' },
  { id: 'camera', label: 'Camera moves' },
] as const;

type Category = (typeof CATEGORIES)[number]['id'];

const appHref = (id: string) => `/app/apps?id=${encodeURIComponent(id)}`;
const moveHref = (id: string) => `/app/lab?mode=video&move=${encodeURIComponent(id)}`;

function Grid({ views }: { readonly views: readonly AppView[] }) {
  return (
    <ul className="lt-preset-grid">
      {views.map((view) => (
        <li key={view.id}>
          <PresetCard
            href={appHref(view.id)}
            name={view.name}
            summary={view.summary}
            media={view.preview}
            label={view.kind === 'effect' ? 'Effect' : undefined}
          />
        </li>
      ))}
    </ul>
  );
}

function Moves({ words }: { readonly words: string }) {
  const terms = words.toLowerCase().split(/\s+/).filter((term) => term !== '');
  const moves = CAMERA_MOVES.filter((move) =>
    terms.every((term) => `${move.name} ${move.summary} ${move.group}`.toLowerCase().includes(term)),
  ).toSorted((a, b) => Number(b.trending === true) - Number(a.trending === true));
  if (moves.length === 0) return <Empty title="No camera move matches">Try fewer words.</Empty>;
  return (
    <ul className="lt-preset-grid">
      {moves.map((move) => (
        <li key={move.id}>
          <PresetCard href={moveHref(move.id)} name={move.name} summary={move.summary} media={move.preview ?? null} label="Camera" />
        </li>
      ))}
    </ul>
  );
}

function Directory() {
  const [category, setCategory] = useState<Category>('all');
  const [words, setWords] = useState('');
  const loaded = useLoad((signal) => Promise.all([listApps(signal), listEffects(signal)]), []);
  const [apps, effects] = loaded.data ?? [[], []];

  const shown = useMemo(() => {
    const pool = category === 'effects' ? effects : category === 'all' ? [...apps, ...effects] : apps.filter((app) => app.category === category);
    return searchApps(pool, words);
  }, [apps, effects, category, words]);
  const trending = useMemo(() => [...apps, ...effects].filter((view) => view.trending), [apps, effects]);

  return (
    <div className="lt-screen">
      <div className="lt-apps-filters">
        <div className="lt-field lt-apps-search">
          <label htmlFor="lt-apps-search" className="lt-sr-only">
            Search apps, effects and camera moves
          </label>
          <input
            id="lt-apps-search"
            className="lt-input"
            type="search"
            placeholder="Search: headshot, melt, dolly zoom"
            value={words}
            onChange={(event) => setWords(event.target.value)}
          />
        </div>
        <div className="lt-apps-cats" role="group" aria-label="Category">
          {CATEGORIES.map((entry) => (
            <button
              key={entry.id}
              type="button"
              className="lt-apps-cat"
              aria-pressed={category === entry.id}
              onClick={() => setCategory(entry.id)}
            >
              {entry.label}
            </button>
          ))}
        </div>
      </div>

      {category === 'camera' ? (
        <Moves words={words} />
      ) : loaded.error && loaded.data === null ? (
        <Failed error={loaded.error} onRetry={loaded.reload} title="The apps could not be read." />
      ) : loaded.data === null ? (
        <Loading label="Reading the apps" rows={4} height="12rem" />
      ) : (
        <>
          {category === 'all' && words.trim() === '' && trending.length > 0 && (
            <section aria-labelledby="lt-apps-trending">
              <h2 id="lt-apps-trending" className="lt-apps-title">
                Trending
              </h2>
              <ul className="lt-preset-row">
                {trending.map((view) => (
                  <li key={view.id}>
                    <PresetCard href={appHref(view.id)} name={view.name} summary={view.summary} media={view.preview} />
                  </li>
                ))}
              </ul>
            </section>
          )}
          <section aria-labelledby="lt-apps-all">
            <h2 id="lt-apps-all" className="lt-apps-title">
              {CATEGORIES.find((entry) => entry.id === category)?.label ?? 'All'}
            </h2>
            {shown.length === 0 ? <Empty title="Nothing matches">Try fewer words or another category.</Empty> : <Grid views={shown} />}
          </section>
          {category === 'all' && (
            <section aria-labelledby="lt-apps-moves">
              <h2 id="lt-apps-moves" className="lt-apps-title">
                Camera moves
              </h2>
              <Moves words={words} />
            </section>
          )}
        </>
      )}
    </div>
  );
}

export default function AppsScreen() {
  useCostUnit();
  // Read after mount, so the server render and the first client render agree.
  const [id, setId] = useState<string | null | undefined>(undefined);
  useEffect(() => setId(new URLSearchParams(window.location.search).get('id')), []);
  if (id === undefined) return <Loading label="Reading the apps" rows={4} height="12rem" />;
  return id ? <AppRunner id={id} /> : <Directory />;
}
