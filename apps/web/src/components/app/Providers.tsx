/**
 * Settings: AI providers. Two owners on one screen: the team's own keys (they run the team's jobs
 * first, and the provider bills the team) and, for a platform admin, the instance's connections.
 *
 * Keys are write-only: the list shows the last four characters. Adding a connection tests it at
 * once. Each model's route order is changed by dragging a row or with its arrow buttons.
 */
import { useEffect, useMemo, useState } from 'react';
import type { DragEvent, FormEvent } from 'react';
import { ApiError, API_V1, apiErrorMessage, apiRequest } from '../../lib/api';
import { CATALOG } from '../../data/catalog.gen';
import Confirm from './Confirm';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, list, num, rows, str, strings } from './parse';
import { agoLabel } from './format';

type Scope = 'team' | 'instance';

interface Kind {
  readonly kind: string;
  readonly label: string;
  readonly defaultBaseUrl: string | null;
  readonly keyRequired: boolean;
  readonly runsLocally: boolean;
  readonly keyUrl: string | null;
  readonly capabilities: readonly string[];
}

interface Connection {
  readonly id: string;
  readonly kind: string;
  readonly label: string;
  readonly baseUrl: string | null;
  readonly keyHint: string | null;
  readonly enabled: boolean;
  readonly source: string;
  readonly checkedAt: string | null;
  readonly checkError: string | null;
  readonly problem: string | null;
  readonly models: number;
}

interface Overview {
  readonly kinds: readonly Kind[];
  readonly connections: readonly Connection[];
  readonly defaults: readonly { readonly role: string; readonly model: string | null }[];
}

interface Route {
  readonly connectionId: string;
  readonly label: string;
  readonly kind: string;
  readonly scope: string;
  readonly upstream: string | null;
  readonly enabled: boolean;
  readonly listed: boolean;
}

/** The three first choices for a fresh setup, by owner. */
const STARTERS: Record<Scope, readonly { readonly kind: string; readonly why: string }[]> = {
  instance: [
    { kind: 'openrouter', why: 'Every chat, image, video and voice model with one key.' },
    { kind: 'fal', why: 'Video and image models from many labs, billed per job.' },
    { kind: 'comfyui', why: 'Your own GPU. Free, with the workflows you choose.' },
  ],
  team: [
    { kind: 'openrouter', why: 'Every model with one key. Your jobs run on your key first.' },
    { kind: 'fal', why: 'Video and image models, billed to your fal account.' },
    { kind: 'elevenlabs', why: 'Voices with word timings, sound effects and music.' },
  ],
};

/** What each role is for, as the defaults table names it. */
const ROLES: Record<string, string> = {
  chat_quality: 'Chat, where a mistake costs most',
  chat: 'Chat',
  chat_fast: 'Fast chat',
  image: 'Stills',
  video: 'Clips',
  broll: 'Cutaways',
  avatar: 'Talking heads',
  motion_clone: 'Motion clones',
  speech: 'Voice-over',
  transcription: 'Transcripts',
  music: 'Music',
};

/** The catalog kinds a role takes. Chat roles take a chat model id instead. */
const ROLE_KINDS: Record<string, readonly string[]> = {
  image: ['image'],
  video: ['video'],
  broll: ['video'],
  avatar: ['avatar'],
  motion_clone: ['edit', 'video'],
  speech: ['speech'],
  transcription: ['transcription'],
  music: ['music'],
};

function toOverview(data: unknown): Overview {
  return {
    kinds: rows(data, 'kinds').map((item) => ({
      kind: str(item, 'kind') ?? '',
      label: str(item, 'label') ?? '',
      defaultBaseUrl: str(item, 'defaultBaseUrl'),
      keyRequired: bool(item, 'keyRequired'),
      runsLocally: bool(item, 'runsLocally'),
      keyUrl: str(item, 'keyUrl'),
      capabilities: strings(item, 'capabilities'),
    })),
    connections: rows(data, 'connections').flatMap((item) => {
      const id = str(item, 'id');
      return id === null
        ? []
        : [
            {
              id,
              kind: str(item, 'kind') ?? '',
              label: str(item, 'label') ?? '',
              baseUrl: str(item, 'baseUrl'),
              keyHint: str(item, 'keyHint'),
              enabled: bool(item, 'enabled', true),
              source: str(item, 'source') ?? 'settings',
              checkedAt: str(item, 'checkedAt'),
              checkError: str(item, 'checkError'),
              problem: str(item, 'problem'),
              models: num(item, 'models'),
            },
          ];
    }),
    defaults: rows(data, 'defaults').map((item) => ({
      role: str(item, 'role') ?? '',
      model: str(item, 'model'),
    })),
  };
}

function toRoutes(data: unknown): readonly Route[] {
  return list(data, 'routes').map((item) => ({
    connectionId: str(item, 'connectionId') ?? '',
    label: str(item, 'label') ?? '',
    kind: str(item, 'kind') ?? '',
    scope: str(item, 'scope') ?? 'instance',
    upstream: str(item, 'upstream'),
    enabled: bool(item, 'enabled', true),
    listed: bool(item, 'listed', true),
  }));
}

function status(connection: Connection): { readonly tone: string; readonly text: string } {
  if (connection.problem) return { tone: 'lt-badge lt-badge-bad', text: connection.problem };
  if (!connection.enabled) return { tone: 'lt-badge', text: 'Off' };
  if (connection.checkError) return { tone: 'lt-badge lt-badge-bad', text: 'Test failed' };
  if (connection.checkedAt) return { tone: 'lt-badge lt-badge-good', text: 'Works' };
  return { tone: 'lt-badge lt-badge-warn', text: 'Not tested' };
}

export default function Providers() {
  const [scope, setScope] = useState<Scope>('team');
  const overview = useLoad<Overview>(
    (signal) =>
      apiRequest<unknown>('GET', `${API_V1}/providers?scope=${scope}`, { signal }).then(toOverview),
    [scope],
  );
  const [announcement, setAnnouncement] = useState<string | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [actionError, setActionError] = useState<unknown>(null);
  const [removing, setRemoving] = useState<Connection | null>(null);

  const query = `?scope=${scope}`;
  const data = overview.data;
  const kinds = data?.kinds ?? [];
  const kindOf = (kind: string) => kinds.find((entry) => entry.kind === kind);

  async function act(id: string, run: () => Promise<void>) {
    setBusy(id);
    setActionError(null);
    try {
      await run();
      overview.reload();
    } catch (cause) {
      setActionError(cause);
    } finally {
      setBusy(null);
    }
  }

  const test = (connection: Connection) =>
    act(connection.id, async () => {
      const result = await apiRequest<unknown>('POST', `${API_V1}/providers/${connection.id}/test${query}`);
      setAnnouncement(
        bool(result, 'ok')
          ? `${connection.label} works.`
          : `${connection.label} failed its test: ${str(result, 'error') ?? 'no reason given'}.`,
      );
    });

  const toggle = (connection: Connection) =>
    act(connection.id, async () => {
      await apiRequest('PATCH', `${API_V1}/providers/${connection.id}${query}`, {
        body: { enabled: !connection.enabled },
      });
      setAnnouncement(`${connection.label} is ${connection.enabled ? 'off' : 'on'}.`);
    });

  async function remove() {
    const connection = removing;
    if (connection === null) return;
    await act(connection.id, async () => {
      await apiRequest('DELETE', `${API_V1}/providers/${connection.id}${query}`);
      setRemoving(null);
      setAnnouncement(`${connection.label} is removed.`);
    });
  }

  const forbidden = overview.error instanceof ApiError && overview.error.type === 'forbidden_scope';

  return (
    <div className="lt-screen lt-settings-screen lt-providers-screen">
      <p className="lt-sr-only" role="status">
        {announcement}
      </p>

      <div className="lt-tabs" role="tablist" aria-label="Whose providers">
        {(['team', 'instance'] as const).map((owner) => (
          <button
            key={owner}
            type="button"
            role="tab"
            aria-selected={scope === owner}
            className={scope === owner ? 'lt-btn lt-btn-sm lt-btn-primary' : 'lt-btn lt-btn-sm'}
            onClick={() => {
              setScope(owner);
              setAdding(null);
            }}
          >
            {owner === 'team' ? 'Your team’s keys' : 'This instance'}
          </button>
        ))}
      </div>

      <section aria-labelledby="lt-providers">
        <div className="lt-section-head">
          <h2 id="lt-providers">Connections</h2>
          <p className="lt-label lt-faint">
            {scope === 'team'
              ? 'Your jobs run on these first, and the provider bills you, so they do not count against your plan.'
              : 'These run every team’s jobs. A model runs on the first connection that serves it and moves to the next only when a provider is down, out of balance or does not have the model.'}
          </p>
        </div>

        {forbidden ? (
          <Empty title="Only a platform admin manages the instance">
            Ask the person who runs this instance. Your team can still add its own keys.
          </Empty>
        ) : overview.error != null && data === null ? (
          <Failed error={overview.error} onRetry={overview.reload} title="The providers could not load." />
        ) : data === null ? (
          <Loading label="Loading providers" rows={2} />
        ) : data.connections.length === 0 ? (
          <Empty
            title="Add your first provider"
            action={
              <ul className="lt-provider-starters">
                {STARTERS[scope].map((starter) => (
                  <li key={starter.kind}>
                    <button type="button" className="lt-btn lt-btn-quiet" onClick={() => setAdding(starter.kind)}>
                      {kindOf(starter.kind)?.label ?? starter.kind}
                    </button>
                    <span className="lt-label lt-faint">{starter.why}</span>
                  </li>
                ))}
              </ul>
            }
          >
            {scope === 'instance'
              ? 'No model can run until a provider is connected. Pick one to start; you can add more and set the order later.'
              : 'Bring your own key to run your team’s jobs on your own account.'}
          </Empty>
        ) : (
          <ul className={overview.pending ? 'lt-rows lt-settings-list lt-refreshing' : 'lt-rows lt-settings-list'}>
            {data.connections.map((connection) => {
              const badge = status(connection);
              const environment = connection.source === 'environment';
              return (
                <li key={connection.id} className={connection.enabled ? 'lt-row' : 'lt-row lt-row-muted'}>
                  <div className="lt-row-main">
                    <p className="lt-row-title">
                      {connection.label}
                      <span className={badge.tone}>{badge.text}</span>
                      {environment && <span className="lt-badge">Set by the environment</span>}
                    </p>
                    <p className="lt-row-meta">
                      <span>{kindOf(connection.kind)?.label ?? connection.kind}</span>
                      {connection.keyHint && <span className="lt-mono">Key …{connection.keyHint}</span>}
                      {connection.baseUrl && <span className="lt-mono">{connection.baseUrl}</span>}
                      <span>
                        {connection.models} {connection.models === 1 ? 'model' : 'models'}
                      </span>
                      <span>Tested {agoLabel(connection.checkedAt, 'never')}</span>
                    </p>
                    {connection.checkError && <p className="lt-field-msg">{connection.checkError}</p>}
                  </div>
                  <div className="lt-row-actions">
                    <button
                      type="button"
                      className="lt-btn lt-btn-sm"
                      disabled={busy === connection.id}
                      onClick={() => void test(connection)}
                    >
                      {busy === connection.id ? 'Testing…' : 'Test'}
                    </button>
                    {!environment && (
                      <>
                        <button
                          type="button"
                          className="lt-btn lt-btn-sm"
                          disabled={busy === connection.id}
                          onClick={() => void toggle(connection)}
                        >
                          {connection.enabled ? 'Turn off' : 'Turn on'}
                        </button>
                        <button
                          type="button"
                          className="lt-btn lt-btn-sm lt-btn-quiet"
                          onClick={() => setRemoving(connection)}
                        >
                          Remove
                        </button>
                      </>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        {actionError != null && <p className="lt-field-msg">{apiErrorMessage(actionError)}</p>}

        {data !== null && !forbidden && (
          <AddConnection
            scope={scope}
            kinds={kinds}
            chosen={adding}
            onChoose={setAdding}
            onAdded={(label, error) => {
              setAdding(null);
              setAnnouncement(error ? `${label} was added, but its test failed: ${error}` : `${label} is added and works.`);
              overview.reload();
            }}
          />
        )}
      </section>

      {data !== null && data.connections.length > 0 && <RouteOrder scope={scope} />}

      {scope === 'instance' && data !== null && !forbidden && (
        <DefaultModels defaults={data.defaults} onChanged={overview.reload} />
      )}

      {data !== null && data.connections.length > 0 && !forbidden && (
        <AddModel scope={scope} connections={data.connections} kinds={kinds} onAdded={setAnnouncement} />
      )}

      <Confirm
        open={removing !== null}
        title={`Remove ${removing?.label ?? 'this connection'}?`}
        confirmLabel="Remove"
        busyLabel="Removing…"
        tone="danger"
        busy={removing !== null && busy === removing.id}
        error={actionError}
        onConfirm={() => void remove()}
        onCancel={() => setRemoving(null)}
      >
        Its key, its routes and the models added on it are deleted. A job it is running now can no
        longer be read. To let those finish, turn it off instead.
      </Confirm>
    </div>
  );
}

interface AddProps {
  readonly scope: Scope;
  readonly kinds: readonly Kind[];
  readonly chosen: string | null;
  readonly onChoose: (kind: string | null) => void;
  readonly onAdded: (label: string, error: string | null) => void;
}

/** The add form. Its fields follow the kind: a key, an address for a local server, settings. */
function AddConnection({ scope, kinds, chosen, onChoose, onAdded }: AddProps) {
  const offered = kinds.filter((kind) => scope === 'instance' || !kind.runsLocally);
  const kind = offered.find((entry) => entry.kind === chosen) ?? null;
  const [label, setLabel] = useState('');
  const [key, setKey] = useState('');
  const [baseUrl, setBaseUrl] = useState('');
  const [chatModels, setChatModels] = useState('');
  const [speechModel, setSpeechModel] = useState('');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    setLabel(kind?.label ?? '');
    setKey('');
    setBaseUrl(kind?.kind === 'comfyui' ? 'http://localhost:8188' : kind?.kind === 'openai_compatible' ? 'http://localhost:11434/v1' : '');
    setChatModels('');
    setSpeechModel('');
    setError(null);
  }, [kind?.kind, kind?.label]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (kind === null) return;
    setSaving(true);
    setError(null);
    const settings: Record<string, unknown> = {};
    if (kind.kind === 'openai_compatible') {
      const models = chatModels.split(',').map((model) => model.trim()).filter(Boolean);
      if (models.length > 0) settings.chatModels = models;
      if (speechModel.trim()) settings.speechModels = { 'hexgrad/kokoro-82m': speechModel.trim() };
    }
    try {
      const created = await apiRequest<unknown>('POST', `${API_V1}/providers`, {
        body: {
          scope,
          kind: kind.kind,
          label: label.trim() || kind.label,
          ...(key.trim() ? { key: key.trim() } : {}),
          ...(baseUrl.trim() && scope === 'instance' ? { baseUrl: baseUrl.trim() } : {}),
          ...(Object.keys(settings).length > 0 ? { settings } : {}),
        },
      });
      setKey('');
      onAdded(str(created, 'label') ?? kind.label, str(created, 'checkError'));
    } catch (cause) {
      setError(cause);
    } finally {
      setSaving(false);
    }
  }

  return (
    <form className="lt-provider-add" onSubmit={(event) => void submit(event)}>
      <h3>Add a connection</h3>
      <div className="lt-field">
        <label htmlFor="lt-provider-kind">Provider</label>
        <select
          id="lt-provider-kind"
          className="lt-select"
          value={kind?.kind ?? ''}
          onChange={(event) => onChoose(event.target.value || null)}
        >
          <option value="">Choose a provider</option>
          {offered.map((entry) => (
            <option key={entry.kind} value={entry.kind}>
              {entry.label}
            </option>
          ))}
        </select>
        {kind && (
          <p className="lt-label lt-faint">
            Runs {kind.capabilities.join(', ')}.{' '}
            {kind.keyUrl && (
              <a href={kind.keyUrl} target="_blank" rel="noreferrer">
                Get a key
              </a>
            )}
          </p>
        )}
      </div>
      {kind && (
        <>
          <div className="lt-field">
            <label htmlFor="lt-provider-label">Name</label>
            <input id="lt-provider-label" className="lt-input" value={label} maxLength={80} onChange={(event) => setLabel(event.target.value)} />
          </div>
          <div className="lt-field">
            <label htmlFor="lt-provider-key">{kind.keyRequired ? 'API key' : 'API key, if the server needs one'}</label>
            <input
              id="lt-provider-key"
              className="lt-input lt-mono"
              type="password"
              autoComplete="off"
              value={key}
              required={kind.keyRequired}
              onChange={(event) => setKey(event.target.value)}
            />
          </div>
          {scope === 'instance' && (kind.runsLocally || kind.kind === 'openai_compatible') && (
            <div className="lt-field">
              <label htmlFor="lt-provider-url">Address</label>
              <input
                id="lt-provider-url"
                className="lt-input lt-mono"
                value={baseUrl}
                required={kind.defaultBaseUrl === null}
                onChange={(event) => setBaseUrl(event.target.value)}
              />
            </div>
          )}
          {kind.kind === 'openai_compatible' && (
            <>
              <div className="lt-field">
                <label htmlFor="lt-provider-chat">Chat models, comma separated</label>
                <input id="lt-provider-chat" className="lt-input lt-mono" value={chatModels} placeholder="llama3.1:8b" onChange={(event) => setChatModels(event.target.value)} />
              </div>
              <div className="lt-field">
                <label htmlFor="lt-provider-speech">Kokoro model name on this server, for free voice-overs</label>
                <input id="lt-provider-speech" className="lt-input lt-mono" value={speechModel} placeholder="kokoro" onChange={(event) => setSpeechModel(event.target.value)} />
              </div>
            </>
          )}
          {error != null && <p className="lt-field-msg">{apiErrorMessage(error)}</p>}
          <button type="submit" className="lt-btn lt-btn-primary" disabled={saving}>
            {saving ? 'Adding and testing…' : 'Add and test'}
          </button>
        </>
      )}
    </form>
  );
}

/** One model's routes, reordered by drag or by the arrow buttons, and saved together. */
function RouteOrder({ scope }: { readonly scope: Scope }) {
  const models = useMemo(() => [...CATALOG.models].sort((a, b) => a.name.localeCompare(b.name)), []);
  const [model, setModel] = useState(models.find((entry) => entry.featured)?.id ?? models[0]?.id ?? '');
  const loaded = useLoad<readonly Route[]>(
    (signal) =>
      apiRequest<unknown>('GET', `${API_V1}/providers/routes?model=${encodeURIComponent(model)}&scope=${scope}`, { signal }).then(toRoutes),
    [model, scope],
  );
  const [order, setOrder] = useState<readonly Route[]>([]);
  const [dragging, setDragging] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [saved, setSaved] = useState(false);

  useEffect(() => {
    setOrder(loaded.data ?? []);
    setSaved(false);
  }, [loaded.data]);

  const mine = (route: Route) => route.scope === scope;

  function move(from: number, to: number) {
    if (to < 0 || to >= order.length || from === to) return;
    const next = [...order];
    const [taken] = next.splice(from, 1);
    next.splice(to, 0, taken);
    setOrder(next);
    setSaved(false);
  }

  function onDrop(event: DragEvent<HTMLLIElement>, index: number) {
    event.preventDefault();
    if (dragging !== null) move(dragging, index);
    setDragging(null);
  }

  async function save() {
    setSaving(true);
    setError(null);
    try {
      const answer = await apiRequest<unknown>('POST', `${API_V1}/providers/routes`, {
        body: {
          scope,
          model,
          routes: order.filter(mine).map((route) => ({
            connectionId: route.connectionId,
            enabled: route.enabled,
            ...(route.upstream ? { upstream: route.upstream } : {}),
          })),
        },
      });
      setOrder(toRoutes(answer));
      setSaved(true);
    } catch (cause) {
      setError(cause);
    } finally {
      setSaving(false);
    }
  }

  return (
    <section aria-labelledby="lt-routes" className="lt-provider-routes">
      <div className="lt-section-head">
        <h2 id="lt-routes">Route order</h2>
        <p className="lt-label lt-faint">
          Drag a connection up to try it first. A connection the provider no longer lists the
          model on is skipped.
        </p>
      </div>
      <div className="lt-field">
        <label htmlFor="lt-route-model">Model</label>
        <select id="lt-route-model" className="lt-select" value={model} onChange={(event) => setModel(event.target.value)}>
          {models.map((entry) => (
            <option key={entry.id} value={entry.id}>
              {entry.name} ({entry.kind})
            </option>
          ))}
        </select>
      </div>
      {loaded.error != null && loaded.data === null ? (
        <Failed error={loaded.error} onRetry={loaded.reload} title="The routes could not load." />
      ) : loaded.data === null ? (
        <Loading label="Loading routes" rows={1} />
      ) : order.length === 0 ? (
        <Empty title="No connection runs this model">
          Add a provider that serves it, or a model of your own below.
        </Empty>
      ) : (
        <ol className="lt-rows lt-settings-list">
          {order.map((route, index) => (
            <li
              key={route.connectionId}
              className={route.enabled && route.listed ? 'lt-row' : 'lt-row lt-row-muted'}
              draggable={mine(route)}
              onDragStart={() => setDragging(index)}
              onDragOver={(event) => event.preventDefault()}
              onDrop={(event) => onDrop(event, index)}
            >
              <div className="lt-row-main">
                <p className="lt-row-title">
                  {index + 1}. {route.label}
                  {!route.listed && <span className="lt-badge lt-badge-warn">Not listed by the provider</span>}
                  {!mine(route) && <span className="lt-badge">{route.scope === 'team' ? 'Your team' : 'Instance'}</span>}
                </p>
                <p className="lt-row-meta">
                  <span className="lt-mono">{route.upstream ?? 'No model id'}</span>
                </p>
              </div>
              {mine(route) && (
                <div className="lt-row-actions">
                  <button type="button" className="lt-btn lt-btn-sm" aria-label={`Move ${route.label} up`} disabled={index === 0} onClick={() => move(index, index - 1)}>
                    ↑
                  </button>
                  <button type="button" className="lt-btn lt-btn-sm" aria-label={`Move ${route.label} down`} disabled={index === order.length - 1} onClick={() => move(index, index + 1)}>
                    ↓
                  </button>
                  <label className="lt-label">
                    <input
                      type="checkbox"
                      checked={route.enabled}
                      onChange={() => {
                        setOrder(order.map((entry, at) => (at === index ? { ...entry, enabled: !entry.enabled } : entry)));
                        setSaved(false);
                      }}
                    />{' '}
                    On
                  </label>
                </div>
              )}
            </li>
          ))}
        </ol>
      )}
      {error != null && <p className="lt-field-msg">{apiErrorMessage(error)}</p>}
      {order.some(mine) && (
        <button type="button" className="lt-btn lt-btn-primary" disabled={saving} onClick={() => void save()}>
          {saving ? 'Saving…' : saved ? 'Saved' : 'Save order'}
        </button>
      )}
    </section>
  );
}

/** The model each role runs on, for the whole instance. Blank: the first one a provider serves. */
function DefaultModels({
  defaults,
  onChanged,
}: {
  readonly defaults: readonly { readonly role: string; readonly model: string | null }[];
  readonly onChanged: () => void;
}) {
  const [saving, setSaving] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);

  async function choose(role: string, model: string) {
    setSaving(role);
    setError(null);
    try {
      await apiRequest('POST', `${API_V1}/providers/defaults`, { body: { role, model: model || null } });
      onChanged();
    } catch (cause) {
      setError(cause);
    } finally {
      setSaving(null);
    }
  }

  return (
    <section aria-labelledby="lt-defaults">
      <div className="lt-section-head">
        <h2 id="lt-defaults">Default models</h2>
        <p className="lt-label lt-faint">What the app uses when a step does not name a model.</p>
      </div>
      <ul className="lt-rows lt-settings-list">
        {defaults.map((entry) => {
          const kinds = ROLE_KINDS[entry.role];
          return (
            <li key={entry.role} className="lt-row">
              <div className="lt-row-main">
                <p className="lt-row-title">{ROLES[entry.role] ?? entry.role}</p>
                <p className="lt-row-meta">
                  <span className="lt-mono">{entry.model ?? 'Nothing serves this yet'}</span>
                </p>
              </div>
              <div className="lt-row-actions">
                {kinds ? (
                  <select
                    className="lt-select"
                    aria-label={`Model for ${ROLES[entry.role] ?? entry.role}`}
                    disabled={saving === entry.role}
                    value=""
                    onChange={(event) => void choose(entry.role, event.target.value)}
                  >
                    <option value="">Change…</option>
                    {CATALOG.models
                      .filter((model) => kinds.includes(model.kind))
                      .map((model) => (
                        <option key={model.id} value={model.id}>
                          {model.name}
                        </option>
                      ))}
                  </select>
                ) : (
                  <ChatModelField role={entry.role} disabled={saving === entry.role} onSave={(model) => void choose(entry.role, model)} />
                )}
              </div>
            </li>
          );
        })}
      </ul>
      {error != null && <p className="lt-field-msg">{apiErrorMessage(error)}</p>}
    </section>
  );
}

function ChatModelField({ role, disabled, onSave }: { readonly role: string; readonly disabled: boolean; readonly onSave: (model: string) => void }) {
  const [value, setValue] = useState('');
  return (
    <form
      className="lt-inline-form"
      onSubmit={(event) => {
        event.preventDefault();
        onSave(value.trim());
        setValue('');
      }}
    >
      <input
        className="lt-input lt-mono"
        aria-label={`Chat model for ${ROLES[role] ?? role}`}
        placeholder="anthropic/claude-sonnet-5.5"
        value={value}
        disabled={disabled}
        onChange={(event) => setValue(event.target.value)}
      />
      <button type="submit" className="lt-btn lt-btn-sm" disabled={disabled}>
        Set
      </button>
    </form>
  );
}

/** Add a provider's own model: a local model, or a ComfyUI workflow template. */
function AddModel({
  scope,
  connections,
  kinds,
  onAdded,
}: {
  readonly scope: Scope;
  readonly connections: readonly Connection[];
  readonly kinds: readonly Kind[];
  readonly onAdded: (message: string) => void;
}) {
  const [connectionId, setConnectionId] = useState(connections[0]?.id ?? '');
  const [slug, setSlug] = useState('');
  const [name, setName] = useState('');
  const [kind, setKind] = useState('image');
  const [upstream, setUpstream] = useState('');
  const [template, setTemplate] = useState('');
  const [price, setPrice] = useState('0');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const connection = connections.find((entry) => entry.id === connectionId);
  const capabilities = kinds.find((entry) => entry.kind === connection?.kind)?.capabilities ?? [];

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError(null);
    let parsed: unknown = undefined;
    if (template.trim()) {
      try {
        parsed = JSON.parse(template);
      } catch {
        setError('The template is not JSON.');
        return;
      }
    }
    setSaving(true);
    try {
      const created = await apiRequest<unknown>('POST', `${API_V1}/providers/${connectionId}/models`, {
        body: {
          scope,
          slug: slug.trim(),
          name: name.trim() || undefined,
          kind,
          upstream: upstream.trim() || slug.trim(),
          priceUsd: Number(price) || 0,
          ...(parsed === undefined ? {} : { template: parsed }),
        },
      });
      setSlug('');
      setName('');
      setUpstream('');
      setTemplate('');
      onAdded(`${str(created, 'id') ?? 'The model'} is added. It shows in the Lab once its connection works.`);
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setSaving(false);
    }
  }

  return (
    <section aria-labelledby="lt-add-model">
      <div className="lt-section-head">
        <h2 id="lt-add-model">Add a model</h2>
        <p className="lt-label lt-faint">
          Run a model the catalog does not list: a ComfyUI workflow (export it with Export (API)
          and say where the prompt goes), or a model on your own server.{' '}
          <a href="/developers/docs/providers#comfyui">How templates work</a>
        </p>
      </div>
      <form className="lt-provider-add" onSubmit={(event) => void submit(event)}>
        <div className="lt-field">
          <label htmlFor="lt-model-connection">Connection</label>
          <select id="lt-model-connection" className="lt-select" value={connectionId} onChange={(event) => setConnectionId(event.target.value)}>
            {connections.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.label}
              </option>
            ))}
          </select>
        </div>
        <div className="lt-field">
          <label htmlFor="lt-model-kind">It makes</label>
          <select id="lt-model-kind" className="lt-select" value={kind} onChange={(event) => setKind(event.target.value)}>
            {['image', 'video', 'speech', 'transcription', 'music']
              .filter((option) => capabilities.includes(option))
              .map((option) => (
                <option key={option} value={option}>
                  {option}
                </option>
              ))}
          </select>
        </div>
        <div className="lt-field">
          <label htmlFor="lt-model-slug">Id, after custom/</label>
          <input id="lt-model-slug" className="lt-input lt-mono" required value={slug} pattern="[a-z0-9][a-z0-9._-]{0,79}" onChange={(event) => setSlug(event.target.value)} />
        </div>
        <div className="lt-field">
          <label htmlFor="lt-model-name">Name</label>
          <input id="lt-model-name" className="lt-input" value={name} onChange={(event) => setName(event.target.value)} />
        </div>
        <div className="lt-field">
          <label htmlFor="lt-model-upstream">The provider’s id for it</label>
          <input id="lt-model-upstream" className="lt-input lt-mono" value={upstream} onChange={(event) => setUpstream(event.target.value)} />
        </div>
        {connection?.kind === 'comfyui' && (
          <div className="lt-field">
            <label htmlFor="lt-model-template">Workflow template (JSON)</label>
            <textarea id="lt-model-template" className="lt-input lt-mono" rows={6} required value={template} onChange={(event) => setTemplate(event.target.value)} />
          </div>
        )}
        <div className="lt-field">
          <label htmlFor="lt-model-price">USD per unit (0 for your own hardware)</label>
          <input id="lt-model-price" className="lt-input" type="number" min="0" max="100" step="0.001" value={price} onChange={(event) => setPrice(event.target.value)} />
        </div>
        {error && <p className="lt-field-msg">{error}</p>}
        <button type="submit" className="lt-btn lt-btn-primary" disabled={saving || capabilities.length === 0}>
          {saving ? 'Adding…' : 'Add model'}
        </button>
      </form>
    </section>
  );
}
