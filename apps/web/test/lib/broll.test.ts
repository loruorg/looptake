/**
 * B-roll on the Create screens: what a cutaway holds, the `broll` a form sends, and how the bulk
 * total reads a CSV row. The row rule mirrors `BulkRow::cutaways` in the API.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  BROLL_CHOICES,
  BROLL_USD,
  batchBrollUsd,
  brollField,
  brollLabel,
  hasVoice,
  rowCutaways,
} from '../../src/lib/broll';
import type { BrollRow } from '../../src/lib/broll';
import { unitUsd } from '../../src/data/plans';

test('a cutaway holds the provider price the API holds', () => {
  assert.equal(BROLL_USD, unitUsd('broll'));
  assert.ok(BROLL_USD > 0);
  assert.deepEqual([...BROLL_CHOICES], [0, 1, 2]);
});

test('none and an empty voice are no voice', () => {
  assert.equal(hasVoice('nova'), true);
  assert.equal(hasVoice(' None '), false);
  assert.equal(hasVoice(''), false);
  assert.equal(hasVoice(undefined), false);
});

test('broll is sent only with a voice and a count', () => {
  assert.deepEqual(brollField(2, true), { broll: 2 });
  assert.deepEqual(brollField(2, false), {}, 'the API would refuse it');
  assert.deepEqual(brollField(0, true), {});
});

test('a choice says how many cutaways', () => {
  assert.equal(brollLabel(0), 'None');
  assert.equal(brollLabel(1), '1 cutaway');
  assert.equal(brollLabel(2), '2 cutaways');
});

test('a row takes its own count, else the batch one when it has a voice', () => {
  const row = (cells: Record<string, string>) => ({ cells });
  assert.equal(rowCutaways(row({ voice: 'nova', broll: '1' }), 2), 1);
  assert.equal(rowCutaways(row({ voice: 'nova', broll: '0' }), 2), 0, 'a row can turn it off');
  assert.equal(rowCutaways(row({ voice: 'nova' }), 2), 2);
  assert.equal(rowCutaways(row({ voice: 'none' }), 2), 0, 'a silent row skips the batch count');
  assert.equal(rowCutaways(row({ voice: 'nova', broll: '3' }), 2), 0, 'refused by the row check');
  assert.equal(rowCutaways(row({ broll: '1' }), 0), 0, 'refused: no voice');
});

test('the batch total adds every row', () => {
  const rows: BrollRow[] = [{ cells: { voice: 'nova' } }, { cells: { voice: 'sage', broll: '2' } }, { cells: {} }];
  assert.equal(batchBrollUsd(rows, 1), (1 + 2) * BROLL_USD);
  assert.equal(batchBrollUsd(rows, 0), 2 * BROLL_USD);
  assert.equal(batchBrollUsd([], 2), 0);
});
