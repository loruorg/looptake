/**
 * The arbitrary analytics range, as the browser refuses it.
 *
 * `apps/api/src/routes/v1/analytics.rs` refuses five things about a pair of dates, and this module
 * refuses the same five so a customer meets the sentence beside the field rather than a 400 after
 * choosing. The value of testing it here is that the two halves are only as aligned as their
 * BOUNDARIES: a rule that refuses "obviously wrong" ranges and passes the one-day-over case is a
 * rule that produces exactly the failed request it exists to prevent.
 *
 * So every case below is placed at a boundary, in pairs, and the pair is the point. `docs/FAILURE-
 * MODES.md` §5 states the rule this is written from: a control probes a band, and picking a value
 * merely *near* a boundary is how a twenty-one-test timezone suite stayed green over a real bug.
 *
 * # What this does NOT cover
 *
 * That `Analytics.tsx` calls any of it. No `.tsx` is executed by this runner — that question
 * belongs to `scripts/check-answered-fields.mjs` and to review. And it does not prove the API
 * agrees: `the_screen_and_the_handler_agree_about_the_longest_range` in the Rust reads
 * `MAX_RANGE_DAYS` and `MAX_TREND_DAYS` out of the module itself, which is the half a test in this
 * language cannot do.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  MAX_RANGE_DAYS,
  MAX_TREND_DAYS,
  periodLabel,
  rangeProblem,
  spanDays,
  utcDay,
} from '../../src/lib/analyticsRange';

/** The day the harness pretends it is. Every "in the future" case is relative to this. */
const TODAY = '2026-08-19';

test('a range of one day is one day, and both ends are counted', () => {
  // The `+ 1`, at the only place it can be seen. Without it a single-day range spans zero days,
  // which makes "how did yesterday go" a request for nothing.
  assert.equal(spanDays('2026-08-19', '2026-08-19'), 1);
  assert.equal(spanDays('2026-08-18', '2026-08-19'), 2);
  assert.equal(spanDays('2026-01-01', '2026-03-31'), 90);
});

test('a whole leap year is exactly the cap and a day more is over it', () => {
  // The reason the number is 366 and not 365. A 365 cap refuses `2024-01-01`..`2024-12-31`, which
  // is the most obvious thing anybody will ever ask this parameter for.
  assert.equal(spanDays('2024-01-01', '2024-12-31'), MAX_RANGE_DAYS);
  assert.equal(rangeProblem('2024-01-01', '2024-12-31', TODAY), null);

  assert.equal(spanDays('2024-01-01', '2025-01-01'), MAX_RANGE_DAYS + 1);
  const over = rangeProblem('2024-01-01', '2025-01-01', TODAY);
  assert.ok(over !== null, 'a span one day over the cap was accepted');
  // The sentence carries both numbers, because "too long" without them leaves a person guessing
  // how much to cut.
  assert.match(over, new RegExp(String(MAX_RANGE_DAYS)));
  assert.match(over, new RegExp(String(MAX_RANGE_DAYS + 1)));

  // A non-leap year is a day UNDER the cap, so the cap is not merely "a year".
  assert.equal(spanDays('2025-01-01', '2025-12-31'), 365);
});

test('the trend guard stays strictly above the longest legal range', () => {
  // The chart draws one element per day. A guard at or under the cap turns a range the API happily
  // answers into a chart that stops early and says nothing about it, which is the same shape as a
  // truncated CSV. Asserted in both languages: the Rust reads these two numbers out of the module.
  assert.ok(
    MAX_TREND_DAYS > MAX_RANGE_DAYS,
    `the day guard is ${MAX_TREND_DAYS} and a legal range is ${MAX_RANGE_DAYS} days`,
  );
});

test('an end that has not happened is refused, and today is not one', () => {
  // The boundary in both directions, one day apart. `to === today` is the ordinary request — it is
  // what "the last week" resolves to — so a rule that refuses it refuses the common case.
  assert.equal(rangeProblem('2026-08-01', TODAY, TODAY), null);
  const tomorrow = rangeProblem('2026-08-01', '2026-08-20', TODAY);
  assert.ok(tomorrow !== null, 'a range ending tomorrow was accepted');
  assert.match(tomorrow, /after today/);
});

test('a backwards range is refused and a one-day range is not', () => {
  const backwards = rangeProblem('2026-08-19', '2026-08-18', TODAY);
  assert.ok(backwards !== null, 'a backwards range was accepted');
  assert.match(backwards, /on or before/);
  assert.equal(rangeProblem('2026-08-18', '2026-08-18', TODAY), null);
});

test('half a range is refused from either side, and names the missing half', () => {
  // The handler refuses this too, and for the stated reason: the period's LENGTH decides the
  // comparison period, and there is no honest length for a range with one end.
  for (const [from, to] of [
    ['2026-08-01', ''],
    ['', '2026-08-19'],
    ['', ''],
  ]) {
    const problem = rangeProblem(from, to, TODAY);
    assert.ok(problem !== null, `${JSON.stringify([from, to])} was accepted`);
    assert.match(problem, /both a start and an end/);
  }
});

test('a date that does not exist is refused rather than rolled forward', () => {
  // `new Date('2026-02-31T00:00:00Z')` is 3 March, not an error. A shape test alone therefore
  // accepts 31 February and this module goes on to compute a span for it — and the API, which
  // parses with chrono, refuses it. That divergence is the one this case exists to hold shut.
  assert.equal(spanDays('2026-02-31', '2026-03-05'), null);
  const impossible = rangeProblem('2026-02-31', '2026-03-05', TODAY);
  assert.ok(impossible !== null, '31 February was accepted');
  assert.match(impossible, /start is not a date/);

  // And 29 February in a leap year IS a date, so the rule is not simply refusing anything odd.
  assert.equal(rangeProblem('2024-02-29', '2024-03-05', TODAY), null);
});

test('a value that is not a date at all is refused from either end', () => {
  for (const [from, to, which] of [
    ['last-tuesday', '2026-08-19', /start is not a date/],
    ['2026-08-01', 'whenever', /end is not a date/],
    ['2026-8-1', '2026-08-19', /start is not a date/],
    ['2026-08-01T00:00:00Z', '2026-08-19', /start is not a date/],
  ] as const) {
    const problem = rangeProblem(from, to, TODAY);
    assert.ok(problem !== null, `${from}..${to} was accepted`);
    assert.match(problem, which);
  }
});

test('the problem reported is the first one a person has to fix, not the last', () => {
  // Order matters because the sentence is the whole of what they act on. A range that is both
  // backwards AND longer than the cap has to say "backwards": swapping the ends is the fix, and
  // being told to shorten it sends somebody to shrink a range that was never the problem.
  const both = rangeProblem('2025-01-01', '2020-01-01', TODAY);
  assert.ok(both !== null);
  assert.match(both, /on or before/);

  // And an unreadable end beats a span, because a span it cannot compute is not a span it can
  // refuse.
  const unreadable = rangeProblem('2020-01-01', 'nope', TODAY);
  assert.ok(unreadable !== null);
  assert.match(unreadable, /end is not a date/);
});

test('the newest selectable day is the UTC one, because that is the calendar the API reads', () => {
  // The band this is wrong in is a whole day, and it is a real one: the handler refuses a `to`
  // after today in UTC, and a reader east of UTC has a local today that is already UTC's tomorrow
  // for part of their day. Offering that as the newest date is a 400 on the most ordinary press
  // there is.
  //
  // # Why this test moves the zone, and why the first draft of it was worthless on half the
  // # machines that would ever run it
  //
  // The property under test is "UTC and not local", and those two answers are IDENTICAL on a
  // runner whose own zone is UTC — which most CI is. The negative control that swapped `utcDay`
  // for a local implementation was caught here only because the machine it was first run on
  // happens to sit at UTC-7, and on a UTC runner the same control would have passed silently.
  // That is `docs/FAILURE-MODES.md` §5's rule about the width of the band a control probes,
  // arriving as a property of the ENVIRONMENT rather than of the data, and the finding is about
  // the test rather than about the code.
  //
  // So the zone is set here rather than inherited. Node honours a `process.env.TZ` change for
  // `Date`s constructed afterwards — measured on Node 24.19 rather than assumed — and it is
  // restored in a `finally`, because the rest of this file would otherwise inherit whatever this
  // one test left behind.
  const before = process.env.TZ;
  try {
    process.env.TZ = 'Pacific/Auckland'; // UTC+12, and UTC+13 in the southern summer.
    const instant = new Date('2026-08-19T13:00:00.000Z');

    // The reader's own calendar says the 20th here. The API's says the 19th.
    assert.equal(instant.getDate(), 20, 'the zone did not move, so this test proves nothing');
    assert.equal(utcDay(instant), '2026-08-19');

    // Both sides of the UTC midnight it is placed against, so the answer is the boundary rather
    // than a value near one.
    assert.equal(utcDay(new Date('2026-08-19T23:59:59.999Z')), '2026-08-19');
    assert.equal(utcDay(new Date('2026-08-20T00:00:00.000Z')), '2026-08-20');

    // And the value it produces is the shape the rest of this module parses, which is what makes
    // it usable as `today` and as an input's `max` without a second conversion.
    assert.equal(rangeProblem('2026-08-01', utcDay(instant), TODAY), null);
  } finally {
    if (before === undefined) delete process.env.TZ;
    else process.env.TZ = before;
  }
});

test('a report label is read back as the shape it is, and an unknown shape is left alone', () => {
  // The server writes `28d` for a named window and `2026-04-01..2026-06-30` for a range. "the
  // last" is right for one and reads as nonsense for the other.
  assert.equal(periodLabel('28d'), 'the last 28d');
  assert.equal(periodLabel('7d'), 'the last 7d');
  assert.equal(periodLabel('2026-04-01..2026-06-30'), '2026-04-01 to 2026-06-30');
  // Neither shape: returned untouched rather than dressed as either. A label this screen has never
  // seen is a label a future server wrote, and inventing a preposition for it is how a sentence
  // comes to be false about a period nobody here decided.
  assert.equal(periodLabel('quarter'), 'quarter');
  assert.equal(periodLabel(''), '');
});
