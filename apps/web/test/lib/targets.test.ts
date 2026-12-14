/**
 * The one question four API statements ask and a post row cannot answer.
 *
 * `crates/db/src/posts.rs` spells it `NO_TARGET_HAS_STARTED` and pairs it with a status clause in
 * `CANCEL_POST`, `RESCHEDULE`, `EDIT_TEXT` and `SET_APPROVAL`. `lib/targets.ts` is its TypeScript
 * half, and it is one exported function - which is exactly why it needs its own file here. It was
 * reached only through `lib/posts.ts` and `lib/approvals.ts` before this, so every property below
 * was being asserted, if at all, as a side effect of testing a caller. A shared rule tested only
 * through its callers is a rule whose next caller inherits nothing.
 *
 * The properties that matter are not "does it return true for `scheduled`". They are the two the
 * SQL has and a hand-written predicate loses:
 *
 *  - **It names the statuses that have NOT started.** `not in ('draft', 'queued', 'scheduled')`
 *    counts a word neither side of the wire has seen as started. A predicate listing the started
 *    words instead reads identically today and fails OPEN on the first status the API adds — and
 *    `0047` added one, which is why the table below is three rows rather than two.
 *  - **It reads the target rows and nothing else.** The post's own status is not an input, because
 *    the post's own status is the thing that cannot answer.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { noneStarted } from '../../src/lib/targets';
import type { TargetStatusRow } from '../../src/lib/targets';

/** The full post-target vocabulary, written out rather than derived. */
const EVERY_TARGET_STATUS = [
  'draft',
  'queued',
  'scheduled',
  'publishing',
  'posted',
  'partial',
  'completed',
  'failed',
  'cancelled',
];

/**
 * The three the API's `not exists` lets through, and the only three.
 *
 * Two until `0047` renamed the publish-on-render state from `draft` to `queued` and gave `draft` to
 * the held draft. Both belong: neither has reached a platform. The failure a stale two-entry list
 * produces is loud rather than quiet — every ordinary asap post's target reads as *started*, so
 * five controls across two screens go dark claiming an account has begun publishing — and that is
 * the direction this predicate is spelled to fail in.
 */
const NOT_STARTED = ['draft', 'queued', 'scheduled'];

const rows = (...statuses: string[]): readonly TargetStatusRow[] =>
  statuses.map((status) => ({ status }));

test('exactly three statuses count as not started, over the whole published vocabulary', () => {
  assert.ok(EVERY_TARGET_STATUS.length >= 9, 'the vocabulary collapsed');
  const open = EVERY_TARGET_STATUS.filter((status) => noneStarted(rows(status)));
  assert.deepEqual(
    open,
    NOT_STARTED,
    'the set of statuses this rule lets through has changed. It is `not in (\'draft\', \'queued\', \'scheduled\')` in four SQL statements; changing it here changes which buttons four screens draw.',
  );
});

test('a status neither side of the wire has seen counts as started, which is the fail-closed half', () => {
  // The whole reason the set names the two that have NOT started. A predicate written the other way
  // round - listing `publishing`, `posted`, `failed` and the rest - passes every test above and
  // answers "not started" for the first word the API adds, leaving a control live over a post on
  // its way out. This is the assertion that tells the two spellings apart.
  for (const unheard of ['queued_at_platform', 'uploading', 'reviewing', '', 'DRAFT', 'Scheduled', 'QUEUED']) {
    assert.equal(noneStarted(rows(unheard)), false, `an unheard-of target status: ${JSON.stringify(unheard)}`);
  }
});

test('one started row closes a post however many rows are still waiting', () => {
  for (const started of ['publishing', 'posted', 'partial', 'completed', 'failed', 'cancelled', 'unheard_of']) {
    assert.equal(
      noneStarted(rows('scheduled', 'draft', 'queued', started, 'scheduled')),
      false,
      `a ${started} row among four did not close the post`,
    );
  }
  assert.equal(noneStarted(rows('draft', 'scheduled', 'draft', 'scheduled')), true);
});

test('no rows at all answers true, which is the SQL answer and the one deliberate fail-open', () => {
  // `not exists` over no rows is true, and `GET /calendar` projects no targets at all, so a month
  // view falls back to its status rule rather than refusing every row it cannot see. Asserted here
  // rather than left as a comment, because it is the one direction this function can be wrong in
  // and a change to it would be invisible on any screen that reads a payload carrying rows.
  assert.equal(noneStarted([]), true);
});

test('the rows are read by their status and by nothing else on them', () => {
  // A caller hands whole target objects. Anything else on the row - the platform, an account id, an
  // error - is not this question's business, and a rule that started reading one would answer
  // differently for two posts the API treats identically.
  const noisy = [
    { status: 'scheduled', platform: 'vicevox', vicevoxPlatform: 'tiktok', accountId: 'acct_01', error: 'rate_limited' },
    { status: 'draft', platform: 'vicevox', vicevoxPlatform: 'youtube', accountId: null, postedUrl: 'https://example.com/v' },
  ] as unknown as readonly TargetStatusRow[];
  assert.equal(noneStarted(noisy), true);
  const started = [{ status: 'publishing', platform: 'vicevox', vicevoxPlatform: 'tiktok' }] as unknown as readonly TargetStatusRow[];
  assert.equal(noneStarted(started), false);
});

test('a row whose status is missing or not a string has started, rather than being read as absent', () => {
  // A thin payload is the ordinary case in this app, so this is not
  // a hostile input. It is the shape `parsePost` produces from a row the API sent without a status,
  // and answering "not started" for it would be the fail-open the set ordering exists to prevent.
  const missing = [{}, { status: null }, { status: undefined }, { status: 3 }] as unknown as readonly TargetStatusRow[];
  for (const row of missing) {
    assert.equal(noneStarted([row]), false, `a row with no readable status: ${JSON.stringify(row)}`);
  }
});
