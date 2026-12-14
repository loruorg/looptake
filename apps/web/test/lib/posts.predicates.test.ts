/**
 * Which buttons a scheduling screen offers, and the sentence it shows instead of a button.
 *
 * `components/app/Posts.tsx` asks these functions three times per row: `cancelBlockedReason`,
 * `moveBlockedReason` and `editBlockedReason` decide whether Cancel, Move and Edit are live and,
 * when they are not, what the row says in their place. Nothing else in this repository executes
 * them. The Rust suite gates the API's own guards, which is a different question: this is whether
 * the SCREEN asks, and a screen that offers a button the API refuses spends a customer's click on
 * a 409 they had no way to predict.
 *
 * Two properties are asserted throughout and they are worth naming, because they are what makes
 * this file more than a restatement of the switch statements:
 *
 *  - **A reason is null exactly when the control is live.** Every predicate and its reason are
 *    checked against each other for all eight statuses, in both directions. A predicate widened
 *    without its reason, or a reason deleted, fails here rather than shipping a live button with
 *    an explanation under it or a dead one with nothing.
 *  - **A sentence is asserted by shape, never by a fragment of itself.** See `test/helpers.ts`.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  POLL_CAP_MS,
  POLL_CEILING_MS,
  POLL_FIRST_MS,
  bySlotAscending,
  cancelBlockedReason,
  cancellable,
  editBlockedReason,
  editable,
  held,
  isLateSlot,
  isTerminal,
  moveBlockedReason,
  movable,
  parsePost,
  pollDelayMs,
  pollingDone,
  postNetworks,
  postRuleNetworks,
  releasable,
  releaseBlockedReason,
  statusIsOpen,
  wireSchedule,
} from '../../src/lib/posts';
import type { PostView } from '../../src/lib/posts';
import { noneStarted } from '../../src/lib/targets';
import { assertSentence } from '../helpers';

/** Written out rather than derived, for the reason `posts.status.test.ts` gives. */
const STATUSES = [
  'draft',
  'queued',
  'scheduled',
  'publishing',
  'posted',
  'partial',
  'failed',
  'cancelled',
];

/**
 * A word this file used to sweep and no post has ever carried.
 *
 * `completed` sat in the list above as though it were a ninth status. It is an `AutomationStatus`
 * variant. Kept here as one named non-status rather than deleted, because every predicate below
 * has to answer *something* for a word it has never heard of, and the answer has to be the
 * cautious one: nothing about an unrecognised status may read as "open" or "held".
 */
const NOT_A_STATUS = 'completed';

/**
 * The three states in which the API has not yet handed the post to a platform.
 *
 * Two until `0047`. `queued` is what `draft` used to mean — committed, going out as soon as it
 * renders — and `draft` is now the post a customer saved unfinished. **Both are open**, and a
 * version of this list that dropped one is the regression this file exists to catch: dropping
 * `queued` hides Cancel, Move and Edit on every ordinary asap post in the product, and dropping
 * `draft` hides them on everything anybody is writing.
 */
const OPEN = ['draft', 'queued', 'scheduled'];

/** The one state in which the customer has not released the post. */
const HELD = ['draft'];

/**
 * A post as the screen has it: through the real reader, never hand built.
 *
 * A fixture typed as a `PostView` literal would let a predicate be tested against a shape
 * `parsePost` cannot produce, which is `docs/FAILURE-MODES.md` §1 in miniature - the test being
 * the only caller that ever supplies the data. Everything here goes through the same function the
 * three screens call.
 */
function view(fields: Record<string, unknown>): PostView {
  const parsed = parsePost({ id: 'post_01', ...fields });
  assert.ok(parsed !== null, 'the fixture did not parse, so the test below would prove nothing');
  return parsed;
}

/** A post at `status` whose accounts have not started. The ordinary case. */
function atStatus(status: string): PostView {
  return view({ status, targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'scheduled' }] });
}

/** A post the row still reads as scheduled while one account is mid upload. */
function withStartedTarget(): PostView {
  return view({
    status: 'scheduled',
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'publishing' },
      { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
    ],
  });
}

// ─────────────────────────────── who may do what ───────────────────────────────

test('a draft and a scheduled post can both be cancelled, which is what the statement says', () => {
  // This test read `status === 'scheduled'` and passed, because the predicate did too. Both were
  // wrong in the direction no 409 can ever reveal: `CANCEL_POST` in `crates/db/src/posts.rs` is
  // `status in ('draft', 'scheduled')`, `PostStatus::Draft` names `Cancelled` as a legal edge in
  // `crates/core/src/state.rs`, `memory.rs::cancel_post` matches `Draft | Scheduled`, and the route
  // adds no status check of its own. A screen that refuses what the API accepts hides a button, and
  // a hidden button raises nothing anywhere.
  for (const status of STATUSES) {
    assert.equal(cancellable(atStatus(status)), OPEN.includes(status), `cancellable(${status})`);
  }
});

test('a draft and a scheduled post can both be moved', () => {
  for (const status of STATUSES) {
    assert.equal(movable(atStatus(status)), OPEN.includes(status), `movable(${status})`);
  }
});

test('a queued post is the row this mattered most on, because it publishes as soon as it renders', () => {
  // The old shape of this test asserted `cancellable(draft) === false` and called the gap between
  // Move and Cancel a design. It was not: `create_in` assigned this state when the schedule named
  // no instant, and the worker claims its targets exactly as it does a scheduled post's, so the row
  // where Cancel was hidden is the row on its way out.
  //
  // The state was called `draft` when that was written and is called `queued` since `0047`. The
  // rename is the reason this test now says both: the row that most needs a Cancel button is
  // asserted under its new name, and the row that now carries the old name is asserted beside it,
  // so a reader who reaches for the word gets the right one.
  const queued = atStatus('queued');
  assert.equal(movable(queued), true);
  assert.equal(cancellable(queued), true);
  assert.equal(editable(queued), true);
  assert.equal(cancelBlockedReason(queued), null, 'a live control must not also carry a refusal');

  const draft = atStatus('draft');
  assert.equal(movable(draft), true, 'a draft can be given a date while it stays held');
  assert.equal(cancellable(draft), true, 'deleting what you are writing is the least surprising verb here');
  assert.equal(editable(draft), true, 'a draft that cannot be edited is not a draft');
});

// ─────────────────────────── the hold, and the verb that lifts it ───────────────────────────

test('exactly one status is held, and it is the one a customer reads as held', () => {
  // `PostStatus::is_held`. The mistake with a direction is confusing this with `OPEN`: a control
  // using `held` where it meant "has not started" hides Cancel on every scheduled post, and one
  // using the wider set where it meant "held" offers Publish on a post already going out.
  for (const status of STATUSES) {
    assert.equal(held(atStatus(status)), HELD.includes(status), `held(${status})`);
    if (held(atStatus(status))) {
      assert.ok(OPEN.includes(status), 'a held post must also be an open one');
    }
  }
});

test('only a draft can be published, and only while no account has started', () => {
  // The clause that is NOT shared with the other three: `release` binds `draft` as the expected
  // `from` of a compare-and-set, so a queued or scheduled post is a 409 here and accepted by all
  // three of them. A screen that offered Publish on a queued post would spend a click on that 409
  // and, worse, read to the customer as though the post had not been going out.
  for (const status of STATUSES) {
    assert.equal(releasable(atStatus(status)), HELD.includes(status), `releasable(${status})`);
  }
  for (const targetStatus of ['draft', 'queued', 'scheduled']) {
    const post = view({ status: 'draft', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus }] });
    assert.equal(releasable(post), true, targetStatus);
  }
  for (const targetStatus of STARTED_TARGETS) {
    const post = view({
      status: 'draft',
      targets: [
        { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus },
        { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'draft' },
      ],
    });
    assert.equal(releasable(post), false, `one ${targetStatus} target should close the release`);
  }
  // And with no target rows at all, which is the shape `GET /calendar` returns.
  assert.equal(releasable(view({ status: 'draft' })), true);
  assert.equal(releasable(view({ status: 'queued' })), false);
});

test('the publish control carries a reason exactly when it is not live, and it is a sentence', () => {
  for (const status of [...STATUSES, 'quarantined_by_platform']) {
    const post = atStatus(status);
    const reason = releaseBlockedReason(post);
    assert.equal(reason === null, releasable(post), `releaseBlockedReason(${status})`);
    if (reason !== null) assertSentence(reason, `releaseBlockedReason(${status})`);
  }
  // The two refusals a customer is most likely to see, and they must not be the same sentence: one
  // says the post is already on its way, the other says it has a time and points at Move.
  const alreadyOut = releaseBlockedReason(atStatus('queued'));
  const alreadyDated = releaseBlockedReason(atStatus('scheduled'));
  assert.notEqual(alreadyOut, alreadyDated);
});

test('a draft with a started account is refused with its own sentence, not the finished one', () => {
  // Unreachable through this product — nothing may claim a held post's target — and answered
  // anyway, for the reason `startedUnderAnOpenStatus` is answered on the other three: the fallback
  // sentence claims the post is already released, and this post is not.
  const post = view({
    status: 'draft',
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'publishing' },
      { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'draft' },
    ],
  });
  assert.equal(releasable(post), false);
  const reason = releaseBlockedReason(post);
  assertSentence(reason, 'releaseBlockedReason(draft, one target publishing)');
  assert.notEqual(reason, releaseBlockedReason(atStatus('queued')));
});

test('a post with no started account is editable in exactly the two open states', () => {
  for (const status of STATUSES) {
    assert.equal(editable(atStatus(status)), OPEN.includes(status), `editable(${status})`);
  }
});

test('editable reads the target rows, so one started account closes the whole post', () => {
  for (const targetStatus of ['draft', 'queued', 'scheduled']) {
    assert.equal(editable(view({ status: 'scheduled', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus }] })), true, targetStatus);
  }
  for (const targetStatus of ['publishing', 'posted', 'partial', 'completed', 'failed', 'cancelled']) {
    const post = view({
      status: 'scheduled',
      targets: [
        { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus },
        { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
      ],
    });
    assert.equal(editable(post), false, `one ${targetStatus} target should close editing`);
  }
});

test('a post with no targets at all is still editable, because nothing has started', () => {
  assert.equal(editable(view({ status: 'scheduled' })), true);
  assert.equal(editable(view({ status: 'draft' })), true);
});

test('everything editable is movable', () => {
  for (const status of STATUSES) {
    for (const targetStatus of [...STATUSES, 'unheard_of']) {
      const post = view({ status, targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus }] });
      assert.ok(!editable(post) || movable(post), `editable but not movable: ${status}/${targetStatus}`);
    }
  }
});

// ─────────────────── the divergence, closed and asserted closed ───────────────────

/**
 * The three controls asked three different questions, and this is what is left of that table.
 *
 * It named `movable` and `cancellable` when it was written, because `editable` alone read the
 * target rows and its own header said the other two were left alone on purpose - "Move on a post
 * being uploaded right now offers a button whose request is refused, and Edit does not." Both are
 * widened now, so both rows are gone, which is what the note beside this table asked of whoever
 * widened them.
 *
 * The array stays, empty and asserted EXACTLY, because the direction that matters is still live: a
 * predicate that goes back to reading `post.status` alone puts its own name in here and fails. An
 * empty exact assertion says more than deleting the test would, because the sentence it carries -
 * no control this screen draws stays live over an account that is already uploading - is a
 * property of the screen rather than a fact about a defect that has been fixed.
 */
const IGNORES_STARTED_TARGETS: readonly string[] = [];

test('no control stays live over an account that has already started', () => {
  const post = withStartedTarget();
  const answers: ReadonlyArray<readonly [string, boolean]> = [
    ['movable', movable(post)],
    ['cancellable', cancellable(post)],
    ['editable', editable(post)],
  ];
  const ignoring = answers.filter(([, live]) => live).map(([name]) => name);
  assert.deepEqual(
    ignoring,
    IGNORES_STARTED_TARGETS,
    'a control has gone back to reading post.status alone. The API guards all three with the same `not exists` over post_targets, so a control still live here is a button whose request comes back 409.',
  );
});

test('and each of the three says why, in three sentences that are not the same sentence', () => {
  const post = withStartedTarget();
  const reasons = [
    ['move', moveBlockedReason(post)],
    ['cancel', cancelBlockedReason(post)],
    ['edit', editBlockedReason(post)],
  ] as const;
  for (const [name, reason] of reasons) {
    assertSentence(reason, `${name}BlockedReason(scheduled, one target publishing)`);
  }
  assert.equal(
    new Set(reasons.map(([, reason]) => reason)).size,
    reasons.length,
    'two of the three controls answer a started account with one sentence, so a row says the same thing about two different buttons',
  );
});

/**
 * The reads in this module that still answer from `post.status` alone, and why each one is here.
 *
 * The table above closed because the three controls it covered decide what a screen OFFERS, and a
 * screen offering what the API refuses is a click spent on a 409. These two decide something else,
 * and neither is a button:
 *
 *  - **`isLateSlot`** calls a post late when its slot has passed and its row still reads
 *    `scheduled`. A post the publisher is uploading right now matches that, so the approval queue
 *    badges it as late while it is going out. A badge, not a refusal - and the reviewer's own
 *    control is next to it, which is the one this pass has already checked.
 *  - **`pollingDone`** answers true for a `scheduled` post whose render is finished, on the stated
 *    ground that it "will not change again until that time arrives". For a post whose accounts have
 *    started, that time HAS arrived: the composer settles its progress panel at the exact moment
 *    there is an outcome to report, and the customer's last reading is `Scheduled` for a post that
 *    is publishing.
 *
 * Both are one clause from correct - `&& noneStarted(post.targets)` - and neither was widened here,
 * for a reason that is the same one this pass was created by. `movable` and `cancellable` feed a
 * disabled attribute and a sentence, and this runner proves the whole decision. `pollingDone` feeds
 * a loop with timers, a ceiling and a stalled state in `components/app/Composer.tsx`, and no gate in
 * this repository executes a line of that file: widening it would change how often a screen asks
 * the API, with the evidence for the change being that a pure function returned a different
 * boolean. The honest place for it is a pass that can drive the loop.
 *
 * So it is asserted rather than described. The list is exact in both directions: adding the clause
 * to either function turns this red, and the fix is to delete its row. A row that outlives its
 * reason is what this shape exists to prevent, and a gap nobody wrote down is one nobody can find.
 */
const STILL_ANSWERS_FROM_STATUS_ALONE = ['isLateSlot', 'pollingDone'];

test('the reads that still answer from post.status alone are exactly the two named here', () => {
  // One post: the row reads `scheduled`, the render is finished, the slot has passed, and TikTok is
  // uploading. Every read below sees the same post, which is the point - they disagree about it.
  const post = view({
    status: 'scheduled',
    renderStatus: 'ready',
    scheduledTime: '2026-08-18T09:00:00Z',
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'publishing' },
      { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
    ],
  });
  const afterTheSlot = Date.parse('2026-08-18T09:04:00Z');
  assert.equal(noneStarted(post.targets), false, 'the fixture is not the case this table is about');

  const answers: ReadonlyArray<readonly [string, boolean]> = [
    // True here means "gave the answer it would have given with no target rows at all".
    ['isLateSlot', isLateSlot(post, afterTheSlot)],
    ['pollingDone', pollingDone(post)],
  ];
  const ignoring = answers.filter(([, ignores]) => ignores).map(([name]) => name);
  assert.deepEqual(
    ignoring,
    STILL_ANSWERS_FROM_STATUS_ALONE,
    'the set of reads in posts.ts that ignore a started account has changed. If one was widened, delete its row here and say where it was retested; if a new one appeared, it is the defect this whole table was written from.',
  );
});

/**
 * Every target status that is not one of the two the API's `not exists` lets through.
 *
 * `unheard_of` is in the list and is the reason the list is written out rather than derived from
 * `STATUSES`. `NO_TARGET_HAS_STARTED` is `not in ('draft', 'queued', 'scheduled')`, so a word the
 * API adds tomorrow counts as started on both sides of the wire, and a predicate that switched to
 * naming the started statuses instead would fail open on exactly that word.
 *
 * `queued` is deliberately **not** here. It joined the SQL list with `0047`, and a copy of this
 * table left at two entries would have read every ordinary asap post's target as started — closing
 * five controls across two screens with a sentence claiming an account had begun publishing.
 */
const STARTED_TARGETS = [
  'publishing',
  'posted',
  'partial',
  'completed',
  'failed',
  'cancelled',
  'unheard_of',
];

/** Each control, its predicate, and the statuses its own status clause lets through. */
const TARGET_READERS = [
  { name: 'movable', ask: movable, open: OPEN },
  { name: 'cancellable', ask: cancellable, open: OPEN },
  { name: 'editable', ask: editable, open: OPEN },
];

test('all three predicates read the target rows, and an unknown target word counts as started', () => {
  let cases = 0;
  for (const control of TARGET_READERS) {
    for (const status of control.open) {
      for (const targetStatus of ['draft', 'queued', 'scheduled']) {
        const post = view({ status, targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus }] });
        assert.equal(control.ask(post), true, `${control.name}(${status}) with a ${targetStatus} target`);
        cases += 1;
      }
      for (const targetStatus of STARTED_TARGETS) {
        const post = view({
          status,
          targets: [
            { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus },
            { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
          ],
        });
        assert.equal(control.ask(post), false, `${control.name}(${status}): one ${targetStatus} target should close it`);
        cases += 1;
      }
    }
  }
  // The floor a loop over a table needs, so a table that empties fails instead of sweeping clean.
  assert.ok(cases >= 81, `the table collapsed to ${cases} cases`);
});

test('a post that carries no target rows at all keeps the status rule alone', () => {
  // `not exists` over no rows is true, and this is not a corner: `GET /calendar` projects three
  // fields per post and no targets, so every row a month view draws arrives in this shape.
  for (const control of TARGET_READERS) {
    for (const status of STATUSES) {
      assert.equal(
        control.ask(view({ status })),
        control.open.includes(status),
        `${control.name}(${status}) with no targets`,
      );
    }
  }
});

test('the shared question answers for the target rows and never for the post status', () => {
  assert.equal(noneStarted(view({ status: 'scheduled' }).targets), true, 'no targets');
  for (const targetStatus of ['draft', 'queued', 'scheduled']) {
    const post = view({ status: 'scheduled', targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus }] });
    assert.equal(noneStarted(post.targets), true, targetStatus);
  }
  for (const targetStatus of STARTED_TARGETS) {
    const post = view({
      status: 'scheduled',
      targets: [
        { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus },
        { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
      ],
    });
    assert.equal(noneStarted(post.targets), false, targetStatus);
  }
  // The half that makes it worth having: the post's own status is not an input. A post that reads
  // `publishing` while its rows are still waiting is the state the publisher passes through, and
  // the three predicates above are the ones that add the status clause back.
  for (const status of [...STATUSES, 'unheard_of']) {
    const post = view({ status, targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'scheduled' }] });
    assert.equal(noneStarted(post.targets), true, `post status ${status} changed the answer`);
  }
});

test('movable and editable agree on every pair, because their two statements hold one guard', () => {
  let pairs = 0;
  for (const status of [...STATUSES, 'unheard_of']) {
    for (const targetStatus of [...STATUSES, 'unheard_of']) {
      const post = view({ status, targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: targetStatus }] });
      assert.equal(
        movable(post),
        editable(post),
        `movable and editable disagree on ${status}/${targetStatus}. RESCHEDULE and EDIT_TEXT carry the same two clauses today; if one of them has changed, change the one predicate that follows it and rewrite this test rather than deleting it.`,
      );
      pairs += 1;
    }
  }
  assert.ok(pairs >= 81, `the cross product collapsed to ${pairs} pairs`);
});

// ─────────────────────────── a reason for every refusal ───────────────────────────

const CONTROLS = [
  { name: 'cancel', live: cancellable, reason: cancelBlockedReason },
  { name: 'move', live: movable, reason: moveBlockedReason },
  { name: 'edit', live: editable, reason: editBlockedReason },
];

test('a reason is null exactly when the control is live, for every status', () => {
  for (const control of CONTROLS) {
    for (const status of STATUSES) {
      const post = atStatus(status);
      const reason = control.reason(post);
      assert.equal(
        reason === null,
        control.live(post),
        `${control.name} on ${status}: live=${control.live(post)} reason=${JSON.stringify(reason)}`,
      );
    }
  }
});

test('every refusal is a whole sentence, not a fragment and not a code', () => {
  for (const control of CONTROLS) {
    for (const status of STATUSES) {
      const reason = control.reason(atStatus(status));
      if (reason !== null) assertSentence(reason, `${control.name}BlockedReason(${status})`);
    }
  }
});

test('no control is live while an account has started, whatever the post row says', () => {
  // The status half and the target half at once, over every status including one the screen has
  // never seen. The API refuses all three here with the same `not exists`, so the screen has to.
  for (const control of CONTROLS) {
    for (const status of [...STATUSES, 'quarantined_by_platform']) {
      const post = view({
        status,
        targets: [
          { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'publishing' },
          { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
        ],
      });
      assert.equal(control.live(post), false, `${control.name} is live on ${status} with an account already publishing`);
      const reason = control.reason(post);
      assert.equal(
        reason === null,
        control.live(post),
        `${control.name} on ${status} with a started account: live=${control.live(post)} reason=${JSON.stringify(reason)}`,
      );
      assertSentence(reason, `${control.name}BlockedReason(${status}, one target publishing)`);
    }
  }
});

test('the started-account refusal is a sentence of its own and not one borrowed from a status', () => {
  const started = withStartedTarget();
  // A status this screen has never heard of, with nothing started. Whatever a control says here is
  // its fallback arm, and the fallback arm is the one place a sentence must stay general: the
  // reason for a word the API has just added is not knowable from the word.
  const unheard = view({
    status: 'quarantined_by_platform',
    targets: [{ platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'scheduled' }],
  });
  for (const control of CONTROLS) {
    const reason = control.reason(started);
    assertSentence(reason, `${control.name} on a started account`);
    assert.notEqual(
      reason,
      control.reason(unheard),
      `${control.name} answers a started account with the sentence it keeps for a status it has never seen, so one of the two is being told something that is not about it`,
    );
    for (const status of STATUSES) {
      const other = control.reason(atStatus(status));
      if (other === null) continue;
      assert.notEqual(
        reason,
        other,
        `${control.name} hands its ${status} sentence to a post whose row still reads ${started.status}`,
      );
    }
  }
});

test('the three fallback sentences are three sentences, so the controls stay told apart', () => {
  const unheard = view({ status: 'quarantined_by_platform' });
  const reasons = CONTROLS.map((control) => control.reason(unheard));
  for (const [index, reason] of reasons.entries()) {
    assertSentence(reason, `${CONTROLS[index].name} fallback`);
  }
  assert.equal(new Set(reasons).size, reasons.length, 'two controls share one fallback sentence');
});

test('a status the screen has never seen still gets a reason rather than a blank control', () => {
  const unheard = view({ status: 'quarantined_by_platform' });
  for (const control of CONTROLS) {
    assert.equal(control.live(unheard), false, control.name);
    assertSentence(control.reason(unheard), `${control.name} fallback`);
  }
});

test('each control gives at least four different reasons, so the states are told apart', () => {
  for (const control of CONTROLS) {
    const reasons = STATUSES.map((status) => control.reason(atStatus(status))).filter(
      (reason): reason is string => reason !== null,
    );
    // Four rather than eight: three of the published states share one sentence on purpose, and a
    // control is silent in the states where it is live. Four is what the narrowest of the three
    // (Move, silent on draft and scheduled) can say, so it is the floor all three are held to.
    assert.ok(
      new Set(reasons).size >= 4,
      `${control.name} collapsed ${reasons.length} refusals into ${new Set(reasons).size} sentences`,
    );
  }
});

test('the three controls do not hand the same sentence to different questions', () => {
  for (const status of STATUSES) {
    const post = atStatus(status);
    const reasons = CONTROLS.map((c) => c.reason(post)).filter((r): r is string => r !== null);
    assert.equal(new Set(reasons).size, reasons.length, `two controls share a sentence on ${status}`);
  }
});

// ─────────────────────────────── when to stop asking ───────────────────────────────

test('a post is terminal in the five states that will not change again', () => {
  for (const status of STATUSES) {
    const expected = ['posted', 'partial', 'completed', 'failed', 'cancelled'].includes(status);
    assert.equal(isTerminal(atStatus(status)), expected, `isTerminal(${status})`);
  }
});

test('a failed render is terminal whatever the post status says', () => {
  for (const status of STATUSES) {
    assert.equal(isTerminal(view({ status, renderStatus: 'failed' })), true, status);
  }
});

test('polling stops on everything terminal', () => {
  for (const status of STATUSES) {
    const post = atStatus(status);
    assert.ok(!isTerminal(post) || pollingDone(post), `terminal but still polling: ${status}`);
  }
});

test('polling stops on a post at rest whose render is finished or absent', () => {
  // Two states are at rest and they are at rest for opposite reasons: a `scheduled` post will not
  // change again until its slot arrives, and a `draft` will not change again until a person acts.
  // The draft wait is the longer of the two, which is why leaving it out of `pollingDone` costs a
  // composer six minutes of holding a connection open after saving a draft and then a sentence
  // telling the customer it gave up waiting for a post that was finished when it was written.
  for (const status of ['scheduled', 'draft']) {
    assert.equal(pollingDone(view({ status })), true, `${status}, no render`);
    assert.equal(pollingDone(view({ status, renderStatus: 'ready' })), true, `${status}/ready`);
    assert.equal(pollingDone(view({ status, renderStatus: 'pending' })), false, `${status}/pending`);
    assert.equal(pollingDone(view({ status, renderStatus: 'rendering' })), false, `${status}/rendering`);
  }
  // And neither is terminal, which is the distinction `isTerminal` draws and this must not lose:
  // stopping the poll is not the same as the post being over.
  assert.equal(isTerminal(view({ status: 'draft', renderStatus: 'ready' })), false);
  assert.equal(isTerminal(view({ status: 'scheduled', renderStatus: 'ready' })), false);
});

test('polling continues while anything is still in flight', () => {
  // `queued` is the state that used to be called `draft`, and it is the one that belongs here: a
  // queued post really is on its way and really does change without anybody doing anything.
  for (const renderStatus of ['pending', 'rendering', 'ready']) {
    assert.equal(pollingDone(view({ status: 'queued', renderStatus })), false, `queued/${renderStatus}`);
    assert.equal(pollingDone(view({ status: 'publishing', renderStatus })), false, `publishing/${renderStatus}`);
  }
});

test('the poll interval starts short, grows, and is capped', () => {
  assert.equal(pollDelayMs(0), POLL_FIRST_MS);
  let previous = 0;
  for (let attempt = 0; attempt <= 40; attempt += 1) {
    const delay = pollDelayMs(attempt);
    assert.ok(delay >= previous, `attempt ${attempt} waited less than attempt ${attempt - 1}`);
    assert.ok(delay <= POLL_CAP_MS, `attempt ${attempt} exceeded the cap`);
    assert.equal(delay % 100, 0, `attempt ${attempt} is not rounded to a tenth of a second`);
    previous = delay;
  }
  assert.equal(pollDelayMs(40), POLL_CAP_MS, 'the cap is never actually reached');
});

test('a negative attempt waits the first interval rather than nothing', () => {
  assert.equal(pollDelayMs(-1), POLL_FIRST_MS);
  assert.equal(pollDelayMs(-100), POLL_FIRST_MS);
});

test('the three polling constants are in the order the mechanism needs', () => {
  assert.ok(POLL_FIRST_MS < POLL_CAP_MS, 'the first wait is not shorter than the cap');
  assert.ok(POLL_CAP_MS < POLL_CEILING_MS, 'a single wait can outlast the whole polling budget');
});

// ─────────────────────────────── reading a queue ───────────────────────────────

test('a slot is late only when it has passed and the post is still waiting for it', () => {
  const now = Date.parse('2026-08-18T12:00:00Z');
  const past = '2026-08-18T11:00:00Z';
  const future = '2026-08-18T13:00:00Z';
  assert.equal(isLateSlot(view({ status: 'scheduled', scheduledTime: past }), now), true);
  assert.equal(isLateSlot(view({ status: 'scheduled', scheduledTime: future }), now), false);
  assert.equal(isLateSlot(view({ status: 'scheduled' }), now), false);
  for (const status of STATUSES.filter((s) => s !== 'scheduled')) {
    assert.equal(isLateSlot(view({ status, scheduledTime: past }), now), false, status);
  }
});

test('a slot exactly now has not passed, and an unreadable one is not late', () => {
  const now = Date.parse('2026-08-18T12:00:00Z');
  assert.equal(isLateSlot(view({ status: 'scheduled', scheduledTime: '2026-08-18T12:00:00Z' }), now), false);
  assert.equal(isLateSlot(view({ status: 'scheduled', scheduledTime: 'whenever' }), now), false);
});

test('the queue reads oldest slot first with the unscheduled behind everything', () => {
  const posts = [
    parsePost({ id: 'c', status: 'draft' }),
    parsePost({ id: 'b', status: 'scheduled', scheduledTime: '2026-08-18T09:00:00Z' }),
    parsePost({ id: 'a', status: 'draft' }),
    parsePost({ id: 'd', status: 'scheduled', scheduledTime: '2026-08-17T09:00:00Z' }),
  ].filter((post): post is PostView => post !== null);
  assert.equal(posts.length, 4);
  const order = posts.slice().sort(bySlotAscending).map((post) => post.id);
  assert.deepEqual(order, ['d', 'b', 'a', 'c']);
});

test('two posts in the same slot are ordered by id, so a reload does not shuffle them', () => {
  const slot = '2026-08-18T09:00:00Z';
  const one = view({ status: 'scheduled', scheduledTime: slot });
  const two = parsePost({ id: 'post_02', status: 'scheduled', scheduledTime: slot });
  assert.ok(two !== null);
  assert.ok(bySlotAscending(one, two) < 0);
  assert.ok(bySlotAscending(two, one) > 0);
  assert.equal(bySlotAscending(one, one), 0);
});

test('the comparator is antisymmetric across every pair it will be handed', () => {
  const posts = [
    view({ status: 'draft' }),
    parsePost({ id: 'post_02', status: 'scheduled', scheduledTime: '2026-08-18T09:00:00Z' }),
    parsePost({ id: 'post_03', status: 'scheduled', scheduledTime: '2026-08-19T09:00:00Z' }),
    parsePost({ id: 'post_04', status: 'draft' }),
  ].filter((post): post is PostView => post !== null);
  assert.equal(posts.length, 4);
  for (const left of posts) {
    for (const right of posts) {
      // `|| 0` because negating a zero gives -0, and a comparator returning 0 for a post against
      // itself is the case this loop most wants to include.
      assert.equal(
        Math.sign(bySlotAscending(left, right)) || 0,
        -Math.sign(bySlotAscending(right, left)) || 0,
        `${left.id} against ${right.id}`,
      );
    }
  }
});

test('the networks a post reaches come back deduplicated, in the order of the network list', () => {
  const post = view({
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'linkedin', status: 'scheduled' },
      { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
      { platform: 'vicevox', vicevoxPlatform: 'tiktok', status: 'scheduled' },
      { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'failed' },
    ],
  });
  assert.deepEqual(postNetworks(post), ['tiktok', 'youtube', 'linkedin']);
});

test('a network the site does not list goes last', () => {
  const post = view({
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'myspace', status: 'scheduled' },
      { platform: 'vicevox', vicevoxPlatform: 'bluesky', status: 'scheduled' },
    ],
  });
  assert.deepEqual(postNetworks(post), ['bluesky', 'myspace']);
});

test('a target with no network reads as ViceVox', () => {
  const post = view({ targets: [{ platform: 'vicevox', status: 'scheduled' }], status: 'scheduled' });
  assert.deepEqual(postNetworks(post), ['vicevox']);
  assert.deepEqual(postRuleNetworks(post), []);
});

test('the declarations read only the three networks with their own rules', () => {
  // A declaration asked of a network ViceVox does not pass it to is an answer that reaches nobody.
  const post = view({
    targets: [
      { platform: 'vicevox', vicevoxPlatform: 'linkedin', status: 'scheduled' },
      { platform: 'vicevox', vicevoxPlatform: 'youtube', status: 'scheduled' },
      { platform: 'vicevox', vicevoxPlatform: 'instagram', status: 'scheduled' },
    ],
  });
  assert.deepEqual(postRuleNetworks(post), ['instagram', 'youtube']);
});

// ─────────────────────────── statusIsOpen, and the screen that stopped asking it ───────────────

test('statusIsOpen is the three states in which no platform has been called', () => {
  for (const status of STATUSES) {
    assert.equal(statusIsOpen(atStatus(status)), OPEN.includes(status), status);
  }
});

test('statusIsOpen answers no for a word that is not a status', () => {
  // A screen that treated an unrecognised status as open would offer Cancel, Move and Edit on a
  // post it cannot describe — and, in the approvals queue, a decision on one.
  //
  // Only a real string is asked. An ABSENT status is a different question with a different
  // answer: `parsePost` reads a missing or empty `status` as `scheduled`, which is deliberate and
  // covered by `posts.parse.test.ts`, so `atStatus('')` is a scheduled post rather than a post
  // with no status and asserting `false` here would be asserting against the reader.
  assert.equal(statusIsOpen(atStatus(NOT_A_STATUS)), false);
  assert.equal(statusIsOpen(atStatus('nonsense')), false);
});

test('statusIsOpen holds every post an approval queue has to be able to decide', () => {
  /*
    The regression this export exists to close, asserted as the property rather than as the list.

    `Approvals.tsx` filtered its queue on `scheduled || draft`. That was the whole open set until
    `0047` rewrote every asap post to `queued`, after which an asap post awaiting approval was
    invisible to the reviewer and still counted in the "N posts read" line above the empty queue.

    Both halves matter: a post that has NOT started can still be decided, and a post that HAS
    reached a platform cannot — approving it would be a decision about something already sent.
  */
  const undecidable = STATUSES.filter((status) => !statusIsOpen(atStatus(status)));
  assert.deepEqual(OPEN.slice().sort(), STATUSES.filter((s) => statusIsOpen(atStatus(s))).sort());
  for (const status of undecidable) {
    assert.equal(OPEN.includes(status), false, `${status} is undecidable and in OPEN`);
  }
  // Named explicitly, because this one value is the whole of the defect.
  assert.equal(statusIsOpen(atStatus('queued')), true, 'an asap post is decidable');
});

// ─────────────────────────── wireSchedule: the value, not the mention ───────────────

test('a ticked draft box sends draft whichever timing radio is selected', () => {
  // The produced VALUE, one input at a time. The gate that used to hold this asked only that
  // `saveAsDraft` was read by the statement, which `saveAsDraft ? 'asap' : schedule` satisfies —
  // and that expression publishes, immediately, the post somebody ticked a box to keep.
  assert.equal(wireSchedule(true, 'asap'), 'draft');
  assert.equal(wireSchedule(true, 'scheduled'), 'draft');
});

test('an unticked draft box sends the timing the customer chose, unchanged', () => {
  assert.equal(wireSchedule(false, 'asap'), 'asap');
  assert.equal(wireSchedule(false, 'scheduled'), 'scheduled');
});

test('wireSchedule never answers with a word POST /posts does not accept', () => {
  // `POST /posts` takes asap, scheduled or draft and 400s on anything else — including `queued`
  // and `held`, which are status words rather than request words. Every input pair, exhaustively.
  const accepted = new Set(['asap', 'scheduled', 'draft']);
  for (const saveAsDraft of [true, false]) {
    for (const choice of ['asap', 'scheduled'] as const) {
      assert.equal(
        accepted.has(wireSchedule(saveAsDraft, choice)),
        true,
        `${saveAsDraft}/${choice}`,
      );
    }
  }
});
