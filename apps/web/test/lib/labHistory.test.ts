/**
 * The Lab history's filters: the address bar keeps them so a filtered history reloads and can be
 * shared, and `GET /lab/runs` gets them as the API names them. A tool is a set of run kinds.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  ALL_RUNS,
  HISTORY_DATES,
  HISTORY_PAGE,
  HISTORY_PARAMS,
  HISTORY_TOOLS,
  activeFilters,
  historyRange,
  kindsOf,
  readHistory,
  runsQueryString,
  toolOf,
  writeHistory,
} from '../../src/lib/labHistory';
import { RUN_KINDS } from '../../src/lib/director';

const NOW = new Date(2026, 9, 30, 15, 30);
const FIRST = { limit: HISTORY_PAGE, cursor: null };

test('a tool lists its own kinds, and every run kind belongs to one tool', () => {
  assert.deepEqual(kindsOf('lipsync'), ['avatar', 'lipsync']);
  assert.deepEqual(kindsOf('remix'), ['edit', 'remix']);
  assert.deepEqual(kindsOf('caption'), ['caption']);
  assert.deepEqual(kindsOf('lab'), []);
  assert.deepEqual(kindsOf('influencer'), []);
  const listed = HISTORY_TOOLS.flatMap((tool) => kindsOf(tool.id));
  assert.deepEqual([...listed].sort(), [...RUN_KINDS].sort());
  assert.ok(!HISTORY_TOOLS.some((tool) => tool.id === 'lab' || tool.id === 'influencer'));
});

test('with no tool in the address the open tool is listed, and all means every run', () => {
  assert.equal(toolOf(ALL_RUNS, 'caption'), 'caption');
  assert.equal(toolOf(ALL_RUNS, 'lab'), null);
  assert.equal(toolOf(ALL_RUNS, 'influencer'), null);
  assert.equal(toolOf({ ...ALL_RUNS, tool: 'all' }, 'caption'), null);
  assert.equal(toolOf({ ...ALL_RUNS, tool: 'video' }, 'caption'), 'video');
});

test('every filter survives a round trip through the address bar, other parameters kept', () => {
  const query = {
    tool: 'lipsync' as const,
    model: 'bytedance/seedance-2.5',
    date: 'custom' as const,
    since: '2026-10-01',
    until: '2026-10-29',
    hideFailed: true,
    liked: true,
    downloaded: true,
    search: 'a fox  on   a skateboard',
  };
  const search = writeHistory(query, '?mode=lipsync&workspace=w1&hliked=0');
  const params = new URLSearchParams(search);
  assert.equal(params.get('mode'), 'lipsync');
  assert.equal(params.get('workspace'), 'w1');
  assert.deepEqual(readHistory(search), { ...query, search: 'a fox on a skateboard' });
});

test('unset filters leave the address bar alone', () => {
  assert.equal(writeHistory(ALL_RUNS, ''), '');
  assert.equal(writeHistory(ALL_RUNS, '?mode=video&htool=image&hq=old'), '?mode=video');
  assert.equal(writeHistory({ ...ALL_RUNS, tool: 'all' }, '?mode=video'), '?mode=video&htool=all');
  for (const name of HISTORY_PARAMS) assert.match(name, /^h[a-z]+$/, 'never a recipe slot or a Lab parameter');
});

test('a malformed address reads as no filter', () => {
  const read = readHistory('?htool=teleport&hmodel=&hdate=fortnight&hfrom=2026-02-30&hto=yesterday&hfailed=yes&hliked=true&hdownloaded=2');
  assert.deepEqual(read, ALL_RUNS);
  assert.equal(readHistory(`?hmodel=${'m'.repeat(121)}`).model, null);
  assert.equal(readHistory('?hdate=custom').date, 'any', 'a range with no day is no range');
  assert.equal(readHistory('?hfrom=2026-10-01').since, '', 'days count only in a custom range');
  assert.equal(readHistory(`?hq=${'a'.repeat(300)}`).search.length, 100);
});

test('the Filter button counts what narrows the list besides the tool', () => {
  assert.equal(activeFilters(ALL_RUNS), 0);
  assert.equal(activeFilters({ ...ALL_RUNS, tool: 'video' }), 0);
  assert.equal(
    activeFilters({ ...ALL_RUNS, model: 'x', date: 'week', hideFailed: true, liked: true, downloaded: true, search: ' fox ' }),
    6,
  );
  assert.equal(activeFilters({ ...ALL_RUNS, search: '   ' }), 0);
});

test('a preset counts whole local days back; a custom range covers both of its days', () => {
  assert.deepEqual(historyRange(ALL_RUNS, NOW), { from: null, to: null });
  assert.deepEqual(historyRange({ ...ALL_RUNS, date: 'today' }, NOW), { from: new Date(2026, 9, 30).toISOString(), to: null });
  assert.deepEqual(historyRange({ ...ALL_RUNS, date: 'week' }, NOW), { from: new Date(2026, 9, 24).toISOString(), to: null });
  const range = { ...ALL_RUNS, date: 'custom' as const, since: '2026-10-01', until: '2026-10-03' };
  assert.deepEqual(historyRange(range, NOW), { from: new Date(2026, 9, 1).toISOString(), to: new Date(2026, 9, 4).toISOString() });
  assert.deepEqual(historyRange({ ...range, since: '2026-10-03', until: '2026-10-01' }, NOW), historyRange(range, NOW), 'either order');
  assert.deepEqual(historyRange({ ...range, until: '' }, NOW), { from: new Date(2026, 9, 1).toISOString(), to: null });
  assert.equal(HISTORY_DATES[0]?.id, 'any');
});

test('the API gets the filters by its own names, the tool as its kinds', () => {
  const query = {
    ...ALL_RUNS,
    tool: 'remix' as const,
    model: 'kling/kling-3',
    hideFailed: true,
    liked: true,
    downloaded: true,
    search: 'fox',
  };
  const params = new URLSearchParams(runsQueryString(query, 'lab', { limit: 24, cursor: '1761.abc' }, NOW));
  assert.equal(params.get('kind'), 'edit,remix');
  assert.equal(params.get('model'), 'kling/kling-3');
  assert.equal(params.get('failed'), 'false');
  assert.equal(params.get('liked'), 'true');
  assert.equal(params.get('downloaded'), 'true');
  assert.equal(params.get('search'), 'fox');
  assert.equal(params.get('limit'), '24');
  assert.equal(params.get('cursor'), '1761.abc');
  assert.equal(params.get('page'), null, 'the cursor pages, not a number');
});

test('no filter asks for the open tool’s runs, newest first, a page at a time', () => {
  assert.equal(runsQueryString(ALL_RUNS, 'lab', FIRST, NOW), '?limit=24');
  assert.equal(runsQueryString(ALL_RUNS, 'caption', FIRST, NOW), '?kind=caption&limit=24');
  assert.equal(runsQueryString(ALL_RUNS, 'lab', { limit: 900, cursor: null }, NOW), '?limit=100');
  const dated = new URLSearchParams(runsQueryString({ ...ALL_RUNS, date: 'custom', since: '2026-10-01', until: '2026-10-01' }, 'lab', FIRST, NOW));
  assert.equal(dated.get('from'), new Date(2026, 9, 1).toISOString());
  assert.equal(dated.get('to'), new Date(2026, 9, 2).toISOString());
});
