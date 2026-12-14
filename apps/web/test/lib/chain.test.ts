/**
 * Plans in the Brief: the card the planner answers with, the body Run sends to `POST /lab/chains`,
 * and the chain `GET /lab/chains/{id}` reads back. A plan whose steps do not name each other
 * correctly is dropped whole, because Run would send a chain the server cannot follow.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  CHAIN_PATHS,
  CHAIN_POLL_MS,
  PLAN_MAX_STEPS,
  chainBody,
  chainSummary,
  planHasPost,
  postWhen,
  toChain,
  toPlanAction,
  usesLine,
} from '../../src/lib/chain';
import type { Chain, PlanAction } from '../../src/lib/chain';
import { briefTotal, briefTranscript, toBriefAction, toBriefEvent } from '../../src/lib/director';

const POST = {
  accounts: [{ id: 'acc-1', platform: 'vicevox', vicevoxPlatform: 'tiktok', handle: '@orangebottle' }],
  at: '2026-10-31T18:00:00Z',
  timezone: 'UTC',
  caption: 'Ice in a sauna.',
  hashtags: ['#bottle', 'summer'],
  approval: false,
};

/** `POST.accounts` as the reader returns them. */
const READ_ACCOUNTS = [{ id: 'acc-1', network: 'tiktok', handle: '@orangebottle' }];

const PLAN = {
  type: 'plan',
  title: 'Bottle ad',
  sources: [
    { kind: 'trend', id: 'tr-1', label: 'Trend on TikTok: #desksetup' },
    { kind: 'post', id: 'po-1', label: 'Your post “Ice in a sauna”: 12,400 views' },
  ],
  steps: [
    {
      number: 1,
      tool: 'video',
      title: 'Video on Seedance 2.0, 5 s, 9:16',
      from: [],
      output: 'video',
      model: 'bytedance/seedance-2.0',
      seconds: 5,
      estimateUsd: 0.4,
      settings: { prompt: 'An orange bottle sweats on a hot bench.', seconds: 5 },
      post: null,
    },
    { number: 2, tool: 'caption', title: 'Captions', from: [1], output: 'video', model: 'openai/whisper', seconds: null, estimateUsd: 0.03, settings: { style: 'highlight' }, post: null },
    { number: 3, tool: 'reframe', title: 'Reframe to 9:16', from: [2], output: 'video', model: null, seconds: null, estimateUsd: 0, settings: { aspectRatio: '9:16' }, post: null },
    { number: 4, tool: 'post', title: 'Post to TikTok', from: [3], output: 'post', model: null, seconds: null, estimateUsd: 0, settings: {}, post: POST },
  ],
  estimateUsd: 0.43,
  maxSteps: 8,
};

/** The plan with its steps changed. */
const withSteps = (change: (steps: Record<string, unknown>[]) => unknown[]) => ({
  ...PLAN,
  steps: change(PLAN.steps.map((step) => ({ ...step }))),
});

function plan(): PlanAction {
  const read = toPlanAction(PLAN);
  assert.ok(read);
  return read;
}

const CHAIN = {
  id: 'ch-1c2',
  workspaceId: 'ws-1',
  title: 'Bottle ad',
  status: 'running',
  failedStep: null,
  error: null,
  estimateUsd: 0.43,
  sources: PLAN.sources,
  steps: PLAN.steps.map(({ settings: _settings, ...step }, index) => ({
    ...step,
    status: index === 0 ? 'succeeded' : index === 1 ? 'running' : 'waiting',
    runId: index < 2 ? `run-${index + 1}` : null,
    itemId: index < 2 ? `item-${index + 1}` : null,
    postId: null,
    result: index === 0 ? { url: 'https://cdn.looptake.com/a.mp4', kind: 'video', seconds: 5 } : null,
    error: null as string | null,
  })),
  postId: null,
  maxSteps: 8,
  createdAt: '2026-10-30T10:00:00Z',
  updatedAt: '2026-10-30T10:01:00Z',
  finishedAt: null,
};

function chain(change: (raw: typeof CHAIN) => unknown = (raw) => raw): Chain {
  const read = toChain(change(structuredClone(CHAIN)));
  assert.ok(read);
  return read;
}

test('a plan has at most 8 steps, and a running chain is read every 5 seconds', () => {
  assert.equal(PLAN_MAX_STEPS, 8);
  assert.equal(CHAIN_POLL_MS, 5000);
  assert.equal(CHAIN_PATHS.chains, '/api/v1/lab/chains');
  assert.equal(CHAIN_PATHS.chain('a b'), '/api/v1/lab/chains/a%20b');
});

test('a plan card is read with its sources, steps, settings and post', () => {
  const read = plan();
  assert.equal(read.title, 'Bottle ad');
  assert.equal(read.estimateUsd, 0.43);
  assert.equal(read.maxSteps, 8);
  assert.deepEqual(read.sources, PLAN.sources);
  assert.equal(read.steps.length, 4);
  assert.deepEqual(read.steps[0]?.settings, PLAN.steps[0]?.settings);
  assert.deepEqual(read.steps[2], { ...PLAN.steps[2], post: null });
  assert.deepEqual(read.steps[3]?.post, { ...POST, accounts: READ_ACCOUNTS, hashtags: ['#bottle', 'summer'] });
  assert.equal(read.steps[1]?.post, null);
});

test('a plan whose steps do not chain, or that a step cannot run, is dropped', () => {
  const broken = [
    null,
    'plan',
    { ...PLAN, type: 'run' },
    { ...PLAN, steps: [] },
    { ...PLAN, steps: 'four' },
    { ...PLAN, maxSteps: 3 },
    withSteps((steps) => [steps[1], steps[0]]),
    withSteps((steps) => steps.map((step, index) => (index === 1 ? { ...step, from: [2] } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 2 ? { ...step, from: [4] } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 2 ? { ...step, from: [1, 1] } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 0 ? { ...step, output: 'gif' } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 0 ? { ...step, output: 'post' } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 0 ? { ...step, estimateUsd: -1 } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 0 ? { ...step, estimateUsd: '0.40' } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 1 ? { ...step, settings: null } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 1 ? { ...step, settings: [] } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 3 ? { ...step, post: null } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 3 ? { ...step, post: { ...POST, accounts: [] } } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 3 ? { ...step, post: { ...POST, at: 'tomorrow' } } : step))),
    withSteps((steps) => steps.map((step, index) => (index === 1 ? { ...step, tool: 'Caption!' } : step))),
    withSteps((steps) => [...steps, 'step 5']),
  ];
  for (const junk of broken) assert.equal(toPlanAction(junk), null, JSON.stringify(junk));
  assert.equal(toPlanAction({ ...PLAN, steps: PLAN.steps.slice(0, 3), maxSteps: 3 })?.steps.length, 3);
});

test('a plan drops sources and accounts it cannot show, and fills what it can', () => {
  const read = toPlanAction({
    ...PLAN,
    title: '  ',
    estimateUsd: undefined,
    maxSteps: undefined,
    sources: [...PLAN.sources, { kind: 'ad', id: 'x', label: 'An ad' }, { kind: 'trend', id: '', label: 'No id' }, 'trend'],
    steps: PLAN.steps.map((step, index) =>
      index === 3
        ? { ...step, title: '', post: { ...POST, accounts: [...POST.accounts, { id: 'acc-2', platform: 'myspace', handle: '@x' }], hashtags: ['#ok', 4, ''] } }
        : step,
    ),
  });
  assert.ok(read);
  assert.equal(read.title, 'Plan');
  assert.equal(read.estimateUsd, 0.43, 'the steps’ total when the plan has none');
  assert.equal(read.maxSteps, PLAN_MAX_STEPS);
  assert.deepEqual(read.sources, PLAN.sources);
  assert.equal(read.steps[3]?.title, 'Step 4');
  assert.deepEqual(read.steps[3]?.post?.accounts, READ_ACCOUNTS);
  assert.deepEqual(read.steps[3]?.post?.hashtags, ['#ok']);
});

test('the Brief reads a plan card through its own card reader and its stream', () => {
  assert.equal(toBriefAction(PLAN)?.type, 'plan');
  assert.equal(toBriefAction({ ...PLAN, steps: [] }), null);
  const done = toBriefEvent({ type: 'done', reply: 'One plan.', actions: [PLAN, { ...PLAN, steps: 3 }], budgetUsd: null, totalUsd: 0.43, toolCalls: [] });
  assert.ok(done?.type === 'done');
  assert.equal(done.actions.length, 1);
  assert.equal(done.actions[0]?.type, 'plan');
});

test('Run sends the title, the sources by id, and each step’s tool, inputs and settings unchanged', () => {
  const read = plan();
  const body = chainBody(read, 'ws-1');
  assert.deepEqual(body, {
    title: 'Bottle ad',
    sources: [
      { kind: 'trend', id: 'tr-1' },
      { kind: 'post', id: 'po-1' },
    ],
    steps: [
      { tool: 'video', from: [], settings: PLAN.steps[0]?.settings },
      { tool: 'caption', from: [1], settings: { style: 'highlight' } },
      { tool: 'reframe', from: [2], settings: { aspectRatio: '9:16' } },
      { tool: 'post', from: [3], settings: {} },
    ],
    workspaceId: 'ws-1',
  });
  assert.equal(body.steps[0]?.settings, read.steps[0]?.settings, 'the same object, not a copy');
  assert.equal('workspaceId' in chainBody(read, null), false);
});

test('a plan with a post step says so before Run', () => {
  assert.equal(planHasPost(plan()), true);
  const noPost = toPlanAction({ ...PLAN, steps: PLAN.steps.slice(0, 3) });
  assert.ok(noPost);
  assert.equal(planHasPost(noPost), false);
});

test('a step names the earlier steps it takes from', () => {
  assert.equal(usesLine([]), null);
  assert.equal(usesLine([1]), 'Uses step 1');
  assert.equal(usesLine([1, 2]), 'Uses steps 1 and 2');
  assert.equal(usesLine([1, 2, 3]), 'Uses steps 1, 2 and 3');
});

test('a chain is read with each step’s status and result', () => {
  const read = chain();
  assert.equal(read.id, 'ch-1c2');
  assert.equal(read.status, 'running');
  assert.deepEqual(
    read.steps.map((step) => step.status),
    ['succeeded', 'running', 'waiting', 'waiting'],
  );
  assert.deepEqual(read.steps[0]?.result, { url: 'https://cdn.looptake.com/a.mp4', kind: 'video', seconds: 5 });
  assert.equal(read.steps[0]?.runId, 'run-1');
  assert.deepEqual(read.steps[3]?.post?.accounts, READ_ACCOUNTS);
  assert.equal(read.finishedAt, null);
});

test('a chain without an id, a status or readable steps is dropped; a bad link is left out', () => {
  for (const junk of [
    null,
    { ...CHAIN, id: '' },
    { ...CHAIN, status: 'paused' },
    { ...CHAIN, steps: [] },
    { ...CHAIN, steps: CHAIN.steps.map((step) => ({ ...step, status: 'done' })) },
    { ...CHAIN, steps: CHAIN.steps.map((step, index) => (index === 1 ? { ...step, number: 5 } : step)) },
  ]) {
    assert.equal(toChain(junk), null, JSON.stringify(junk));
  }
  const unsafe = chain((raw) => {
    raw.steps[0]!.result = { url: 'javascript:alert(1)', kind: 'video', seconds: 5 };
    raw.steps[1]!.result = { url: 'https://cdn.looptake.com/b.mp4', kind: 'gif', seconds: 2 };
    raw.steps[3]!.post = null;
    return { ...raw, failedStep: 9 };
  });
  assert.equal(unsafe.steps[0]?.result, null);
  assert.equal(unsafe.steps[1]?.result, null);
  assert.equal(unsafe.steps[3]?.post, null, 'a chain keeps a post step that lost its post');
  assert.equal(unsafe.failedStep, null);
});

test('the summary says which step runs, why the chain stopped, or when the post goes out', () => {
  assert.equal(chainSummary(chain()), 'Running step 2 of 4.');
  const both = chain((raw) => {
    raw.steps[2]!.status = 'running';
    return raw;
  });
  assert.equal(chainSummary(both), 'Running steps 2 and 3 of 4.');
  const waiting = chain((raw) => {
    raw.steps[1]!.status = 'waiting';
    return raw;
  });
  assert.equal(chainSummary(waiting), 'Starting step 2 of 4.');

  const failed = (error: string | null, stepError: string | null) =>
    chain((raw) => {
      raw.steps[1]!.status = 'failed';
      raw.steps[1]!.error = stepError;
      raw.steps[2]!.status = 'skipped';
      raw.steps[3]!.status = 'skipped';
      return { ...raw, status: 'failed', failedStep: 2, error };
    });
  assert.equal(chainSummary(failed('Step 2 failed: the provider refused the prompt.', null)), 'Step 2 failed: the provider refused the prompt.');
  assert.equal(chainSummary(failed(null, 'The clip has no speech.')), 'The clip has no speech.');
  assert.equal(chainSummary(failed(null, null)), 'Step 2 failed.');

  const done = (approval: boolean) =>
    chain((raw) => {
      for (const step of raw.steps) step.status = 'succeeded';
      raw.steps[3]!.post = { ...POST, approval };
      return { ...raw, status: 'succeeded', postId: 'post-7' };
    });
  assert.equal(chainSummary(done(false)), 'Done. The post is scheduled for 31 Oct 2026, 18:00 UTC.');
  assert.equal(chainSummary(done(true)), 'Done. The post for 31 Oct 2026, 18:00 UTC waits for approval.');
  const noPost = chain((raw) => ({ ...raw, status: 'succeeded', steps: raw.steps.slice(0, 3).map((step) => ({ ...step, status: 'succeeded' })) }));
  assert.equal(chainSummary(noPost), 'Done. All 3 steps finished.');
});

test('a post’s time reads in the zone it was planned in', () => {
  const post = plan().steps[3]?.post;
  assert.ok(post);
  assert.equal(postWhen(post), '31 Oct 2026, 18:00 UTC');
  assert.equal(postWhen({ ...post, timezone: 'Asia/Tokyo' }), '1 Nov 2026, 03:00 GMT+9');
});

test('the planner’s turn names a plan, and once it ran, its chain and where it ended', () => {
  const read = plan();
  assert.equal(briefTranscript('A plan.', [{ action: read }]), 'A plan.\n\nCards:\n- plan "Bottle ad": 4 steps, $0.43');
  const failed = chain((raw) => ({ ...raw, status: 'failed', failedStep: 2 }));
  assert.match(briefTranscript('A plan.', [{ action: read, chain: failed }]), /- plan "Bottle ad": 4 steps, \$0\.43, ran as plan ch-1c2, failed at step 2$/);
  const posted = chain((raw) => ({ ...raw, status: 'succeeded', postId: 'post-7' }));
  assert.match(briefTranscript('A plan.', [{ action: read, chain: posted }]), /ran as plan ch-1c2, succeeded, post post-7$/);
  assert.match(briefTranscript('A plan.', [{ action: read, chain: chain() }]), /ran as plan ch-1c2, running$/);
});

test('the Brief total counts a plan at its steps’ total, unless it is dismissed', () => {
  const read = plan();
  const run = toBriefAction({ type: 'finish', itemId: 'item-9', estimateUsd: 0.3 });
  assert.ok(run);
  assert.equal(briefTotal([{ action: read, dismissed: false }, { action: run, dismissed: false }]), 0.73);
  assert.equal(briefTotal([{ action: read, dismissed: true }, { action: run, dismissed: false }]), 0.3);
});
