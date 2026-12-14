/**
 * The fourth control, and the one whose refusal a human reads afterwards.
 *
 * `SET_APPROVAL` in `crates/db/src/posts.rs` carries `NO_TARGET_HAS_STARTED` exactly as
 * `CANCEL_POST`, `RESCHEDULE` and `EDIT_TEXT` do, and `lib/approvals.ts` read the post status
 * alone. A reviewer pressing **Reject** on a post whose upload was already in flight passed every
 * check `decide()` makes, reached the statement, matched no row, and was answered
 * *"Somebody else decided this post first. Reload it and look at what they said."* - which is
 * `approval_conflict`'s mapping of `NotFound` in `apps/api/src/routes/v1/posts.rs`, and which
 * nobody had done.
 *
 * The predicate has been widened. Nothing executed it: `/app/approvals` is a `.tsx` and no gate in
 * this repository runs a line of one, so the widening shipped on a reading. This file is what makes
 * it a measurement, and it is the file `scripts/run-lib-tests.mjs` names when it says the runner
 * covers more than one module.
 *
 * Everything here goes through `readApproval`, never through an `ApprovalReading` literal. A
 * fixture built by hand is `docs/FAILURE-MODES.md` §1's sharpest form - the test as the only caller
 * that ever supplies real data - and this module's whole job is telling three payload shapes apart.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  APPROVAL_UNKNOWN,
  APPROVAL_WORD,
  approvalState,
  approvalWord,
  decisionBlockedReason,
  decisionEndpoint,
  decisionsFor,
  isApprovalState,
  isSeatRefusal,
  isStaleDecision,
  isUndecided,
  reasonLength,
  readApproval,
  seatPowers,
} from '../../src/lib/approvals';
import type { ApprovalReading } from '../../src/lib/approvals';
import { cancellable, editable, movable, parsePost } from '../../src/lib/posts';
import type { TargetStatusRow } from '../../src/lib/targets';
import { assertLabel, assertSentence, keys } from '../helpers';

/** Every post status the API can send, written out for the reason `posts.status.test.ts` gives. */
const POST_STATUSES = [
  'draft',
  'scheduled',
  'publishing',
  'posted',
  'partial',
  'completed',
  'failed',
  'cancelled',
];

/** The three the approval column can hold. */
const APPROVAL_STATES = ['pending', 'approved', 'rejected'];

/** A reading as the listing payload produces one. Through the real reader, always. */
const reading = (approvalStatus: unknown): ApprovalReading => readApproval({ approvalStatus });

const rows = (...statuses: string[]): readonly TargetStatusRow[] =>
  statuses.map((status) => ({ status }));

/** Nothing has been handed to a platform. The ordinary queue row. */
const WAITING = rows('scheduled', 'scheduled');

/** The row that reads `scheduled` while TikTok already has the video. */
const STARTED = rows('publishing', 'scheduled');

// ────────────────────────── reading a payload ──────────────────────────

test('the three payload shapes that carry approval are all read, and the one that does not is not', () => {
  // `GET /posts` at the top level, `GET /posts/{id}` nested, the reviewer's projection with its two
  // extra fields, and `GET /calendar` which carries none of them.
  assert.deepEqual(readApproval({ approvalStatus: 'pending' }), {
    known: true,
    state: 'pending',
    decidedAt: null,
    decidedBy: null,
    note: null,
    reviewLinkId: null,
  });
  assert.equal(approvalState(readApproval({ approval: { status: 'rejected' } })), 'rejected');
  assert.equal(approvalState(readApproval({ approvalStatus: 'approved', decidedAt: '2026-08-18T09:00:00Z' })), 'approved');
  assert.deepEqual(readApproval({ id: 'post_01', status: 'scheduled' }), APPROVAL_UNKNOWN);
});

test('a field present and null is a different reading from a field that is not there', () => {
  // The distinction this module exists for, and the one `payload.approval ?? fallback` collapses.
  // Present and null is the API saying nobody was asked, which is a fact about the post. Absent is
  // a fact about the projection, and a screen that confuses them tells a customer their post needs
  // no approval because the endpoint it read does not mention approval.
  const asked = readApproval({ approval: null });
  assert.deepEqual(asked, { known: true, state: null });
  assert.equal(asked.known, true);
  const silent = readApproval({});
  assert.equal(silent.known, false);
  assert.equal(approvalState(asked), approvalState(silent), 'both answer null for the state');
  assert.notDeepEqual(asked, silent, 'and the readings are not the same reading');
});

test('a value this version does not recognise is unknown, never nobody-was-asked', () => {
  // The single wrong sentence this module exists to prevent, reached by the back door: falling back
  // to `state: null` would have every screen say "nothing was asked of this" about a post whose
  // real state nobody read.
  for (const unparsed of ['PENDING', 'waiting', '', 'pending ', 3, true, [], {}]) {
    const seen = readApproval({ approvalStatus: unparsed });
    assert.equal(seen.known, false, `approvalStatus ${JSON.stringify(unparsed)} was read as an answer`);
  }
  assert.equal(readApproval({ approval: { status: 'waiting' } }).known, false);
  assert.equal(readApproval({ approval: 7 }).known, false);
});

test('isApprovalState accepts exactly the three the column holds', () => {
  const accepted = [...APPROVAL_STATES, 'PENDING', 'waiting', 'none', ''].filter(isApprovalState);
  assert.deepEqual(accepted, APPROVAL_STATES);
});

test('every approval state carries a label a badge fits and a sentence that explains it', () => {
  assert.deepEqual(keys(APPROVAL_WORD), APPROVAL_STATES.slice().sort());
  for (const state of APPROVAL_STATES) {
    const word = APPROVAL_WORD[state as 'pending'];
    assertLabel(word.label.split(' ').slice(0, 2).join(' '), `${state} label`);
    assertSentence(word.meaning, `${state} meaning`);
  }
  const labels = APPROVAL_STATES.map((state) => APPROVAL_WORD[state as 'pending'].label);
  assert.equal(new Set(labels).size, labels.length, 'two states share a word');
  const meanings = APPROVAL_STATES.map((state) => APPROVAL_WORD[state as 'pending'].meaning);
  assert.equal(new Set(meanings).size, meanings.length, 'two states share an explanation');
});

test('approvalWord answers for every state and stays silent where there is nothing to badge', () => {
  for (const state of APPROVAL_STATES) {
    assert.equal(approvalWord(reading(state))?.label, APPROVAL_WORD[state as 'pending'].label);
  }
  assert.equal(approvalWord(readApproval({ approval: null })), null);
  assert.equal(approvalWord(APPROVAL_UNKNOWN), null);
});

test('the queue waits on pending and rejected, and on nothing else', () => {
  const waiting = APPROVAL_STATES.filter((state) => isUndecided(reading(state)));
  assert.deepEqual(waiting, ['pending', 'rejected']);
  assert.equal(isUndecided(readApproval({ approval: null })), false);
  assert.equal(isUndecided(APPROVAL_UNKNOWN), false);
});

// ────────────────────── the control the target rows decide ──────────────────────

test('a started account closes the decision, which is the clause SET_APPROVAL carries', () => {
  // The defect this file was written from, as one minimal pair. Both posts read `scheduled` with a
  // `pending` approval, so every status check `decide()` makes passes for both; they differ only in
  // one target row, which is the column the statement's `not exists` reads and the screen did not.
  const open = reading('pending');
  assert.deepEqual(
    decisionsFor(open, 'scheduled', WAITING).map((control) => control.decision),
    ['approve', 'reject'],
    'the ordinary queue row offers both decisions',
  );
  assert.equal(decisionBlockedReason(open, 'scheduled', WAITING), null, 'and says nothing instead');

  assert.deepEqual(decisionsFor(open, 'scheduled', STARTED), [], 'one uploading account, no decision');
  assertSentence(
    decisionBlockedReason(open, 'scheduled', STARTED),
    'decisionBlockedReason(pending, scheduled, one target publishing)',
  );
});

test('an unknown target word closes it too, so a status the API adds tomorrow fails closed', () => {
  for (const started of ['publishing', 'posted', 'partial', 'completed', 'failed', 'cancelled', 'uploading']) {
    assert.deepEqual(
      decisionsFor(reading('pending'), 'scheduled', rows(started, 'scheduled')),
      [],
      `a ${started} target left a decision live`,
    );
  }
  for (const open of ['draft', 'scheduled']) {
    assert.equal(decisionsFor(reading('pending'), 'scheduled', rows(open, open)).length, 2, open);
  }
});

test('all four statements agree about one post, because all four carry the same clause', () => {
  // The property the three predicates in `posts.ts` assert among themselves, extended to the fourth
  // statement. One post, four controls, one answer: this is the assertion that fails if a widening
  // is ever done to three of them again.
  const post = parsePost({
    id: 'post_01',
    status: 'scheduled',
    approvalStatus: 'pending',
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'publishing' },
      { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
    ],
  });
  assert.ok(post !== null);
  const live: ReadonlyArray<readonly [string, boolean]> = [
    ['cancellable', cancellable(post)],
    ['movable', movable(post)],
    ['editable', editable(post)],
    ['decidable', decisionsFor(post.approval, post.status, post.targets).length > 0],
  ];
  assert.deepEqual(
    live.filter(([, on]) => on).map(([name]) => name),
    [],
    'a control is live over an account already uploading. Four SQL statements refuse this post with the same `not exists` over post_targets.',
  );
});

test('a post carrying no target rows keeps the status rule alone, as the SQL does', () => {
  // `not exists` over no rows is true. `GET /calendar` carries no targets, so this is the shape a
  // month view hands every one of these functions.
  assert.equal(decisionsFor(reading('pending'), 'scheduled', []).length, 2);
  assert.equal(decisionBlockedReason(reading('pending'), 'scheduled', []), null);
});

// ────────────────────── a reason for every refusal ──────────────────────

test('a decision list is empty exactly when there is a reason, for every state and status', () => {
  let cases = 0;
  for (const state of [...APPROVAL_STATES, 'unheard_of']) {
    for (const status of [...POST_STATUSES, 'quarantined_by_platform']) {
      for (const targets of [WAITING, STARTED, []]) {
        const seen = reading(state);
        const blocked = decisionBlockedReason(seen, status, targets);
        assert.equal(
          decisionsFor(seen, status, targets).length === 0,
          blocked !== null,
          `${state}/${status}/${targets.length} targets: reason=${JSON.stringify(blocked)}`,
        );
        if (blocked !== null) assertSentence(blocked, `decisionBlockedReason(${state}, ${status})`);
        cases += 1;
      }
    }
  }
  assert.ok(cases >= 108, `the cross product collapsed to ${cases} cases`);
});

test('the started-account refusal is its own sentence and not one borrowed from a status arm', () => {
  // The same property `posts.predicates.test.ts` holds the other three controls to. Falling through
  // to the `publishing` arm would open a sentence with "Already publishing" over a badge that says
  // Scheduled, and falling through to the `approved` arm would tell a reviewer to cancel the post,
  // which `CANCEL_POST` refuses for exactly the same reason.
  const started = decisionBlockedReason(reading('pending'), 'scheduled', STARTED);
  assertSentence(started, 'the started-account refusal');
  const others = new Set<string>();
  for (const state of APPROVAL_STATES) {
    for (const status of [...POST_STATUSES, 'quarantined_by_platform']) {
      const other = decisionBlockedReason(reading(state), status, WAITING);
      if (other !== null) others.add(other);
    }
  }
  assert.ok(others.size >= 5, `the refusals collapsed to ${others.size} sentences`);
  assert.ok(!others.has(started as string), 'the started-account refusal is a sentence some status also gives');
});

test('a status this screen has never seen still leaves a decision live rather than guessing', () => {
  // SET_APPROVAL has no status clause at all, so the API would record a decision against a word
  // this screen does not know. Refusing it here would be a refusal the API does not make.
  assert.equal(decisionBlockedReason(reading('pending'), 'quarantined_by_platform', WAITING), null);
});

test('nothing can be decided about a post nobody was asked about, or one the payload did not read', () => {
  for (const seen of [readApproval({ approval: null }), APPROVAL_UNKNOWN]) {
    assert.deepEqual(decisionsFor(seen, 'scheduled', WAITING), []);
    assertSentence(decisionBlockedReason(seen, 'scheduled', WAITING), 'no approval to decide');
  }
  assert.notEqual(
    decisionBlockedReason(readApproval({ approval: null }), 'scheduled', WAITING),
    decisionBlockedReason(APPROVAL_UNKNOWN, 'scheduled', WAITING),
    'a post nobody was asked about and a payload that did not say are told the same thing',
  );
});

test('rejected offers one control and it is the one edge out of rejected', () => {
  const controls = decisionsFor(reading('rejected'), 'scheduled', WAITING);
  assert.equal(controls.length, 1);
  assert.equal(controls[0].decision, 'reopen');
  assert.equal(controls[0].requiresReason, true, 'a re-open replaces a refusal on the record');
  const pending = decisionsFor(reading('pending'), 'scheduled', WAITING);
  assert.deepEqual(pending.map((c) => c.decision), ['approve', 'reject']);
});

test('every control a screen can draw carries a label and a consequence a person can read', () => {
  const seen = new Set<string>();
  for (const state of APPROVAL_STATES) {
    for (const control of decisionsFor(reading(state), 'scheduled', WAITING)) {
      assertSentence(control.consequence, `${control.decision} consequence`);
      assert.ok(control.label.length > 0 && control.label === control.label.trim(), control.decision);
      assert.ok(/^[A-Z]/.test(control.label), `${control.decision}: a button opens on a capital`);
      seen.add(control.decision);
    }
  }
  assert.deepEqual([...seen].sort(), ['approve', 'reject', 'reopen']);
});

test('reject and reopen both go to the reject endpoint, because reopen is a reject at a rejected post', () => {
  assert.equal(decisionEndpoint('approve'), 'approve');
  assert.equal(decisionEndpoint('reject'), 'reject');
  assert.equal(decisionEndpoint('reopen'), 'reject');
});

// ────────────────────── seats, reasons and refusals ──────────────────────

test('a reason is measured in code points, the way the endpoint counts them', () => {
  // `value.length` counts UTF-16 units, so a field guarded by it lets a run of emoji through and
  // fails at the endpoint with a limit the customer was never shown.
  assert.equal(reasonLength('abc'), 3);
  assert.equal(reasonLength('👍'), 1, 'an astral character counts once, as chars().count() does');
  assert.equal('👍'.length, 2, 'and the naive count is the one this function exists to avoid');
  assert.equal(reasonLength(''), 0);
});

test('a seat the app has never heard of is given nothing rather than a guess', () => {
  for (const role of ['owner', 'admin', 'reviewer']) {
    assert.equal(seatPowers(role).approves, true, role);
  }
  for (const role of ['member', 'contributor']) {
    assert.equal(seatPowers(role).approves, false, role);
  }
  for (const role of [null, 'auditor', 'OWNER', '']) {
    assert.deepEqual(
      seatPowers(role),
      { approves: false, setsRequirement: false, alwaysNeedsApproval: false },
      `an unknown seat: ${JSON.stringify(role)}`,
    );
  }
  assert.equal(seatPowers('contributor').alwaysNeedsApproval, true);
  assert.equal(seatPowers('reviewer').setsRequirement, false, 'a reviewer decides and does not set the rule');
});

test('the two refusals a decision screen has to tell apart are read from the error type', () => {
  assert.equal(isStaleDecision({ type: 'conflict' }), true);
  assert.equal(isSeatRefusal({ type: 'forbidden_scope' }), true);
  for (const other of [{ type: 'not_found' }, { type: 7 }, {}, null, undefined, 'conflict']) {
    assert.equal(isStaleDecision(other), false, JSON.stringify(other));
    assert.equal(isSeatRefusal(other), false, JSON.stringify(other));
  }
});
