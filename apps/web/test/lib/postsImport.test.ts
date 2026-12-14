/**
 * The browser's half of the bulk import, and the seam it rests on.
 *
 * `lib/postsImport.ts` deliberately contains no CSV parser: the endpoint owns that, and a second
 * reader of one file is two answers about how many rows it has. What is left is small and all of it
 * is load-bearing, because each piece is the only thing standing between a customer and a wrong
 * sentence about a hundred posts:
 *
 *  - **The rejection reader** consumes a published text format. If it silently returned nothing,
 *    the screen would show "your file was refused" and not one of the lines that were wrong, which
 *    is the exact failure the endpoint's all-or-nothing rule was chosen to avoid.
 *  - **The local refusals** are the two the browser may answer without re-implementing the API. A
 *    refusal that is too eager rejects a legal file; one that is too slack sends a body the far
 *    side drops.
 *  - **`createdAnything`** is what decides whether the screen says posts exist. It reads the ids
 *    the API returned rather than the flag the screen sent, which is the difference between
 *    reporting what happened and reporting what was asked for.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  IMPORT_MAX_BYTES,
  IMPORT_MAX_KIB,
  createdAnything,
  fileRefusal,
  importBody,
  importKey,
  readImportReport,
  rejectedRows,
  rejectionHeadline,
} from '../../src/lib/postsImport';
import type { ImportRequest } from '../../src/lib/postsImport';

/** A refusal shaped exactly as `ApiError::ImportRejected` renders one. */
const REFUSAL = [
  '2 of 4 rows in this file are not valid, so nothing was imported. Fix them and upload the file again.',
  'line 3: `caption` is empty. Every imported row needs one, because a blank row in a file and a post somebody meant to publish without words are the same thing to a reader',
  'line 5: `scheduledTime` must be in the future.',
].join('\n');

test('every rejected row is read back, in the order the API named them', () => {
  const rows = rejectedRows(REFUSAL);
  assert.equal(rows.length, 2);
  assert.deepEqual(
    rows.map((row) => row.line),
    [3, 5],
  );
  assert.match(rows[0].reason, /`caption` is empty/);
  assert.equal(rows[1].reason, '`scheduledTime` must be in the future.');
});

test('the headline is the sentence about the file, without the rows under it', () => {
  assert.equal(
    rejectionHeadline(REFUSAL),
    '2 of 4 rows in this file are not valid, so nothing was imported. Fix them and upload the file again.',
  );
});

/**
 * The whole-file refusals, which carry no rows at all.
 *
 * An unknown column, an empty body, a file over the ceiling: each is one sentence about the file.
 * The reader must answer "no rows" rather than inventing one, because the screen renders the raw
 * message in that case and a fabricated row would put a line number on a fault that has none.
 */
test('a refusal about the file as a whole yields no rows and keeps its whole message', () => {
  const whole =
    'The header names a column this endpoint does not have. The columns are caption, videoUrl, scheduledTime and hashtags; order is free and the last two are optional.';
  assert.deepEqual(rejectedRows(whole), []);
  assert.equal(rejectionHeadline(whole), whole);
});

/**
 * The anchor, which is the one property that stops the reader inventing rows.
 *
 * A reason is a sentence, and a sentence can contain anything — including the words a rejection
 * line starts with. Unanchored, this reason would be split into a second row numbered 4 carrying
 * half of the first row's text, and the screen would point a customer at a line that is fine.
 */
test('the words "line 4:" inside a reason do not become a second row', () => {
  const rows = rejectedRows('line 2: this row has a different number of columns from the header, as line 4: does');
  assert.equal(rows.length, 1);
  assert.equal(rows[0].line, 2);
  assert.match(rows[0].reason, /as line 4: does$/);
});

test('a line number that is not a position in a file is dropped rather than rendered', () => {
  assert.deepEqual(rejectedRows('line 0: nothing is at line zero'), []);
  assert.deepEqual(rejectedRows('line 99999999999999999999: past exactness'), []);
});

test('an empty file is refused locally, by name', () => {
  assert.match(String(fileRefusal('')), /empty/);
  assert.match(String(fileRefusal('   \n  \n')), /empty/);
  assert.equal(fileRefusal('caption,videoUrl\nHello,https://cdn.example/v.mp4\n'), null);
});

/**
 * The size refusal is on bytes, and this is the row that proves it.
 *
 * A file of multi-byte captions has three times as many bytes as characters, so a ceiling applied
 * to `text.length` would pass a file three times over the limit — and the customer would learn
 * that at the far end of an upload rather than at the file picker. The band this is wrong in is as
 * wide as the ratio, so the row is placed inside it rather than near it: this string is under the
 * ceiling by characters and over it by bytes.
 */
test('the size ceiling counts bytes, not characters', () => {
  const multibyte = 'あ'.repeat(IMPORT_MAX_BYTES / 2);
  assert.ok(multibyte.length < IMPORT_MAX_BYTES, 'the fixture must be under the ceiling by length');
  assert.ok(new TextEncoder().encode(multibyte).length > IMPORT_MAX_BYTES, 'and over it by bytes');
  assert.match(String(fileRefusal(multibyte)), new RegExp(`${IMPORT_MAX_KIB} KB`));
});

test('a file exactly at the ceiling is accepted and one byte over is not', () => {
  const at = 'a'.repeat(IMPORT_MAX_BYTES);
  assert.equal(fileRefusal(at), null);
  assert.match(String(fileRefusal(`${at}a`)), /Split it/);
});

test('the report is read as the API answered it', () => {
  const report = readImportReport({
    validateOnly: false,
    rows: 2,
    imported: 2,
    schedule: 'draft',
    timezone: 'Europe/Lisbon',
    posts: [
      { line: 2, scheduledTime: '2026-09-01T14:00:00Z', id: 'a', status: 'draft' },
      { line: 3, scheduledTime: null, id: 'b', status: 'draft' },
    ],
  });
  assert.ok(report);
  assert.equal(report.imported, 2);
  assert.equal(report.timezone, 'Europe/Lisbon');
  assert.equal(report.posts[1].scheduledTime, null);
  assert.equal(report.posts[0].id, 'a');
});

/**
 * The screen's claim about what exists is read off the ids and not off the request.
 *
 * A validation answers `imported: 0` and entries with no `id`. If `createdAnything` read
 * `validateOnly` instead, a screen would be reporting the flag it sent back to itself — and the
 * day the API answered something else, it would go on saying what it had asked for.
 */
test('what exists is read off the ids the API returned, never off the flag the screen sent', () => {
  const validated = readImportReport({
    validateOnly: true,
    rows: 2,
    imported: 0,
    schedule: 'draft',
    timezone: 'UTC',
    posts: [
      { line: 2, scheduledTime: '2026-09-01T14:00:00Z' },
      { line: 3, scheduledTime: '2026-09-02T14:00:00Z' },
    ],
  });
  assert.ok(validated);
  assert.equal(createdAnything(validated), false);

  // The case that separates the two readings: the caller asked for a validation and the API
  // answered with ids. Whatever that would mean, the honest screen says the posts exist.
  const disagreeing = readImportReport({
    validateOnly: true,
    rows: 1,
    imported: 1,
    schedule: 'draft',
    timezone: 'UTC',
    posts: [{ line: 2, scheduledTime: null, id: 'a', status: 'draft' }],
  });
  assert.ok(disagreeing);
  assert.equal(createdAnything(disagreeing), true);
});

test('a report that is not an object is null rather than an empty screen', () => {
  assert.equal(readImportReport(null), null);
  assert.equal(readImportReport('nope'), null);
  const bare = readImportReport({});
  assert.ok(bare);
  assert.equal(bare.rows, 0);
  assert.equal(bare.imported, 0);
  assert.deepEqual(bare.posts, []);
});

test('an entry with no line number is dropped rather than rendered at NaN', () => {
  const report = readImportReport({ posts: [{ scheduledTime: null }, { line: 4, scheduledTime: null }] });
  assert.ok(report);
  assert.equal(report.posts.length, 1);
  assert.equal(report.posts[0].line, 4);
});

// ── the body, asserted by value ───────────────────────────────────────────

/** A request with everything filled in, so each test below changes exactly one thing. */
function request(over: Partial<ImportRequest> = {}): ImportRequest {
  return {
    csv: 'caption,videoUrl\nHello,https://cdn.example/v.mp4\n',
    accounts: ['acc-1'],
    schedule: 'draft',
    timezone: 'Europe/Lisbon',
    declarations: null,
    validateOnly: false,
    workspaceId: null,
    ...over,
  };
}

/**
 * The assertion this whole module exists for.
 *
 * The composer shipped the version of this defect where the control reached the statement and the
 * value was wrong — `saveAsDraft ? 'asap' : schedule` — and a post somebody ticked a box to hold
 * went out immediately. Here the same slip is a hundred posts. So it is asserted one input at a
 * time, by value, in both directions: what the customer picked is what goes on the wire, and the
 * body cannot say `scheduled` unless `scheduled` was picked.
 */
test('the schedule on the wire is the one the customer picked, in both directions', () => {
  assert.equal(importBody(request({ schedule: 'draft' })).schedule, 'draft');
  assert.equal(importBody(request({ schedule: 'scheduled' })).schedule, 'scheduled');
});

test('the timezone on the wire is the one the customer picked', () => {
  assert.equal(importBody(request({ timezone: 'America/New_York' })).timezone, 'America/New_York');
  // Never defaulted here. A zone this function invented would be a zone nobody chose, applied to
  // every row of the file at once.
  assert.equal(importBody(request({ timezone: 'UTC' })).timezone, 'UTC');
});

test('accounts go under the ViceVox key and an account named twice is one target', () => {
  const body = importBody(request({ accounts: ['a', 'b', 'c', 'a'] }));
  assert.deepEqual(body.selectedAccounts, { vicevox: ['a', 'b', 'c'] });
  assert.deepEqual(importBody(request({ accounts: [] })).selectedAccounts, {});
});

/**
 * A documented default is shown and never sent — the rule both CLIs already keep.
 *
 * `validateOnly: false` in the body would change the derived idempotency key and pin a default the
 * API is free to move, and it would put the word "validate" in the body of the call that writes a
 * hundred posts, which is the last body anybody should have to read twice.
 */
test('validateOnly is on the wire only when it is true', () => {
  assert.equal('validateOnly' in importBody(request({ validateOnly: false })), false);
  assert.equal(importBody(request({ validateOnly: true })).validateOnly, true);
});

test('declarations are sent when stated and the key is absent when nothing is', () => {
  assert.equal('declarations' in importBody(request({ declarations: null })), false);
  assert.deepEqual(importBody(request({ declarations: { madeForKids: false } })).declarations, {
    madeForKids: false,
  });
});

/**
 * The brand, and the reason this test exists rather than being obvious.
 *
 * The import screen shipped on 2026-08-19 sending the selected workspace as `?workspaceId=` on the
 * URL, through the same `withWorkspace` helper every GET on that screen uses. `POST /posts/import`
 * has no `Query` extractor: `import_inner` reads `body.workspace_id` and nothing else. So one click
 * on the brand switcher made the screen answer `404 That does not exist.` — the chosen account is
 * not in the default workspace — or, worse and quieter, filed a hundred posts in the default brand
 * while the customer was looking at another one.
 *
 * Asserted on the value SENT, in both directions, because the two directions mean different things:
 * an id present pins the brand, and null must be ABSENT rather than sent as null, since a null in
 * the body is a value the endpoint would have to have an opinion about and `common::workspace`'s
 * opinion about an absent field — the team's current default — is the one the switcher means.
 */
test('the workspace the customer is looking at is on the wire, in the body', () => {
  assert.equal(importBody(request({ workspaceId: 'ws-elsewhere' })).workspaceId, 'ws-elsewhere');
  // Not `workspaceId: null`, not `workspaceId: undefined`: absent.
  assert.equal('workspaceId' in importBody(request({ workspaceId: null })), false);
});

test('the file reaches the wire byte for byte', () => {
  // Not trimmed, not normalised, not re-encoded. A leading blank line is a header row the endpoint
  // refuses by name, and trimming it here would promote row two to the header and import a file
  // the customer did not upload.
  const csv = '\ncaption,videoUrl\r\n"He said ""go"", then left",https://cdn.example/v.mp4\r\n';
  assert.equal(importBody(request({ csv })).csv, csv);
});

// ── the key, which is what stops a second hundred posts ───────────────────

/** A minter that counts its presses, so "was a new key minted" is a value rather than a guess. */
function counter() {
  let n = 0;
  return {
    mint: () => `key-${(n += 1)}`,
    get presses() {
      return n;
    },
  };
}

/**
 * The defect this exists for is a double press, and it is not hypothetical: this is the longest
 * call the API serves, so pressing Import again while the first is still in flight is the ordinary
 * thing a person does. A fresh key each time makes that a genuine second import.
 */
test('the same body reuses its key, so a second press replays instead of importing again', () => {
  const mint = counter();
  const body = importBody(request());
  const first = importKey(null, body, mint.mint);
  const second = importKey(first, importBody(request()), mint.mint);
  assert.equal(mint.presses, 1, 'a second key was minted for an unchanged body');
  assert.equal(second, first);
  assert.equal(second?.key, 'key-1');
});

/**
 * The other end, one input at a time. A key held across an edit would be a `409`: the API refuses
 * the same key with a different body by design, so reusing one here would turn a corrected file
 * into an error instead of an import.
 */
test('every field that changes the body mints a new key', () => {
  const changes: Partial<ImportRequest>[] = [
    { csv: 'caption,videoUrl\nDifferent,https://cdn.example/v.mp4\n' },
    { accounts: ['acc-9'] },
    { schedule: 'scheduled' },
    { timezone: 'America/New_York' },
    { declarations: { madeForKids: false } },
    // The brand is part of the request and so part of the key. Replaying one brand's receipt into
    // another would be a worse defect than the double press the key exists to stop.
    { workspaceId: 'ws-elsewhere' },
  ];
  for (const change of changes) {
    const mint = counter();
    const first = importKey(null, importBody(request()), mint.mint);
    const next = importKey(first, importBody(request(change)), mint.mint);
    assert.equal(mint.presses, 2, `changing ${Object.keys(change)[0]} reused the key`);
    assert.notEqual(next?.key, first?.key);
  }
});

test('a browser with no randomUUID carries no key rather than an empty one', () => {
  assert.equal(importKey(null, importBody(request()), () => null), null);
});
