/** How the characters keep apart, how far their steps carry them, and how an edge gives way. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { APART, crossed, crowd, roomy, type Body } from '../../src/lib/cast/crowd';
import { swing, type Board } from '../../src/lib/cast/ledge';
import { strides } from '../../src/lib/cast/moves';

const at = (x: number, y = 0, size = 100): Body => ({ x, y, size });

test('nobody stands nearer than the least distance, in any direction', () => {
  assert.ok(APART > 1.3);
  assert.ok(roomy(at(0), []));
  assert.ok(!roomy(at(0), [at(APART * 100 - 1)]));
  assert.ok(roomy(at(0), [at(APART * 100 + 1)]));
  assert.ok(!roomy(at(0), [at(0, 90)]));
  assert.ok(roomy(at(0), [at(0, 400)]));
});

test('nobody walks through another one on the same edge', () => {
  assert.ok(crossed(at(0), at(600), [at(300)]));
  assert.ok(crossed(at(600), at(0), [at(300)]));
  assert.ok(!crossed(at(0), at(600), [at(900)]));
  assert.ok(!crossed(at(0), at(600), [at(300, 500)]));
});

test('the crowd forgets who leaves, and never counts who asks', () => {
  const [a, b] = [{}, {}];
  crowd.put(a, at(0));
  crowd.put(b, at(50));
  assert.deepEqual(crowd.others(a), [at(50)]);
  crowd.drop(b);
  assert.deepEqual(crowd.others(a), []);
  crowd.drop(a);
});

test('whole strides fill the way exactly, and are not much longer than they were drawn', () => {
  for (let way = 320; way < 2400; way += 17) {
    const { rounds, stretch } = strides(way, 110, 90, 100);
    assert.ok(Number.isInteger(rounds) && rounds >= 0);
    assert.ok(Math.abs((110 + rounds * 90 + 100) * stretch - way) < 1e-6);
    assert.ok(stretch > 0.8 && stretch < 1.25, `${way}: ${stretch}`);
  }
});

test('an edge sinks under a landing, swings back and comes to rest under the weight', () => {
  let board: Board = { y: 0, turn: 0, down: 150, spin: 20 };
  let low = 0;
  for (let i = 0; i < 180; i += 1) {
    board = swing(board, 2, 0.5, 1 / 60);
    low = Math.max(low, board.y);
  }
  assert.ok(low > 5 && low < 14, String(low));
  assert.ok(Math.abs(board.y - 2) < 0.05 && Math.abs(board.turn - 0.5) < 0.02);
  // A slow picture gives the same place.
  const slow = swing({ y: 0, turn: 0, down: 150, spin: 0 }, 0, 0, 0.05);
  let fast: Board = { y: 0, turn: 0, down: 150, spin: 0 };
  for (let i = 0; i < 5; i += 1) fast = swing(fast, 0, 0, 0.01);
  assert.ok(Math.abs(slow.y - fast.y) < 0.4, `${slow.y} ${fast.y}`);
});
