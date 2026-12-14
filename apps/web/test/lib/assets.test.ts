/**
 * The asset library's model: reading an asset off the wire, the labels the grid and the drawer
 * print, the filters the screen sends to `GET /assets`, and where "Use in the Lab" goes.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  ASSET_KINDS,
  ASSET_SOURCES,
  DATE_PRESETS,
  NO_QUERY,
  PAGE_MAX,
  SEARCH_MAX,
  assetsQueryString,
  bytesLabel,
  describeQuery,
  dimensionsLabel,
  downloadName,
  durationLabel,
  fromOf,
  isFiltered,
  labHrefFor,
  labTargetsFor,
  pastelOf,
  safeUrl,
  searchTerm,
  sourceLabel,
  toAsset,
  toAssets,
} from '../../src/lib/assets';

const WIRE = {
  id: 'a7273471-d932-4f9a-958e-79abdd1f3fd7',
  kind: 'video',
  source: 'upload',
  category: 'b-roll',
  name: 'Warehouse aisle, slow pan',
  url: 'https://cdn.looptake.com/media/t/w/asset/a/aisle.mp4',
  bytes: 4812004,
  width: 1080,
  height: 1920,
  durationMs: 9200,
  liked: true,
  turboEnabled: false,
  labItemId: null,
  createdAt: '2026-08-12T11:31:12Z',
};

test('an asset reads every field the API sends', () => {
  assert.deepEqual(toAsset(WIRE), { ...WIRE, kind: 'video', source: 'upload' });
});

test('unmeasured numbers stay null, never zero', () => {
  const asset = toAsset({ id: 'x', kind: 'image', bytes: null, width: null, durationMs: -1 });
  assert.equal(asset?.bytes, null);
  assert.equal(asset?.width, null);
  assert.equal(asset?.durationMs, null);
  assert.equal(asset?.liked, false);
  assert.equal(asset?.source, 'import');
  assert.equal(asset?.name, 'Untitled asset');
});

test('an entry without an id is dropped, and a script URL is not kept', () => {
  assert.equal(toAsset({ kind: 'image' }), null);
  assert.equal(toAsset({ id: 'x', url: 'javascript:alert(1)' })?.url, null);
  assert.equal(safeUrl('https://cdn.looptake.com/a.png'), 'https://cdn.looptake.com/a.png');
  assert.equal(safeUrl('data:text/html,hi'), null);
  assert.equal(toAssets([WIRE, { name: 'no id' }, null]).length, 1);
  assert.deepEqual(toAssets({ not: 'a list' }), []);
});

test('unknown kinds and sources fall back instead of throwing', () => {
  const asset = toAsset({ id: 'x', kind: 'hologram', source: 'telepathy' });
  assert.equal(asset?.kind, 'image');
  assert.equal(asset?.source, 'import');
});

test('sizes print in the same units as the upload limits', () => {
  assert.equal(bytesLabel(null), '-');
  assert.equal(bytesLabel(512), '512 B');
  assert.equal(bytesLabel(840 * 1024), '840 KB');
  assert.equal(bytesLabel(41_000), '40 KB');
  assert.equal(bytesLabel(4812004), '4.6 MB');
  assert.equal(bytesLabel(20 * 1024 * 1024), '20 MB');
  assert.equal(bytesLabel(612 * 1024 * 1024), '612 MB');
  assert.equal(bytesLabel(3 * 1024 * 1024 * 1024), '3 GB');
});

test('dimensions and durations print, or a dash when unknown', () => {
  assert.equal(dimensionsLabel(1080, 1920), '1,080×1,920');
  assert.equal(dimensionsLabel(null, 1920), '-');
  assert.equal(durationLabel(9200), '0:09');
  assert.equal(durationLabel(125_000), '2:05');
  assert.equal(durationLabel(3_723_000), '1:02:03');
  assert.equal(durationLabel(null), '-');
});

test('each kind has a pastel and each source a label', () => {
  assert.deepEqual(
    ASSET_KINDS.map((kind) => pastelOf(kind.id)),
    ['rose', 'sky', 'mint', 'lavender'],
  );
  assert.deepEqual(
    ASSET_SOURCES.map((source) => sourceLabel(source.id)),
    ['Uploaded', 'Made in the Lab', 'Imported'],
  );
});

test('a download keeps the name and borrows the URL’s extension when it has none', () => {
  assert.equal(downloadName({ name: 'Warehouse aisle', url: 'https://cdn.looptake.com/x/aisle.MP4?v=1' }), 'Warehouse aisle.mp4');
  assert.equal(downloadName({ name: 'logo.png', url: 'https://cdn.looptake.com/x/1.webp' }), 'logo.png');
  assert.equal(downloadName({ name: 'a/b:c', url: null }), 'a-b-c');
});

test('Use in opens the tool that takes the file, with the file in it, and nothing for a font', () => {
  const clip = { kind: 'video' as const, url: 'https://cdn.looptake.com/media/aisle.mp4', durationMs: 8_200 };
  const src = encodeURIComponent(clip.url);
  assert.equal(labHrefFor(clip), `/app/lab?mode=edit&as=source&src=${src}&seconds=9`);
  // In the menu's order. A tool no catalog model runs is left out, so the list is a subsequence.
  const order = [
    'Restyle',
    'Caption',
    'Remix',
    'Face swap',
    'Upscale',
    'Language swap',
    'Voice change',
    'Lip re-sync',
    'Trim',
    'Reframe',
    'Speed',
    'Colour look',
    'Sound',
    'Join clips, as the first clip',
  ];
  const labels = labTargetsFor(clip).map((target) => target.label);
  assert.deepEqual(labels, order.filter((label) => labels.includes(label)));
  assert.ok(labels.includes('Restyle') && labels.includes('Caption'));
  const targets = labTargetsFor(clip);
  assert.ok(targets.some((target) => target.href.startsWith('/app/lab?mode=caption&as=source&src=')));
  assert.equal(
    labHrefFor({ kind: 'image', url: 'https://cdn.looptake.com/a.png', durationMs: null }),
    `/app/lab?mode=video&as=firstFrame&src=${encodeURIComponent('https://cdn.looptake.com/a.png')}`,
  );
  assert.match(labHrefFor({ kind: 'audio', url: 'https://cdn.looptake.com/a.mp3', durationMs: 4_000 }) ?? '', /^\/app\/lab\?mode=lipsync&as=audio&src=.+&seconds=4$/);
  assert.equal(labHrefFor({ kind: 'font', url: 'https://cdn.looptake.com/a.woff2', durationMs: null }), null);
  assert.equal(labHrefFor({ kind: 'video', url: null, durationMs: null }), null);
  assert.deepEqual(labTargetsFor({ kind: 'image', url: 'javascript:alert(1)', durationMs: null }), []);
});

test('date presets start at local midnight and count whole days back', () => {
  const now = new Date(2026, 7, 12, 15, 30);
  assert.equal(fromOf('any', now), null);
  assert.equal(fromOf('today', now), new Date(2026, 7, 12).toISOString());
  assert.equal(fromOf('week', now), new Date(2026, 7, 6).toISOString());
  assert.equal(fromOf('month', now), new Date(2026, 6, 14).toISOString());
  assert.deepEqual(
    DATE_PRESETS.map((preset) => preset.id),
    ['any', 'today', 'week', 'month'],
  );
});

test('the search is trimmed, single-spaced and capped', () => {
  assert.equal(searchTerm('  slow   pan '), 'slow pan');
  assert.equal(searchTerm('x'.repeat(500)).length, SEARCH_MAX);
});

test('only the filters in use are sent, and the limit stays in range', () => {
  const now = new Date(2026, 7, 12, 15, 30);
  assert.equal(assetsQueryString(NO_QUERY, 40, now), '?page=1&limit=40');
  const params = new URLSearchParams(
    assetsQueryString({ kind: 'video', source: 'lab', liked: true, date: 'today', search: ' pan ', page: 3 }, 500, now).slice(1),
  );
  assert.equal(params.get('kind'), 'video');
  assert.equal(params.get('source'), 'lab');
  assert.equal(params.get('liked'), 'true');
  assert.equal(params.get('from'), new Date(2026, 7, 12).toISOString());
  assert.equal(params.get('search'), 'pan');
  assert.equal(params.get('page'), '3');
  assert.equal(params.get('limit'), String(PAGE_MAX));
});

test('a filter is anything but the page', () => {
  assert.equal(isFiltered(NO_QUERY), false);
  assert.equal(isFiltered({ ...NO_QUERY, page: 4 }), false);
  assert.equal(isFiltered({ ...NO_QUERY, search: '  ' }), false);
  assert.equal(isFiltered({ ...NO_QUERY, liked: true }), true);
  assert.equal(isFiltered({ ...NO_QUERY, date: 'week' }), true);
});

test('the filters read as the end of a sentence', () => {
  assert.equal(describeQuery(NO_QUERY), 'everything in this workspace');
  assert.equal(
    describeQuery({ kind: 'audio', source: 'upload', liked: true, date: 'week', search: 'vo', page: 1 }),
    'audio, uploaded, liked, last 7 days, matching “vo”',
  );
});
