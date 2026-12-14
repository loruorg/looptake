/**
 * The history and the page, without KV or the network.
 *
 *     node --test
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { renderPage, percent } from '../src/page.ts';
import { EMPTY, HISTORY_DAYS, historyDays, record, summarize, type CheckResult } from '../src/state.ts';

const NOW = new Date('2026-10-29T09:05:00Z');
const up = (ms = 120): CheckResult => ({ ok: true, status: 200, ms, at: NOW.toISOString() });
const down: CheckResult = { ok: false, status: 502, ms: 40, at: NOW.toISOString(), error: 'HTTP 502' };

test('the history is 90 UTC days ending today', () => {
  const days = historyDays(NOW);
  assert.equal(days.length, HISTORY_DAYS);
  assert.equal(days.at(-1), '2026-10-29');
  assert.equal(days[0], '2026-08-01');
});

test('record counts checks per day and keeps the latest result', () => {
  let state = record(EMPTY, { api: up(), site: up(), models: up(), cdn: up() }, NOW);
  state = record(state, { api: down, site: up(), models: up(), cdn: up() }, NOW);
  assert.deepEqual(state.days['2026-10-29']?.api, { checks: 2, up: 1, upMs: 120 });
  assert.equal(state.latest.api?.ok, false);
  const summary = summarize(state, NOW);
  assert.equal(summary.status, 'down');
  assert.equal(summary.services.find((s) => s.id === 'api')?.uptime, 0.5);
  assert.equal(summary.services.find((s) => s.id === 'site')?.status, 'up');
});

test('record drops days older than the history', () => {
  const old = { ...EMPTY, days: { '2026-01-01': { api: { checks: 1, up: 1, upMs: 1 } } } };
  const state = record(old, { api: up() }, NOW);
  assert.deepEqual(Object.keys(state.days), ['2026-10-29']);
});

test('no checks yet is unknown, not up', () => {
  const summary = summarize(EMPTY, NOW);
  assert.equal(summary.status, 'unknown');
  assert.equal(summary.services[0]?.days.length, HISTORY_DAYS);
  assert.match(renderPage(summary), /No checks yet\./);
});

test('one failed check in a day never reads 100%', () => {
  assert.equal(percent(9_999 / 10_000), '99.99%');
  assert.equal(percent(287 / 288), '99.65%');
  assert.equal(percent(1), '100.00%');
});

test('the page names what is down and draws a bar per day', () => {
  const state = record(EMPTY, { api: up(), site: up(), models: down, cdn: up() }, NOW);
  const html = renderPage(summarize(state, NOW));
  assert.match(html, /<h1>Model catalog is down\.<\/h1>/);
  assert.equal(html.match(/class="bar /g)?.length, HISTORY_DAYS * 4);
  assert.match(html, /Last check 2026-10-29 09:05 UTC/);
});
