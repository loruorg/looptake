/**
 * The team's ViceVox connection on the browser's side: the status it reads, the accounts it can
 * add, the address ViceVox returns to, the sentences a person reads, and the "Get ViceVox" link.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { ApiError } from '../../src/lib/api';
import {
  ADMIN_ONLY,
  VICEVOX_CONNECT_HREF,
  VICEVOX_RESULT_PARAM,
  VICEVOX_SCOPES,
  getViceVoxUrl,
  isAdded,
  methodWords,
  missingScopesMessage,
  readViceVoxResult,
  returnToFor,
  toAuthorizeUrl,
  toViceVoxAccounts,
  toViceVoxStatus,
  viceVoxErrorMessage,
  viceVoxResultMessage,
} from '../../src/lib/vicevox';
import { assertSentence } from '../helpers';

test('a status with a connection is read in full', () => {
  const status = toViceVoxStatus({
    connection: {
      method: 'oauth',
      status: 'needsReconnect',
      organization: 'Acme',
      scopes: ['content_read', 'content_write'],
      missingScopes: ['content_publish', 7],
      message: 'ViceVox revoked the access.',
      connectedAt: '2026-12-01T10:00:00Z',
    },
    oauth: { available: true, reason: null },
  });
  assert.deepEqual(status, {
    connection: {
      method: 'oauth',
      status: 'needsReconnect',
      organization: 'Acme',
      scopes: ['content_read', 'content_write'],
      missingScopes: ['content_publish'],
      message: 'ViceVox revoked the access.',
      connectedAt: '2026-12-01T10:00:00Z',
    },
    oauth: { available: true, reason: null },
    canManage: true,
  });
});

test('no connection, an unknown method and a missing oauth block read as not connected and no OAuth', () => {
  assert.deepEqual(toViceVoxStatus({ connection: null, oauth: { available: false, reason: 'Plain http.' } }), {
    connection: null,
    oauth: { available: false, reason: 'Plain http.' },
    canManage: true,
  });
  assert.equal(toViceVoxStatus({ connection: { method: 'password' } }).connection, null);
  assert.deepEqual(toViceVoxStatus(null).oauth, { available: false, reason: null });
  assert.equal(toViceVoxStatus({ oauth: { available: 'yes' } }).oauth.available, false);
  assert.equal(toViceVoxStatus({ connection: { method: 'key', status: 'odd' } }).connection?.status, 'connected');
});

test('accounts take the handle, else the label, else the id, and drop rows without an id', () => {
  const accounts = toViceVoxAccounts([
    { id: 'a1', platform: 'tiktok', handle: '@acme', displayName: 'Acme', label: 'Main' },
    { id: 'a2', platform: 'youtube', handle: null, displayName: 'Acme TV', label: 'Channel' },
    { id: 'a3', added: true },
    { platform: 'x', handle: '@nobody' },
  ]);
  assert.deepEqual(accounts, [
    { id: 'a1', platform: 'tiktok', handle: '@acme', displayName: 'Acme', added: null },
    { id: 'a2', platform: 'youtube', handle: 'Channel', displayName: 'Acme TV', added: null },
    { id: 'a3', platform: 'vicevox', handle: 'a3', displayName: null, added: true },
  ]);
  assert.deepEqual(toViceVoxAccounts({ data: [] }), []);
});

test('an account is added when a connected row has its network and handle, or when the API says so', () => {
  const [tiktok] = toViceVoxAccounts([{ id: 'a1', platform: 'tiktok', handle: '@acme' }]);
  assert.ok(tiktok);
  assert.equal(isAdded(tiktok, [{ network: 'tiktok', handle: '@acme', status: 'connected' }]), true);
  assert.equal(isAdded(tiktok, [{ network: 'tiktok', handle: '@acme', status: 'revoked' }]), false);
  assert.equal(isAdded(tiktok, [{ network: 'instagram', handle: '@acme', status: 'connected' }]), false);
  assert.equal(isAdded({ ...tiktok, added: false }, [{ network: 'tiktok', handle: '@acme', status: 'connected' }]), false);
  assert.equal(isAdded({ ...tiktok, added: true }, []), true);
});

test('the Get ViceVox link carries the surface as the campaign', () => {
  assert.equal(getViceVoxUrl('post-render'), 'https://vicevox.com/?utm_source=looptake&utm_medium=app&utm_campaign=post-render');
  assert.equal(new URL(getViceVoxUrl('composer')).searchParams.get('utm_campaign'), 'composer');
  assert.equal(VICEVOX_CONNECT_HREF, '/app/accounts#vicevox-connect');
});

test('the return address is this app page without an old result', () => {
  assert.equal(returnToFor('/app/calendar', ''), '/app/calendar');
  assert.equal(returnToFor('/app/posts', '?workspace=w1&vicevox=denied&post=p2'), '/app/posts?workspace=w1&post=p2');
  assert.equal(returnToFor('/app/accounts', `?${VICEVOX_RESULT_PARAM}=connected`), '/app/accounts');
  assert.equal(returnToFor('/app', '?workspace=w1'), '/app/accounts');
  assert.equal(returnToFor('/pricing', ''), '/app/accounts');
  assert.equal(returnToFor('/app//evil.test', ''), '/app/accounts');
  assert.equal(returnToFor('/app/\\evil.test', ''), '/app/accounts');
});

test('only a web address is taken as the ViceVox approval page', () => {
  assert.equal(toAuthorizeUrl({ authorizeUrl: 'https://vicevox.com/oauth/authorize?x=1' }), 'https://vicevox.com/oauth/authorize?x=1');
  assert.equal(toAuthorizeUrl({ authorizeUrl: 'javascript:alert(1)' }), null);
  assert.equal(toAuthorizeUrl({ authorizeUrl: 'not a url' }), null);
  assert.equal(toAuthorizeUrl({}), null);
});

test('each return code has its sentence, and an unknown code reads as a failure', () => {
  assert.deepEqual(viceVoxResultMessage('connected'), { ok: true, text: 'ViceVox is connected.' });
  for (const code of ['denied', 'expired', 'failed', 'something-new']) {
    const result = viceVoxResultMessage(code);
    assert.equal(result.ok, false, code);
    assertSentence(result.text, code);
  }
  assert.match(viceVoxResultMessage('denied').text, /owner or administrator/);
  assert.match(viceVoxResultMessage('expired').text, /10 minutes/);
  assert.equal(viceVoxResultMessage('something-new').text, viceVoxResultMessage('failed').text);
});

test('the result is read from the query string and removed from it', () => {
  assert.equal(readViceVoxResult('?workspace=w1'), null);
  assert.deepEqual(readViceVoxResult('?vicevox=connected'), { result: viceVoxResultMessage('connected'), search: '' });
  assert.deepEqual(readViceVoxResult('?workspace=w1&vicevox=expired'), {
    result: viceVoxResultMessage('expired'),
    search: '?workspace=w1',
  });
});

test('missing permissions name each one with its use', () => {
  assert.equal(missingScopesMessage([]), null);
  assert.equal(
    missingScopesMessage(['content_publish', 'new_scope']),
    'Looptake does not have these ViceVox permissions: content_publish (post), new_scope. Connect again and allow them.',
  );
  assert.deepEqual(VICEVOX_SCOPES.map((scope) => scope.id), ['content_read', 'content_write', 'content_publish']);
});

test('the method reads in plain words', () => {
  assert.equal(methodWords('oauth'), 'Approved in ViceVox');
  assert.equal(methodWords('key'), 'Connected with an API key');
});

test('a refusal shows the API sentence, anything else the shared one', () => {
  assert.equal(viceVoxErrorMessage(new ApiError('invalid_input', 'ViceVox rejected the API key.', 400)), 'ViceVox rejected the API key.');
  assert.equal(
    viceVoxErrorMessage(new ApiError('forbidden_scope', 'Only a team admin can connect ViceVox.', 403)),
    'Only a team admin can connect ViceVox.',
  );
  assert.notEqual(viceVoxErrorMessage(new ApiError('invalid_input', 'Request failed with status 400.', 400)), 'Request failed with status 400.');
  assert.notEqual(viceVoxErrorMessage(new ApiError('internal_error', 'panic at db.rs:12', 500)), 'panic at db.rs:12');
  assertSentence(viceVoxErrorMessage(new Error('boom')), 'not an ApiError');
});

test('only a status that says so takes the connect controls away', () => {
  assert.equal(toViceVoxStatus({ connection: null, canManage: false }).canManage, false);
  assert.equal(toViceVoxStatus({ connection: null, canManage: true }).canManage, true);
  assert.equal(toViceVoxStatus({ connection: null }).canManage, true);
  assert.match(ADMIN_ONLY, /^Only a team admin can connect/);
});
