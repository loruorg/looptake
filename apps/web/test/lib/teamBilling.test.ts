import { test } from 'node:test';
import assert from 'node:assert/strict';
import { capDollars, money, readCaps, receiptLink } from '../../src/lib/teamBilling';

test('an empty cap is unlimited and zero stops paid work', () => {
  assert.equal(capDollars(''), null);
  assert.equal(capDollars('  '), null);
  assert.equal(capDollars('0'), 0);
});

test('caps keep cents and the upper bound', () => {
  assert.equal(capDollars('12.34'), 12.34);
  assert.equal(capDollars(' 1000000 '), 1000000);
  assert.equal(capDollars('0.01'), 0.01);
});

test('invalid cap text cannot clear or change a cap', () => {
  for (const value of ['-1', '1.001', '1e3', '1,000', 'NaN', 'Infinity', '1000001', '.5']) {
    assert.equal(capDollars(value), undefined, value);
  }
});

test('cap responses keep team and workspace data and require explicit edit rights', () => {
  const value = readCaps({
    periodStart: '2026-10-01T00:00:00Z',
    canEdit: true,
    caps: [
      { workspaceId: null, name: 'Team', capUsd: null, spentUsd: 1.2 },
      { workspaceId: 'ws-1', name: 'Studio', capUsd: 0, spentUsd: 0 },
    ],
  });
  assert.equal(value.canEdit, true);
  assert.equal(value.periodStart, '2026-10-01T00:00:00Z');
  assert.equal(value.caps[0].capUsd, null);
  assert.equal(value.caps[0].spentUsd, 1.2);
  assert.equal(value.caps[1].capUsd, 0);
  assert.equal(value.caps[1].workspaceId, 'ws-1');
  assert.equal(readCaps({ canEdit: 'true' }).canEdit, false);
});

test('missing cap data has safe empty values', () => {
  assert.deepEqual(readCaps(null), { periodStart: '', canEdit: false, caps: [] });
  assert.equal(readCaps({ caps: [{ spentUsd: NaN, capUsd: -3 }] }).caps[0].spentUsd, 0);
  assert.equal(readCaps({ caps: [{ capUsd: -3 }] }).caps[0].capUsd, 0);
});

test('money shows cents', () => {
  assert.equal(money(1), '$1.00');
  assert.equal(money(12.345), '$12.35');
});

test('receipt links refuse scripts, plain HTTP and embedded credentials', () => {
  for (const value of [null, '/receipt', 'javascript:alert(1)', 'http://example.test', 'https://user:pass@example.test']) {
    assert.equal(receiptLink(value), null);
  }
  assert.equal(receiptLink('https://pay.stripe.com/receipts/test'), 'https://pay.stripe.com/receipts/test');
});
