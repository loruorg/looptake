/** The solid logo has the outline of the flat one. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DEPTH, EYE, FACE, FLOOR, HEIGHT, MID, MOUTH, REST, TILT, outlinePoints, solid } from '../../src/lib/logo/shape';

test('the outline runs through its anchors and stands on the floor', () => {
  const points = outlinePoints(8);
  for (let i = 0; i < 12; i += 3) assert.deepEqual(points[(i / 3) * 8], REST[i]);
  const ys = points.map(([, y]) => y);
  assert.ok(Math.abs(Math.max(...ys) - FLOOR) < 1e-9);
  assert.ok(Math.abs(Math.min(...ys) - (FLOOR - HEIGHT)) < 1e-9);
});

test('the widest ring of the solid is the outline, and nothing sticks out of it', () => {
  const { points } = solid(12, 6);
  const outline = outlinePoints(12);
  const far = Math.max(...outline.map(([x, y]) => Math.hypot(x - MID[0], y - MID[1])));
  outline.forEach(([x, y], i) => {
    assert.ok(Math.abs(points[i * 3] - x) < 1e-4 && Math.abs(points[i * 3 + 1] - y) < 1e-4);
    assert.ok(Math.abs(points[i * 3 + 2]) < 1e-9);
  });
  for (let i = 0; i < points.length; i += 3) {
    assert.ok(Math.hypot(points[i] - MID[0], points[i + 1] - MID[1]) <= far + 1e-4);
    assert.ok(Math.abs(points[i + 2]) <= DEPTH + 1e-4);
  }
});

test('its normals have length one and its triangles use its points', () => {
  const { points, normals, triangles } = solid(10, 5);
  for (let i = 0; i < normals.length; i += 3) {
    const length = Math.hypot(normals[i], normals[i + 1], normals[i + 2]);
    assert.ok(length === 0 || Math.abs(length - 1) < 1e-3, String(length));
  }
  assert.ok(Math.max(...triangles) < points.length / 3);
});

test('the face is on the front', () => {
  assert.ok(FACE[0] > MID[0] && FACE[1] < MID[1] && TILT < 0);
  assert.ok(EYE.ry > EYE.rx && MOUTH.by[1] > MOUTH.from[1]);
});
