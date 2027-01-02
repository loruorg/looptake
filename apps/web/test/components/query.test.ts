/**
 * Where a sign-in may go after it is done: a screen under `/app`, and nothing else.
 */
import assert from 'node:assert/strict';
import { describe, test } from 'node:test';

import { appPath } from '../../src/components/app/query';

describe('appPath', () => {
  test('a screen of the app is kept with its query and its fragment', () => {
    for (const path of ['/app', '/app/', '/app?tab=new', '/app/create', '/app/invite?token=a%2Fb', '/app/lab?run=1#item-2']) {
      assert.equal(appPath(path), path);
    }
  });

  test('another site and another scheme are refused', () => {
    for (const hostile of ['https://evil.example/app', '//evil.example/app', '/\\evil.example/app', 'javascript:alert(1)', 'data:text/html,x', '']) {
      assert.equal(appPath(hostile), null, hostile);
    }
  });

  test('a path that leaves the app after it is resolved is refused', () => {
    for (const hostile of ['/app/../api/v1/me', '/app/..//evil.example', '/app/%2e%2e/pricing', '/app/..\\..\\evil.example', '/application', '/app.html']) {
      assert.equal(appPath(hostile), null, hostile);
    }
  });
});
