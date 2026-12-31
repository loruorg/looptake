/**
 * The commands for coding agents: `instructions` prints the guide, `check` says what the setup still
 * needs, `signup` makes an account and its key, and `init` adds a short skill to a project.
 */
import { randomBytes } from 'node:crypto';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { SCOPES } from './api-spec.gen.mjs';
import { configDir, configPath, isTestKey, readConfig, redactKey, writeConfig } from './config.mjs';
import { CliError, EXIT, authError, failure, usageError } from './exit.mjs';

const GUIDE = new URL('./instructions.md', import.meta.url);
const SKILL = new URL('./skill/SKILL.md', import.meta.url);

/** Where coding agents look for the skills of a project. */
export const SKILL_FILES = Object.freeze(['.claude/skills/looptake/SKILL.md', '.agents/skills/looptake/SKILL.md']);

export async function instructionsCommand() {
  const text = await readFile(GUIDE, 'utf8');
  return { envelope: { success: true, data: { markdown: text } }, human: text.trimEnd() };
}

// ─────────────────────────────── check ───────────────────────────────

/** What a key needs for each job. */
const JOBS = Object.freeze([
  { id: 'make', name: 'make videos', scopes: ['generations:read', 'generations:write', 'content:write'] },
  { id: 'post', name: 'post them', scopes: ['accounts:read', 'posts:read', 'posts:write'] },
]);

export async function checkDryRun({ auth }) {
  const requests = [`GET ${auth.apiBase}/me`, `GET ${auth.apiBase}/models?available=true`, `GET ${auth.apiBase}/accounts`];
  return {
    envelope: { success: true, data: { dryRun: true, wouldRequest: requests } },
    human: `Would send ${requests.join(', ')}, and change nothing.`,
  };
}

/** One line of the report. `next` is the command or the page that fixes it. */
const step = (id, ok, detail, next = null) => ({ id, ok, detail, next: ok ? null : next });

export async function checkCommand(ctx) {
  const { auth, request } = ctx;
  // A self-hosted server has the same pages at its own address.
  const app = `${new URL(auth.apiBase).origin}/app`;
  const developers = `${app}/settings/developers`;
  const steps = [];
  const done = (ready) => report(auth, steps, ready);

  if (!auth.apiKey) {
    steps.push(
      step('key', false, 'no API key', `Run: looptake signup --email THE_USERS_ADDRESS. If the user has an account, ask them for a key from ${developers}, then: export LOOPTAKE_API_KEY=lt_live_...`),
    );
    return done({ make: false, post: false });
  }

  let me;
  try {
    me = (await request({ method: 'GET', path: '/me' })).envelope?.data ?? {};
  } catch (error) {
    if (!(error instanceof CliError) || error.type !== 'unauthorized') throw error;
    steps.push(step('key', false, `${redactKey(auth.apiKey)} is not accepted by ${auth.apiBase}`, `Ask the user for a new key from ${developers}`));
    return done({ make: false, post: false });
  }
  const team = me.team?.name ? ` for ${me.team.name}` : '';
  steps.push(step('key', true, `${redactKey(auth.apiKey)} works${team}${isTestKey(auth.apiKey) ? ' (a test key: it never posts)' : ''}`));

  const held = new Set(me.key?.scopes ?? []);
  const ready = {};
  for (const job of JOBS) {
    const missing = job.scopes.filter((scope) => !held.has(scope));
    ready[job.id] = missing.length === 0;
    steps.push(
      step(
        `scopes:${job.id}`,
        missing.length === 0,
        missing.length === 0 ? `the key can ${job.name}` : `the key cannot ${job.name}: it has no ${missing.join(', ')}`,
        `A key keeps its scopes. Ask the user for a new key with ${job.scopes.join(', ')} from ${developers}`,
      ),
    );
  }

  // The link in this email is how a person takes over an account that an agent made. A server that
  // is older than the field says nothing about it.
  if (typeof me.team?.emailVerified === 'boolean') {
    const { emailVerified } = me.team;
    if (!emailVerified) ready.make = false;
    steps.push(
      step(
        'email',
        emailVerified,
        emailVerified ? 'the email address is confirmed' : 'the email address is not confirmed, so no job that takes credits can start',
        `Ask the user to open the link in the email from Looptake. ${app} sends a new one`,
      ),
    );
  }

  // A self-hosted server has no plans, so it has no balance.
  const balance = me.usage?.balance;
  if (balance) {
    const plan = me.usage?.plan?.name;
    const some = balance.left > 0;
    if (!some) ready.make = false;
    steps.push(
      step('credits', some, `${balance.left} of ${balance.total} credits left${plan ? ` on the ${plan} plan` : ''}`, `Ask the user to change the plan at ${app}/settings/billing, or wait for the next period`),
    );
  }

  // A new self-hosted server has no provider yet, so no model can run.
  const models = (await request({ method: 'GET', path: '/models', query: { available: true } })).envelope?.data?.models ?? [];
  if (models.length === 0) ready.make = false;
  steps.push(
    step('models', models.length > 0, models.length > 0 ? `${models.length} models can run` : 'no model can run: the server has no provider', `Add a provider key or a local model server at ${app}/settings/providers, or see: looptake providers add --help`),
  );

  if (ready.post) {
    const accounts = (await request({ method: 'GET', path: '/accounts' })).envelope?.data ?? [];
    const connected = accounts.filter((account) => account.status === 'connected');
    ready.post = connected.length > 0;
    steps.push(
      step(
        'accounts',
        connected.length > 0,
        connected.length > 0 ? `${connected.length} connected: ${connected.map((account) => account.vicevoxPlatform ?? account.platform).join(', ')}` : 'no connected account to post to',
        `Only for posting. Ask the user to connect ViceVox at ${app}/accounts`,
      ),
    );
  }
  return done(ready);
}

function report(auth, steps, ready) {
  const lines = steps.flatMap((s) => [`${s.ok ? 'ok     ' : 'missing'}  ${s.detail}`, ...(s.next ? [`         ${s.next}`] : [])]);
  const answer = ready.make ? 'Ready to make videos. Next: looptake create "one sentence" --wait --json' : 'Not ready to make videos.';
  return {
    envelope: { success: true, data: { ready, apiBase: auth.apiBase, steps } },
    human: [...lines, '', answer].join('\n'),
    exitCode: ready.make ? EXIT.OK : EXIT.AUTH,
  };
}

// ─────────────────────────────── signup ───────────────────────────────

const hostOf = (url) => new URL(url).host;

/** Where the login for the web app goes. The user needs it, and the terminal must not show it. */
const loginPath = (origin) => join(configDir(), `login-${hostOf(origin).replace(/[^a-z0-9.-]+/gi, '-')}.txt`);

export async function signupDryRun({ auth, values }) {
  const { origin } = new URL(auth.apiBase);
  const data = {
    dryRun: true,
    wouldRequest: [`POST ${origin}/api/session/sign-up`, `POST ${origin}/api/session/api-keys`],
    email: values.email ?? null,
    wouldWrite: [configPath(), loginPath(origin)],
  };
  return { envelope: { success: true, data }, human: `Would make an account and a key on ${origin}, and write ${data.wouldWrite.join(' and ')} at 0600.` };
}

/**
 * The account, its key and the login file. On Looptake Cloud the person confirms the address before
 * any credit can be used. On a new server of your own the first account is the admin, and sign-up
 * closes after it. The password is made here and goes to a file with the email address, because a
 * person needs both for the web app.
 */
export async function signupCommand({ auth, values, version, request }) {
  const { origin } = new URL(auth.apiBase);
  if (!values.email) throw usageError('missing --email', 'It is the address the user signs in with: looptake signup --email you@example.com');
  // A key is shown once, so the stored one must not be written over.
  if (auth.apiKey) {
    throw usageError(
      `there is a key already, from ${auth.keySource}`,
      'Run `looptake check` to see what it can do. For another account remove that key first: `looptake logout`, or unset LOOPTAKE_API_KEY.',
    );
  }
  const password = randomBytes(18).toString('base64url');

  const send = async (path, body, cookie) => {
    let response;
    try {
      response = await fetch(`${origin}/api/session${path}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'user-agent': `looptake-cli/${version}`, ...(cookie ? { cookie } : {}) },
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(30_000),
      });
    } catch (error) {
      throw failure(`${origin} does not answer: ${error.message}`, 'Is the server running? See https://looptake.com/developers/docs/self-host.md');
    }
    const answer = await response.json().catch(() => null);
    if (response.ok && answer?.success) return { data: answer.data, cookie: response.headers.getSetCookie().map((line) => line.split(';')[0]).join('; ') };
    const message = answer?.error?.message ?? `HTTP ${response.status}`;
    throw authError(
      `${origin} refused: ${message}`,
      `If the user has an account, they make a key at ${origin}/app/settings/developers. Then: looptake login`,
    );
  };

  const account = await send('/sign-up', { email: values.email, password });
  // Before the key: from here on the account exists, and only this file has its password.
  const login = loginPath(origin);
  await mkdir(configDir(), { recursive: true, mode: 0o700 });
  await writeFile(login, `${origin}/app/sign-in\nemail: ${values.email}\npassword: ${password}\n`, { mode: 0o600 });

  const scopes = SCOPES.filter((scope) => !scope.sessionOnly).map((scope) => scope.name);
  const { data } = await send('/api-keys', { password, name: 'Looptake CLI', scopes }, account.cookie);
  await writeConfig({ ...(await readConfig()), apiKey: data.key, apiBase: auth.apiBase, keyId: data.id, savedAt: new Date().toISOString() });

  // The account and the key are stored by now, so a failed read is no failure: `check` asks again.
  const emailVerified = await request({ method: 'GET', path: '/me', apiKey: data.key }).then(
    ({ envelope }) => envelope?.data?.team?.emailVerified ?? null,
    () => null,
  );
  return {
    envelope: { success: true, data: { server: origin, email: values.email, emailVerified, key: redactKey(data.key), config: configPath(), login } },
    human: [
      `Made the account ${values.email} on ${origin} and stored its key at ${configPath()} (0600).`,
      ...(emailVerified === false ? [`Ask the user to open the link that Looptake sent to ${values.email}. No job that takes credits starts before that.`] : []),
      `The login for the web app is in ${login} (0600). Tell the user where it is.`,
      'Next: looptake check',
    ].join('\n'),
  };
}

// ─────────────────────────────── init ───────────────────────────────

const targets = (values) => {
  const root = values.global ? homedir() : resolve(values.dir ?? '.');
  return SKILL_FILES.map((file) => join(root, file));
};

export async function initDryRun({ values }) {
  const files = targets(values);
  return { envelope: { success: true, data: { dryRun: true, wouldWrite: files } }, human: `Would write:\n${files.map((file) => `  ${file}`).join('\n')}` };
}

export async function initCommand({ values }) {
  const skill = await readFile(SKILL, 'utf8');
  const files = targets(values);
  const present = await Promise.all(files.map((file) => readFile(file, 'utf8').catch(() => null)));
  const changed = files.filter((_, i) => present[i] !== null && present[i] !== skill);
  if (changed.length > 0 && !values.force) {
    throw failure(`${changed.join(' and ')} has other text`, 'Add --force to replace it.');
  }
  for (const file of files) {
    await mkdir(dirname(file), { recursive: true });
    await writeFile(file, skill);
  }
  return {
    envelope: { success: true, data: { written: files } },
    human: `Wrote the Looptake skill:\n${files.map((file) => `  ${file}`).join('\n')}\nNext: looptake check`,
  };
}
