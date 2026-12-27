/** The UGC quote: each line from the labour, the total, and the text a creator sends. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { quoteText, ugcQuote } from '../../../src/lib/tools/ugcRate';

const JOB = { videos: 3, hoursPerVideo: 4, hourlyRate: 50, usagePercent: 30, usageMonths: 2, rushPercent: 25, expenses: 40 };
const money = (value: number) => `$${value}`;

test('usage and rush are shares of the labour, expenses are added once', () => {
  assert.deepEqual(ugcQuote(JOB), { labour: 600, usage: 360, rush: 150, expenses: 40, total: 1150, perVideo: 383.33 });
});

test('no videos costs the expenses and divides by nothing', () => {
  const quote = ugcQuote({ ...JOB, videos: 0 });
  assert.equal(quote.total, 40);
  assert.equal(quote.perVideo, 0);
});

test('the text lists every line that is not zero', () => {
  assert.equal(
    quoteText(JOB, ugcQuote(JOB), money),
    '3 UGC videos: $600\nPaid usage, 2 months: $360\nRush fee: $150\nExpenses: $40\nTotal: $1150',
  );
  const plain = { ...JOB, videos: 1, usageMonths: 0, rushPercent: 0, expenses: 0 };
  assert.equal(quoteText(plain, ugcQuote(plain), money), '1 UGC video: $200\nTotal: $200');
});
