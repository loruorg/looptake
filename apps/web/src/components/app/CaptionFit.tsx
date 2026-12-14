/**
 * The caption length checker, for `/caption-length-checker`: a view over `platformFit`, with limits
 * from `data/platforms.ts`. No network; the caption never leaves the tab.
 *
 * Shows UTF-16 units (what the platforms count), code points and grapheme clusters, and says so
 * when all three agree.
 */
import { useId, useMemo, useState } from 'react';
import type { CSSProperties } from 'react';
import { PLATFORM_INFO, units as grouped } from '../../data/platforms';
import { composedCaption, normaliseHashtags, platformFit } from '../../lib/caption';
import PlatformIcon from './PlatformIcon';

/**
 * The loosest caption limit. Past it, grapheme segmentation stops: the text is over everywhere.
 */
const LOOSEST_LIMIT = Math.max(...PLATFORM_INFO.map((p) => p.constraints.maxCaptionUnits));

/**
 * Three starting captions, each making one count disagree with the others.
 */
const PRESETS: readonly {
  readonly label: string;
  readonly caption: string;
  readonly hashtags: string;
}[] = [
  {
    label: 'Plain text',
    caption:
      'We rebuilt the checkout in a weekend and the drop-off at the payment step went away. Here is what we removed.',
    hashtags: 'ecommerce checkout founders',
  },
  {
    label: 'With emoji',
    caption:
      'We rebuilt the checkout in a weekend 🚀 and the drop-off at the payment step went away 🎉 Here is what we removed 👇',
    hashtags: 'ecommerce checkout founders',
  },
  {
    label: 'Hashtag stuffed',
    caption: 'Three things we removed from the checkout.',
    hashtags:
      'ecommerce checkout founders saas startup smallbusiness shopify conversion cro growth marketing dtc retail payments ux design product analytics revenue funnel onboarding testing copywriting pricing signup mobile speed trust returns support inventory fulfilment',
  },
];

/**
 * Code points, which is what a length function outside JavaScript usually returns.
 *
 * Spreading a string iterates it by code point, which is exactly the difference being measured:
 * `'🚀'.length` is 2 and `[...'🚀'].length` is 1.
 */
function codePointsIn(text: string): number {
  return [...text].length;
}

/**
 * Grapheme clusters via `Intl.Segmenter`. Reported as uncounted where it is missing, never
 * approximated.
 */
function graphemesIn(text: string): number | null {
  if (typeof Intl === 'undefined' || typeof Intl.Segmenter !== 'function') return null;
  if (text.length > LOOSEST_LIMIT) return null;
  return [...new Intl.Segmenter('en', { granularity: 'grapheme' }).segment(text)].length;
}

/**
 * "TikTok", "TikTok and Instagram", "TikTok, Instagram and YouTube".
 *
 * A plain `join(' and ')` reads as "TikTok and Instagram and YouTube" the moment a caption fails
 * everywhere, which is the case this sentence exists for.
 */
function nameList(names: readonly string[]): string {
  if (names.length < 2) return names[0] ?? '';
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

export default function CaptionFit() {
  const captionId = useId();
  const tagsId = useId();
  const [caption, setCaption] = useState<string>(PRESETS[0]?.caption ?? '');
  const [tagsRaw, setTagsRaw] = useState<string>(PRESETS[0]?.hashtags ?? '');

  const hashtags = useMemo(() => normaliseHashtags(tagsRaw), [tagsRaw]);
  const composed = useMemo(() => composedCaption(caption, hashtags), [caption, hashtags]);
  const fits = useMemo(
    () => PLATFORM_INFO.map((info) => platformFit(info, caption, hashtags)),
    [caption, hashtags],
  );

  const unitCount = composed.length;
  const pointCount = useMemo(() => codePointsIn(composed), [composed]);
  const graphemeCount = useMemo(() => graphemesIn(composed), [composed]);
  const empty = unitCount === 0;
  const failing = fits.filter((fit) => !fit.fits);

  /**
   * Which disagreement this caption shows: surrogates make units exceed code points; combining
   * marks and joined sequences make code points exceed graphemes.
   */
  const surplusUnits = unitCount - pointCount;
  const joined = graphemeCount === null ? 0 : pointCount - graphemeCount;
  const note = empty
    ? 'The top row is the one the platforms count. The other two are what most counters report instead.'
    : surplusUnits > 0
      ? `The top row is the only one that decides, and it runs ${grouped(surplusUnits)} ahead of the code points below it. That gap is the emoji: each one is a single character that costs two units.`
      : joined > 0
        ? `No emoji here, but ${grouped(joined)} of these code points are joined onto the character before them, so a person counts fewer characters than any machine does. The unit count is still the one that decides.`
        : 'All three agree, which is what happens when a caption is plain text. Add one emoji and the top row moves on its own.';

  return (
    <div className="lt-fit">
      <div className="lt-fit-form">
        <div className="lt-field">
          <label htmlFor={captionId}>Caption</label>
          <textarea
            id={captionId}
            className="lt-input lt-fit-caption"
            value={caption}
            rows={6}
            spellCheck
            placeholder="Paste the caption as you would post it."
            onChange={(event) => setCaption(event.target.value)}
          />
        </div>

        <div className="lt-field">
          <label htmlFor={tagsId}>Hashtags</label>
          <input
            id={tagsId}
            className="lt-input"
            value={tagsRaw}
            type="text"
            spellCheck={false}
            placeholder="growth founders shopify"
            onChange={(event) => setTagsRaw(event.target.value)}
          />
          <p className="lt-fit-hint lt-faint">
            Spaces or commas. The hash is added for you, and a repeat is counted once:{' '}
            {hashtags.length > 0 ? hashtags.join(' ') : 'nothing yet'}
          </p>
        </div>

        <div className="lt-cluster lt-fit-presets">
          {PRESETS.map((preset) => (
            <button
              key={preset.label}
              type="button"
              className="lt-btn lt-btn-quiet lt-fit-preset"
              onClick={() => {
                setCaption(preset.caption);
                setTagsRaw(preset.hashtags);
              }}
            >
              {preset.label}
            </button>
          ))}
          <button
            type="button"
            className="lt-btn lt-btn-ghost"
            onClick={() => {
              setCaption('');
              setTagsRaw('');
            }}
          >
            Clear
          </button>
        </div>
      </div>

      <div className="lt-fit-results" aria-live="polite">
        <ul className="lt-fit-list">
          {fits.map((fit) => {
            const ratio = fit.maxUnits === 0 ? 0 : Math.min(1, fit.units / fit.maxUnits);
            return (
              <li
                key={fit.platform.id}
                className={fit.fits ? 'lt-fit-row' : 'lt-fit-row lt-fit-row-over'}
              >
                <div className="lt-fit-row-head">
                  <h3>
                    <PlatformIcon platform={fit.platform.id} />
                    <span>{fit.platform.name}</span>
                  </h3>
                  <p className="lt-num lt-fit-count">
                    {grouped(fit.units)}
                    <span className="lt-faint">/{grouped(fit.maxUnits)}</span>
                  </p>
                </div>
                <div className="lt-meter-track lt-fit-bar" aria-hidden="true">
                  <span
                    className="lt-meter-fill"
                    style={{ '--lt-meter-value': ratio } as CSSProperties}
                  />
                </div>
                <p className="lt-fit-verdict">
                  {fit.overUnits > 0
                    ? `${grouped(fit.overUnits)} units over the caption limit.`
                    : fit.overHashtags > 0
                      ? `Inside the length limit, ${fit.overHashtags} hashtags over.`
                      : 'Fits, caption and hashtags together.'}
                </p>
                <p className="lt-dim lt-fit-tags">
                  <span className="lt-num">{fit.hashtags}</span> of {fit.maxHashtags} hashtags
                </p>
              </li>
            );
          })}
        </ul>

        <div className="lt-fit-measure">
          <p className="lt-fit-summary">
            {empty
              ? 'Nothing to measure yet. Type or paste above; nothing is sent anywhere.'
              : failing.length === 0
                ? 'This caption clears every destination, so it can be posted everywhere as written.'
                : `Rejected by ${nameList(failing.map((fit) => fit.platform.short))}.`}
          </p>
          <dl className="lt-fit-units">
            <div>
              <dt>UTF-16 units</dt>
              <dd className="lt-num">{grouped(unitCount)}</dd>
            </div>
            <div>
              <dt>Code points</dt>
              <dd className="lt-num">{grouped(pointCount)}</dd>
            </div>
            <div>
              <dt>Characters</dt>
              <dd className="lt-num">
                {graphemeCount === null ? 'uncounted' : grouped(graphemeCount)}
              </dd>
            </div>
          </dl>
          <p className="lt-dim lt-fit-note">{note}</p>
        </div>
      </div>
    </div>
  );
}
