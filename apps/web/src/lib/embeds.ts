/**
 * Showcase media and catalog tables inside markdown. A paragraph that holds only an image whose
 * URL uses one of the schemes below becomes a figure; the alt text is its caption.
 *
 *   ![Caption](clip:grandma-dj)                    one showcase clip
 *   ![Caption](clips:bulldog-draft,bulldog-final)  clips side by side
 *   ![Caption](tool:dub)                           one tool loop, keyed as in TOOL_LOOPS
 *   ![Caption](image:look/golden-hour)             one image: look/<id>, sheet/<kind>, compare/<model id>
 *   ![Caption](images:compare)                     a set: compare, looks or sheets
 *
 * Every clip and image shows what the run took, in credits. No model is named on a public page.
 * Every clip links to the Lab to remake it; a tool loop opens its tool. An unknown slug, key or kind throws, so a typo fails the build.
 */

import { CATALOG } from '../data/catalog.gen';
import { LOOKS } from '../data/director';
import { IMAGE_COMPARE, LOOK_FRAMES, SHEETS, SHOWCASE, TOOL_LOOPS, type ShowcaseClip, type ShowcaseImage } from '../data/showcase';
import { remakeHref } from '../data/landing';
import type { CatalogModel } from './catalog';
import { creditsFor } from '../data/cloudPlans';

export const EMBED_SCHEMES = ['clip', 'clips', 'tool', 'image', 'images'] as const;

const SCHEME = new RegExp(`^(${EMBED_SCHEMES.join('|')}):(.+)$`);

function escape(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

const credits = (usd: number): string => `${creditsFor(usd).toLocaleString('en-US')} credits`;

function modelOf(id: string): CatalogModel {
  const found = CATALOG.models.find((m) => m.id === id);
  if (!found) throw new Error(`embeds: model "${id}" is not in the catalog`);
  return found;
}

function clipOf(slug: string): ShowcaseClip {
  const found = SHOWCASE.find((c) => c.slug === slug);
  if (!found) throw new Error(`embeds: no showcase clip "${slug}"`);
  return found;
}

function clipHtml(clip: ShowcaseClip): string {
  modelOf(clip.model);
  return (
    `<div class="lt-embed-item">` +
    `<video muted loop playsinline preload="none" width="360" height="640" poster="${escape(clip.thumb)}" data-lazy-video data-src="${escape(clip.preview)}" aria-label="${escape(clip.title)}"></video>` +
    `<p class="lt-embed-meta">` +
    `<span>${clip.seconds} s · ${escape(clip.tier)} · ${credits(clip.usd)}</span>` +
    `<a href="${remakeHref(clip)}">Remake this</a></p>` +
    `</div>`
  );
}

function toolHtml(id: string): string {
  const loop = TOOL_LOOPS[id];
  if (!loop) throw new Error(`embeds: no tool loop "${id}"`);
  loop.models.forEach(modelOf);
  return (
    `<div class="lt-embed-item">` +
    `<video muted loop playsinline preload="none" width="360" height="640" poster="${escape(loop.thumb)}" data-lazy-video data-src="${escape(loop.preview)}" aria-label="${escape(loop.title)}"></video>` +
    `<p class="lt-embed-meta">` +
    `<span>${loop.seconds} s · ${credits(loop.usd)}</span>` +
    `<a href="/app/lab?mode=${encodeURIComponent(id)}">Open the tool</a></p>` +
    `</div>`
  );
}

function imageHtml(image: ShowcaseImage, label: string, wide: boolean): string {
  modelOf(image.model);
  const [w, h] = wide ? [1280, 720] : [832, 1110];
  return (
    `<div class="lt-embed-item">` +
    `<img src="${escape(image.thumb)}" srcset="${escape(image.thumb)} 512w, ${escape(image.image)} ${w}w" sizes="(max-width: 40rem) 90vw, 22rem" width="${w}" height="${h}" loading="lazy" decoding="async" alt="${escape(label)}">` +
    `<p class="lt-embed-meta"><span>${escape(label)}</span><span>${credits(image.usd)}</span></p>` +
    `</div>`
  );
}

function lookName(id: string): string {
  const look = LOOKS.find((l) => l.id === id);
  if (!look) throw new Error(`embeds: no look "${id}"`);
  return look.name;
}

function oneImage(key: string): string {
  const [set, id] = key.split('/');
  if (set === 'look' && LOOK_FRAMES[id]) return imageHtml(LOOK_FRAMES[id], `${lookName(id)} look`, false);
  if (set === 'sheet' && SHEETS[id]) return imageHtml(SHEETS[id], `${id.charAt(0).toUpperCase()}${id.slice(1)} sheet`, true);
  const compared = set === 'compare' ? IMAGE_COMPARE.find((i) => i.model === key.slice('compare/'.length)) : undefined;
  if (compared) return imageHtml(compared, `Model ${IMAGE_COMPARE.indexOf(compared) + 1}`, false);
  throw new Error(`embeds: no image "${key}"`);
}

function imageSet(name: string): { html: string[]; wide: boolean } {
  if (name === 'compare') return { html: IMAGE_COMPARE.map((i, n) => imageHtml(i, `Model ${n + 1}`, false)), wide: false };
  if (name === 'looks') return { html: LOOKS.filter((l) => LOOK_FRAMES[l.id]).map((l) => imageHtml(LOOK_FRAMES[l.id], `${l.name} look`, false)), wide: false };
  if (name === 'sheets') return { html: Object.keys(SHEETS).map((k) => oneImage(`sheet/${k}`)), wide: true };
  throw new Error(`embeds: no image set "${name}"`);
}

/**
 * The figure for one embed URL, or null when the URL is not an embed. `caption` is the image's
 * alt text and becomes the figcaption.
 */
export function embedHtml(src: string, caption: string): string | null {
  const match = SCHEME.exec(src);
  if (!match) return null;
  const [, scheme, value] = match;
  const cap = caption ? `<figcaption>${escape(caption)}</figcaption>` : '';
  let items: string[];
  let shape = '';
  const isClips = scheme === 'clip' || scheme === 'clips' || scheme === 'tool';
  if (scheme === 'clip') items = [clipHtml(clipOf(value))];
  else if (scheme === 'tool') items = [toolHtml(value)];
  else if (scheme === 'clips') items = value.split(',').map((slug) => clipHtml(clipOf(slug.trim())));
  else if (scheme === 'image') {
    items = [oneImage(value)];
    shape = value.startsWith('sheet/') ? ' lt-embed-wide' : '';
  } else {
    const set = imageSet(value);
    items = set.html;
    shape = set.wide ? ' lt-embed-wide' : '';
  }
  // Clips are tall and narrow, so four fit the reading column; images take three.
  const cols = Math.min(items.length, isClips ? 4 : 3);
  return `<figure class="lt-embed${shape}" style="--n:${items.length};--cols:${cols}"><div class="lt-embed-grid">${items.join('')}</div>${cap}</figure>`;
}
