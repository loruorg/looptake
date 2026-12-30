import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { CatalogModel } from '../../../src/lib/catalog';
import { RESOLUTIONS, costLabel, generatedSeconds, median, priceRows } from '../../../src/lib/tools/videoCost';

const model = (rates: Record<string, number>, audioRates?: Record<string, number>, audio = Boolean(audioRates)): CatalogModel => ({
  id: 'test/model',
  name: 'Test',
  lab: 'Test',
  kind: 'video',
  inputs: ['text'],
  resolutions: Object.keys(rates),
  aspectRatios: ['9:16'],
  durations: [5],
  audio,
  maxReferences: 0,
  params: [],
  price: { unit: 'second', rates, audioRates, estimate: false },
  tags: [],
});

test('the median is the middle value, or the mean of the two middle values', () => {
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 2, 3]), 2.5);
  assert.equal(median([]), 0);
});

test('a row has the range over the models with a price at that resolution', () => {
  const rows = priceRows([model({ '720p': 1 }), model({ '720p': 3, '1080p': 5 }), model({ '720p': 2 })]);
  assert.deepEqual(rows, [
    { resolution: '720p', sound: false, models: 3, low: 1, median: 2, high: 3 },
    { resolution: '1080p', sound: false, models: 1, low: 5, median: 5, high: 5 },
  ]);
  assert.ok(rows.every((row) => RESOLUTIONS.includes(row.resolution)));
});

test('the sound rows count only models with sound, at their price for it', () => {
  const rows = priceRows([model({ '720p': 1 }), model({ '720p': 2 }, { '720p': 4 }), model({ '720p': 3 }, undefined, true)]);
  assert.deepEqual(
    rows.find((row) => row.sound),
    { resolution: '720p', sound: true, models: 2, low: 3, median: 3.5, high: 4 },
  );
});

test('each take counts, and a price is short', () => {
  assert.equal(generatedSeconds(60, 3), 180);
  assert.equal(generatedSeconds(60, 0), 60);
  assert.equal(costLabel(4.8), '$4.80');
  assert.equal(costLabel(1260.4), '$1,260');
});
