/**
 * The half of `lib/posts.ts` that turns a customer's typed local time into the instant we publish.
 *
 * An audit of `scripts/run-lib-tests.mjs` found that its "what it does NOT cover" list named
 * components, pages, browsers, wiring and the other modules in `src/lib/`, and left out the largest
 * gap inside the one module it does cover: twenty-one of `posts.ts`'s forty-six value exports were
 * untouched by any test, and they are the whole time-and-calendar half. Those are the functions the
 * composer and the calendar run on every schedule, and the consequence of an error in them is
 * heavier than most of what was covered - a post that goes out an hour early is a post that went
 * out at the wrong time to an audience, and there is no undo on a platform.
 *
 * # What is asserted, and why not the Intl output
 *
 * Nothing here restates what `Intl` renders. Two kinds of assertion instead:
 *
 *  - **Round trips.** `toLocalInput(fromLocalInput(text, zone), zone) === text` for every zone and
 *    every wall time in the table, including both sides of four clock changes. A round trip needs
 *    no oracle and it is exactly the journey a scheduled post makes: typed in the form, sent as
 *    UTC, read back into the form when somebody re-opens it.
 *  - **Offsets nobody needs this code to know.** `Europe/London` is UTC+0 in January and UTC+1 in
 *    July; `America/New_York` is UTC-5 and UTC-4; `Asia/Kolkata` is UTC+5:30 all year; British
 *    summer time in 2026 runs from 29 March to 25 October and American from 8 March to 1 November.
 *    Those are facts about the world, so a test that asserts them is not a test that restates the
 *    implementation.
 *
 * The afternoon of a clock change is the case the two-pass design in `fromLocalInput` and
 * `instantFromWallTime` exists for, and it is the one a single-pass version gets wrong. It is a row
 * in the table below rather than a sentence in a comment.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  WEEKDAYS,
  count,
  daysInMonth,
  formatClock,
  formatDayLabel,
  formatStamp,
  fromLocalInput,
  instantFromWallTime,
  isValidTimeZone,
  knownTimeZones,
  monthLabel,
  monthMatrix,
  sameTimeOnDay,
  monthRange,
  shiftMonth,
  toLocalInput,
  todayInZone,
  wallTimeInZone,
} from '../../src/lib/posts';

/**
 * Wall time in a zone, and the UTC instant it is. Every row is a fact about the world.
 *
 * The four `boundary` rows are the afternoon and the small hours around a transition, which is the
 * band a one-pass offset lookup gets wrong. `Asia/Kolkata` is here because a half-hour offset
 * catches an implementation that rounds to the hour, and it never changes, so its rows also say
 * that a zone with no summer time is not given one.
 */
const WALL_TO_UTC = [
  { zone: 'UTC', wall: '2026-01-15T09:00', utc: '2026-01-15T09:00:00Z' },
  { zone: 'Europe/London', wall: '2026-01-15T09:00', utc: '2026-01-15T09:00:00Z' },
  { zone: 'Europe/London', wall: '2026-07-15T09:00', utc: '2026-07-15T08:00:00Z' },
  { zone: 'America/New_York', wall: '2026-01-15T09:00', utc: '2026-01-15T14:00:00Z' },
  { zone: 'America/New_York', wall: '2026-07-15T09:00', utc: '2026-07-15T13:00:00Z' },
  { zone: 'Asia/Kolkata', wall: '2026-01-15T09:00', utc: '2026-01-15T03:30:00Z' },
  { zone: 'Asia/Kolkata', wall: '2026-07-15T09:00', utc: '2026-07-15T03:30:00Z' },
  { zone: 'Australia/Sydney', wall: '2026-01-15T09:00', utc: '2026-01-14T22:00:00Z' },
  // The afternoon of the day the clocks go forward in London: already BST.
  { zone: 'Europe/London', wall: '2026-03-29T14:00', utc: '2026-03-29T13:00:00Z' },
  // Half an hour before the same change: still GMT.
  { zone: 'Europe/London', wall: '2026-03-29T00:30', utc: '2026-03-29T00:30:00Z' },
  // Half an hour before the clocks go back: still BST, so the instant is the day before in UTC.
  { zone: 'Europe/London', wall: '2026-10-25T00:30', utc: '2026-10-24T23:30:00Z' },
  // The afternoon of the American spring change: already EDT.
  { zone: 'America/New_York', wall: '2026-03-08T14:00', utc: '2026-03-08T18:00:00Z' },
  // Half an hour before the American autumn change: still EDT.
  { zone: 'America/New_York', wall: '2026-11-01T00:30', utc: '2026-11-01T04:30:00Z' },
  // The four rows that actually need the second pass, and finding them is the reason this comment
  // is here rather than a sentence saying "both sides of a transition are covered". The first
  // version of this table had thirteen rows, four of them on a transition day, and reverting the
  // second pass in either `fromLocalInput` or `instantFromWallTime` left the whole file GREEN.
  //
  // A single pass reads the offset at the wall time interpreted as UTC. That is the right offset
  // unless the naive reading falls on the other side of the transition from the true instant, and
  // the width of that band is the size of the zone's offset from UTC. London is +1, so its band is
  // one hour wide and it is the hour that does not exist - which every row above stepped around on
  // purpose. New York is -5, so its band is five hours of perfectly ordinary wall clock times that
  // somebody schedules a post in.
  //
  // 03:00 on 8 March is the first minute of EDT; a single pass puts it at 04:00 EDT. 03:00 on
  // 1 November is three hours into EST; a single pass puts it at 02:00 EDT, an hour early on a post
  // that has already gone out by the time anybody looks. Sydney is +10 and +11 across its own two
  // changes, which is the same test from the other side of the equator and the other sign.
  { zone: 'America/New_York', wall: '2026-03-08T03:00', utc: '2026-03-08T07:00:00Z' },
  { zone: 'America/New_York', wall: '2026-11-01T03:00', utc: '2026-11-01T08:00:00Z' },
  { zone: 'Australia/Sydney', wall: '2026-04-05T03:00', utc: '2026-04-04T17:00:00Z' },
  { zone: 'Australia/Sydney', wall: '2026-10-04T03:00', utc: '2026-10-03T16:00:00Z' },
];

test('a wall time in a zone is the UTC instant the world says it is', () => {
  assert.ok(WALL_TO_UTC.length >= 17, `the table collapsed to ${WALL_TO_UTC.length} rows`);
  for (const { zone, wall, utc } of WALL_TO_UTC) {
    assert.equal(fromLocalInput(wall, zone), utc, `${wall} in ${zone}`);
  }
});

test('a day with a clock change in it is 23 or 25 hours long, in both hemispheres', () => {
  // The same wall-clock hour on consecutive days, so this fails on the transition rather than on
  // the arithmetic of any single instant.
  const span = (zone: string, before: string, after: string): number =>
    Date.parse(fromLocalInput(`${after}T14:00`, zone) as string) -
    Date.parse(fromLocalInput(`${before}T14:00`, zone) as string);
  const hours = 60 * 60 * 1000;
  assert.equal(span('Europe/London', '2026-03-28', '2026-03-29'), 23 * hours, 'London forward');
  assert.equal(span('Europe/London', '2026-10-24', '2026-10-25'), 25 * hours, 'London back');
  assert.equal(span('America/New_York', '2026-03-07', '2026-03-08'), 23 * hours, 'New York forward');
  assert.equal(span('America/New_York', '2026-10-31', '2026-11-01'), 25 * hours, 'New York back');
  assert.equal(span('Australia/Sydney', '2026-10-03', '2026-10-04'), 23 * hours, 'Sydney forward');
  assert.equal(span('Australia/Sydney', '2026-04-04', '2026-04-05'), 25 * hours, 'Sydney back');
  assert.equal(span('Asia/Kolkata', '2026-03-28', '2026-03-29'), 24 * hours, 'a zone with no change');
});

test('the second pass is what makes an ordinary hour on a transition day right', () => {
  // The assertion the first version of this file did not have, and the reason it did not: the band
  // a single pass gets wrong is as wide as the zone's offset, so in London it is only the hour that
  // does not exist and in New York it is five hours of times people schedule posts in. Reverting
  // either two-pass loop leaves every London row green and turns these red.
  //
  // Both instants are stated as the offset they are on rather than as a number to check against the
  // code: 03:00 on 8 March is the first minute of EDT, and 03:00 on 1 November is three hours into
  // EST. A single pass answers 04:00 EDT and 02:00 EDT.
  assert.equal(fromLocalInput('2026-03-08T03:00', 'America/New_York'), '2026-03-08T07:00:00Z');
  assert.equal(fromLocalInput('2026-11-01T03:00', 'America/New_York'), '2026-11-01T08:00:00Z');
  const spring = instantFromWallTime('2026-03-08', '03:00', 'America/New_York');
  const autumn = instantFromWallTime('2026-11-01', '03:00', 'America/New_York');
  assert.equal(spring?.toISOString(), '2026-03-08T07:00:00.000Z');
  assert.equal(autumn?.toISOString(), '2026-11-01T08:00:00.000Z');
});

test('what a customer typed is what a customer reads back, in every zone and on both sides of a change', () => {
  // The journey a scheduled post makes: typed into a `datetime-local`, sent as UTC, and read back
  // into the same input when somebody re-opens the post. A drift of an hour anywhere on that path
  // is invisible until it publishes.
  let trips = 0;
  for (const { zone, wall } of WALL_TO_UTC) {
    const utc = fromLocalInput(wall, zone);
    assert.ok(utc !== null, `${wall} in ${zone} did not parse`);
    assert.equal(toLocalInput(utc, zone), wall, `round trip ${wall} in ${zone}`);
    trips += 1;
  }
  for (const zone of ['UTC', 'Europe/Lisbon', 'Asia/Kathmandu', 'Pacific/Chatham', 'America/Sao_Paulo']) {
    for (const wall of ['2026-01-01T00:00', '2026-06-30T23:59', '2026-12-31T12:34']) {
      const utc = fromLocalInput(wall, zone);
      assert.ok(utc !== null, `${wall} in ${zone} did not parse`);
      assert.equal(toLocalInput(utc, zone), wall, `round trip ${wall} in ${zone}`);
      trips += 1;
    }
  }
  assert.ok(trips >= 28, `the round trip table collapsed to ${trips} trips`);
});

test('an hour that happens twice still reads back as the hour that was typed', () => {
  // 01:30 on 2026-10-25 in London happens twice. Either instant is a defensible answer and the
  // customer typed one thing, so what must hold is that they read back what they typed rather than
  // 00:30 or 02:30. The same test over the hour that does not exist at all is below.
  const ambiguous = fromLocalInput('2026-10-25T01:30', 'Europe/London');
  assert.ok(ambiguous !== null);
  assert.equal(toLocalInput(ambiguous, 'Europe/London'), '2026-10-25T01:30');
});

test('an hour that never happens resolves to a real instant rather than to nothing', () => {
  // 01:30 on 2026-03-29 in London does not exist: the clocks go from 01:00 to 02:00. A form that
  // returned null here would refuse a time the customer can pick from its own picker, and one that
  // returned the naive UTC reading would schedule an hour out. What it must do is land on a real
  // instant, which is what this asserts: the answer parses, and re-reading it gives a wall time
  // inside the hour on either side.
  const gap = fromLocalInput('2026-03-29T01:30', 'Europe/London');
  assert.ok(gap !== null, 'a time the picker offers came back as unparseable');
  assert.ok(Number.isFinite(Date.parse(gap)), 'the answer is not an instant');
  const readBack = toLocalInput(gap, 'Europe/London');
  assert.ok(
    ['2026-03-29T00:30', '2026-03-29T01:30', '2026-03-29T02:30'].includes(readBack),
    `a nonexistent wall time landed at ${readBack}`,
  );
});

test('the two spellings of this rule agree, because they are two spellings of one rule', () => {
  // `fromLocalInput` takes the input's own text and `instantFromWallTime` takes a date and a time
  // from the calendar's cell. Two copies of a rule is how the predicates in this same file came to
  // disagree, so the agreement is asserted rather than assumed.
  for (const { zone, wall, utc } of WALL_TO_UTC) {
    const [date, time] = wall.split('T');
    const instant = instantFromWallTime(date, time, zone);
    assert.ok(instant !== null, `${wall} in ${zone}`);
    assert.equal(instant.toISOString().replace(/\.\d{3}Z$/, 'Z'), utc, `instantFromWallTime ${wall} in ${zone}`);
  }
});

test('an instant reads back into the date and time a form prefills with', () => {
  for (const { zone, wall, utc } of WALL_TO_UTC) {
    const [date, time] = wall.split('T');
    assert.deepEqual(wallTimeInZone(new Date(utc), zone), { date, time }, `${utc} in ${zone}`);
  }
  // Midnight is the case some ICU builds render as hour 24 of the previous day, which would put a
  // post a day early in the form. Asserted in three zones so a build that does it is caught here.
  for (const zone of ['UTC', 'Europe/London', 'Asia/Tokyo']) {
    const midnight = fromLocalInput('2026-05-04T00:00', zone) as string;
    assert.deepEqual(wallTimeInZone(new Date(midnight), zone), { date: '2026-05-04', time: '00:00' }, zone);
  }
});

test('text that is not a time is refused rather than guessed at', () => {
  for (const bad of ['', 'tomorrow', '2026-05-04', '2026-05-04T09', '2026-5-4T09:00', '2026-05-04 09:00', '2026-05-04T09:00:00', 'x2026-05-04T09:00']) {
    assert.equal(fromLocalInput(bad, 'UTC'), null, JSON.stringify(bad));
  }
  assert.equal(toLocalInput(null, 'UTC'), '');
  assert.equal(toLocalInput('not an instant', 'UTC'), '');
});

test('a zone the runtime does not know falls back to UTC rather than throwing', () => {
  // A stored workspace timezone is a string the API sent and this code has to render something for
  // it. Throwing inside a calendar cell blanks the screen; answering in UTC is wrong by an offset
  // and legible, and the workspace settings screen is where the zone gets corrected.
  for (const bad of ['', 'Mars/Olympus', 'GMT+1', 'Europe/Nowhere']) {
    assert.equal(isValidTimeZone(bad), false, JSON.stringify(bad));
    assert.equal(fromLocalInput('2026-01-15T09:00', bad), '2026-01-15T09:00:00Z', `fromLocalInput in ${bad}`);
    assert.equal(toLocalInput('2026-01-15T09:00:00Z', bad), '2026-01-15T09:00', `toLocalInput in ${bad}`);
  }
  for (const good of ['UTC', 'Europe/London', 'Asia/Kolkata', 'Australia/Sydney']) {
    assert.equal(isValidTimeZone(good), true, good);
  }
});

test('the zone list a picker draws is never empty and always carries the one it falls back to', () => {
  const zones = knownTimeZones();
  assert.ok(zones.length >= 13, `the zone list collapsed to ${zones.length}`);
  assert.ok(zones.includes('UTC'), 'the fallback zone is not offered');
  assert.equal(new Set(zones).size, zones.length, 'the list repeats a zone');
  for (const zone of zones.slice(0, 40)) assert.equal(isValidTimeZone(zone), true, zone);
});

// ─────────────────────────── what a reader is shown ───────────────────────────

test('the same instant is printed in the zone it is asked for, not the one the browser is in', () => {
  // The reason every one of these takes a zone. A workspace in Lisbon and a reader in Sydney are
  // looking at the same post and must see the workspace's time, or a schedule cannot be discussed.
  const instant = '2026-07-15T08:00:00Z';
  assert.equal(formatClock(instant, 'Europe/London'), '09:00');
  assert.equal(formatClock(instant, 'UTC'), '08:00');
  assert.equal(formatClock(instant, 'Asia/Kolkata'), '13:30');
  assert.notEqual(formatDayLabel('2026-07-15T23:00:00Z', 'UTC'), formatDayLabel('2026-07-15T23:00:00Z', 'Asia/Tokyo'));
});

test('a stamp names the zone it is printed in, because the number alone is not a reading', () => {
  const stamp = formatStamp('2026-07-15T08:00:00Z', 'Europe/London') as string;
  assert.ok(stamp !== null);
  assert.ok(stamp.includes('2026'), `no year in ${JSON.stringify(stamp)}`);
  assert.ok(stamp.includes('09:00'), `not the London clock in ${JSON.stringify(stamp)}`);
  assert.ok(/GMT|UTC|BST|\+/.test(stamp), `no zone named in ${JSON.stringify(stamp)}`);
  assert.notEqual(stamp, formatStamp('2026-07-15T08:00:00Z', 'Asia/Tokyo'));
});

test('nothing is printed for an instant there is not one of', () => {
  for (const printer of [formatClock, formatDayLabel, formatStamp]) {
    assert.equal(printer(null, 'UTC'), null);
    assert.equal(printer('', 'UTC'), null);
    assert.equal(printer('whenever', 'UTC'), null);
  }
});

test('today in a zone is a date, and it is the zone that decides which one', () => {
  const today = todayInZone('UTC');
  assert.ok(/^\d{4}-\d{2}-\d{2}$/.test(today), today);
  // Two zones a day apart for part of every day. Whichever way round it falls, the answer is a
  // date in both and they are at most one day apart, which is the property a calendar's "today"
  // highlight rests on.
  const east = Date.parse(`${todayInZone('Pacific/Kiritimati')}T00:00:00Z`);
  const west = Date.parse(`${todayInZone('Pacific/Niue')}T00:00:00Z`);
  assert.ok(east - west >= 0 && east - west <= 2 * 86400000, `${east} vs ${west}`);
});

// ─────────────────────────────── the month grid ───────────────────────────────

test('a month has the days it has, including the February a leap year adds one to', () => {
  assert.equal(daysInMonth(2026, 0), 31);
  assert.equal(daysInMonth(2026, 1), 28);
  assert.equal(daysInMonth(2024, 1), 29, 'a leap year');
  assert.equal(daysInMonth(2000, 1), 29, 'a century divisible by 400 is a leap year');
  assert.equal(daysInMonth(1900, 1), 28, 'a century that is not is not');
  assert.equal(daysInMonth(2026, 3), 30);
  assert.equal(daysInMonth(2026, 11), 31);
});

test('a month costs one calendar request, and the range covers the whole of it', () => {
  assert.deepEqual(monthRange(2026, 1), { from: '2026-02-01', to: '2026-02-28' });
  assert.deepEqual(monthRange(2024, 1), { from: '2024-02-01', to: '2024-02-29' });
  assert.deepEqual(monthRange(2026, 11), { from: '2026-12-01', to: '2026-12-31' });
  for (let month = 0; month < 12; month += 1) {
    const { from, to } = monthRange(2026, month);
    assert.ok(from < to, `${from}..${to}`);
    assert.equal(to.slice(8), String(daysInMonth(2026, month)).padStart(2, '0'), `${month}`);
  }
});

test('the grid is weeks of seven, Monday first, with every day of the month once and in order', () => {
  let checked = 0;
  for (let year = 2024; year <= 2027; year += 1) {
    for (let month = 0; month < 12; month += 1) {
      const weeks = monthMatrix(year, month);
      for (const week of weeks) assert.equal(week.length, 7, `${year}-${month} has a short week`);
      const days = weeks.flat().filter((cell): cell is string => cell !== null);
      assert.equal(days.length, daysInMonth(year, month), `${year}-${month} is missing a day`);
      assert.deepEqual(days, days.slice().sort(), `${year}-${month} is out of order`);
      assert.equal(new Set(days).size, days.length, `${year}-${month} repeats a day`);
      // Monday first: the first day of the month sits at the column its weekday says it does.
      const first = new Date(Date.UTC(year, month, 1));
      const column = weeks[0].indexOf(days[0]);
      assert.equal(column, (first.getUTCDay() + 6) % 7, `${year}-${month} starts in the wrong column`);
      checked += 1;
    }
  }
  assert.ok(checked >= 48, `the sweep collapsed to ${checked} months`);
});

test('the grid header is seven days starting on the one the grid starts on', () => {
  assert.equal(WEEKDAYS.length, 7);
  assert.equal(new Set(WEEKDAYS.map((day) => day.long)).size, 7, 'two columns share a name');
  assert.equal(WEEKDAYS[0].long, 'Monday');
  assert.equal(WEEKDAYS[6].long, 'Sunday');
  for (const day of WEEKDAYS) {
    assert.ok(day.short.length > 0 && day.long.length > 0, JSON.stringify(day));
    assert.ok(day.short.length <= day.long.length, JSON.stringify(day));
  }
});

test('stepping a month lands in the next one, and December steps into the next year', () => {
  assert.deepEqual(shiftMonth(2026, 0, 1), { year: 2026, month: 1 });
  assert.deepEqual(shiftMonth(2026, 11, 1), { year: 2027, month: 0 });
  assert.deepEqual(shiftMonth(2026, 0, -1), { year: 2025, month: 11 });
  assert.deepEqual(shiftMonth(2026, 5, 12), { year: 2027, month: 5 });
  // Twelve steps forward and twelve back is where it started, in both directions, from every month.
  for (let month = 0; month < 12; month += 1) {
    let at = { year: 2026, month };
    for (let i = 0; i < 12; i += 1) at = shiftMonth(at.year, at.month, 1);
    assert.deepEqual(at, { year: 2027, month }, `forward from ${month}`);
    for (let i = 0; i < 12; i += 1) at = shiftMonth(at.year, at.month, -1);
    assert.deepEqual(at, { year: 2026, month }, `and back to ${month}`);
  }
});

test('a month heading names the month and the year, and no two months in a year share one', () => {
  const labels = Array.from({ length: 12 }, (_, month) => monthLabel(2026, month));
  assert.equal(new Set(labels).size, 12, 'two months share a heading');
  for (const label of labels) {
    assert.ok(label.includes('2026'), label);
    assert.equal(label, label.trim(), label);
    assert.ok(!/\s{2,}/.test(label), `a run of whitespace in ${JSON.stringify(label)}`);
  }
  assert.notEqual(monthLabel(2026, 0), monthLabel(2027, 0), 'the year is not in the heading');
});

test('a count is grouped and never abbreviated, because analytics are counts', () => {
  assert.equal(count(0), '0');
  assert.equal(count(999), '999');
  assert.equal(count(4820), '4,820');
  assert.equal(count(1234567), '1,234,567');
  assert.ok(!/[kKmM]/.test(count(1500)), 'a count was abbreviated');
});

test('a dragged post keeps its local time on the new day, across a DST change', () => {
  // 09:30 in Lisbon on 2026-03-27 (UTC+0) moved to 2026-03-30 (UTC+1) stays 09:30 local.
  assert.equal(sameTimeOnDay('2026-03-27T09:30:00Z', '2026-03-30', 'Europe/Lisbon'), '2026-03-30T08:30:00Z');
  assert.equal(sameTimeOnDay('2026-06-01T15:00:00Z', '2026-06-03', 'UTC'), '2026-06-03T15:00:00Z');
  assert.equal(sameTimeOnDay('not a time', '2026-06-03', 'UTC'), null);
});
