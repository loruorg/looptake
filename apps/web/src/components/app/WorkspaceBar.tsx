/**
 * The workspace switcher and the usage pill, as one island (both come from `GET /me` and
 * `GET /workspaces`). The switcher renders in place at the top of the sidebar; the usage pill
 * renders through portals into the top bar, and links to the plan and billing screen.
 *
 * Loading holds the rows' height. Error shows two words, with `apiErrorMessage()` as the accessible
 * text and tooltip, and retry or sign-in.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { API_V1, apiErrorMessage, apiRequest, field, needsAccount } from '../../lib/api';
import { currentWorkspaceId, workspaceHref } from '../../lib/workspace';
import { credits, parseUsage, usageLine, usedShare } from '../../lib/usage';
import type { Usage } from '../../lib/usage';
import Icon from './Icon';

/** From this share of the month the pill says "low". */
const LOW_PERCENT = 80;

interface WorkspaceRow {
  readonly id: string;
  readonly name: string;
  /** Null while the workspace still accepts work. See the filter in `load`. */
  readonly archivedAt: string | null;
}

interface Ready {
  readonly workspaces: readonly WorkspaceRow[];
  readonly current: WorkspaceRow | null;
  readonly usage: Usage | null;
}

type State =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly data: Ready }
  | { readonly kind: 'error'; readonly message: string; readonly signIn: boolean };

function str(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function rows(value: unknown): readonly WorkspaceRow[] {
  if (!Array.isArray(value)) return [];
  const out: WorkspaceRow[] = [];
  for (const item of value) {
    const id = str(item, 'id');
    if (id === null) continue;
    out.push({ id, name: str(item, 'name') ?? id, archivedAt: str(item, 'archivedAt') });
  }
  return out;
}

/** The workspace's first letter on a pastel tile, the colour picked from its id. */
const TILE_PASTELS = ['lavender', 'mint', 'peach', 'sky', 'butter', 'rose'] as const;
function tileOf(id: string): string {
  let sum = 0;
  for (const char of id) sum = (sum * 31 + char.charCodeAt(0)) >>> 0;
  return TILE_PASTELS[sum % TILE_PASTELS.length];
}

function Tile({ workspace }: { readonly workspace: WorkspaceRow | null }) {
  const name = workspace?.name ?? '?';
  return (
    <span className="lt-ws-tile" data-pastel={workspace ? tileOf(workspace.id) : 'lavender'} aria-hidden="true">
      {name.trim().charAt(0).toUpperCase()}
    </span>
  );
}

function UsagePill({ usage }: { readonly usage: Usage }) {
  const low = usage.billing === 'plans' && usedShare(usage.balance) * 100 >= LOW_PERCENT;
  const short =
    usage.billing === 'off'
      ? usageLine(usage).replace(' provider cost this month', '')
      : usage.balance
        ? `${credits(usage.balance.left)} credits`
        : 'Credits';
  return (
    <a className="lt-usage-pill" href="/app/settings/billing" data-low={low} title={usageLine(usage)}>
      <span className="lt-usage-ring" aria-hidden="true" />
      <Icon name="wallet" size={14} />
      <span className="lt-num lt-usage-text">{short}</span>
      {low && <span className="lt-usage-flag">low</span>}
      <span className="lt-sr-only">. {usageLine(usage)}. Plan and billing.</span>
    </a>
  );
}

export default function WorkspaceBar() {
  const [state, setState] = useState<State>({ kind: 'loading' });
  const [slots, setSlots] = useState<HTMLElement[]>([]);
  const abortRef = useRef<AbortController | null>(null);
  const retryRef = useRef<HTMLButtonElement>(null);
  /** True after the first load, so a retry can move focus and a first paint does not. */
  const retriedRef = useRef(false);

  const load = useCallback(async (quiet = false) => {
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    if (!quiet) setState({ kind: 'loading' });

    try {
      const [me, list] = await Promise.all([
        apiRequest<unknown>('GET', `${API_V1}/me`, { signal: controller.signal }),
        apiRequest<unknown>('GET', `${API_V1}/workspaces`, { signal: controller.signal }),
      ]);

      const all = rows(list);
      const fallback = str(field(me, 'defaultWorkspace'), 'id');
      const selected = currentWorkspaceId() ?? fallback;
      // Archived workspaces are not choices, except the one the URL already names.
      const workspaces = all.filter((w) => w.archivedAt === null || w.id === selected);
      const current = workspaces.find((w) => w.id === selected) ?? workspaces[0] ?? null;

      setState({
        kind: 'ready',
        data: { workspaces, current, usage: parseUsage(field(me, 'usage')) },
      });
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') return;
      setState({ kind: 'error', message: apiErrorMessage(error), signIn: needsAccount(error) });
    }
  }, []);

  useEffect(() => {
    void load();
    // A finished run says so; the usage is re-read, never computed here.
    const refresh = () => void load(true);
    window.addEventListener('lt:usage', refresh);
    setSlots([...document.querySelectorAll<HTMLElement>('.lt-usage-slot')]);
    return () => {
      abortRef.current?.abort();
      window.removeEventListener('lt:usage', refresh);
    };
  }, [load]);

  // A retry that fails again leaves focus on a button that has just been re-rendered.
  useEffect(() => {
    if (state.kind === 'error' && retriedRef.current) retryRef.current?.focus();
  }, [state.kind]);

  if (state.kind === 'loading') {
    return (
      <p className="lt-ws-row lt-ws-loading" aria-busy="true">
        <span className="lt-ws-tile lt-skel" aria-hidden="true" />
        <span className="lt-skel lt-ws-skel" aria-hidden="true" />
        <span className="lt-sr-only">Loading workspace</span>
      </p>
    );
  }

  if (state.kind === 'error') {
    return (
      <p className="lt-ws-row lt-ws-fail" role="alert">
        <span aria-hidden="true" title={state.message}>
          {state.signIn ? 'Signed out' : 'Usage unavailable'}
        </span>
        <span className="lt-sr-only">{state.message}</span>
        {state.signIn ? (
          <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/sign-in">
            Sign in
          </a>
        ) : (
          <button
            type="button"
            ref={retryRef}
            className="lt-btn lt-btn-quiet lt-btn-sm"
            onClick={() => {
              retriedRef.current = true;
              void load();
            }}
          >
            Retry
          </button>
        )}
      </p>
    );
  }

  const { workspaces, current, usage } = state.data;

  return (
    <>
      {workspaces.length > 1 ? (
        <details className="lt-nav-menu lt-ws-menu">
          <summary className="lt-ws-row">
            <Tile workspace={current} />
            <span className="lt-ws-name">
              <span className="lt-sr-only">Workspace: </span>
              {current?.name ?? 'Choose a workspace'}
            </span>
            <Icon name="updown" size={14} className="lt-ws-mark" />
          </summary>
          <div className="lt-nav-pop">
            <p className="lt-label lt-faint lt-nav-pop-head">Workspaces</p>
            {workspaces.map((workspace) => {
              const here = workspace.id === current?.id;
              return (
                <a key={workspace.id} href={workspaceHref(workspace.id)} aria-current={here ? 'true' : undefined}>
                  <Tile workspace={workspace} />
                  <span className="lt-ws-name">{workspace.name}</span>
                  {/* A mark and a word, so the current row reads in greyscale and to a screen reader. */}
                  {here && (
                    <span className="lt-ws-here">
                      <Icon name="check" size={14} />
                      <span className="lt-sr-only">current</span>
                    </span>
                  )}
                  {workspace.archivedAt !== null && <span className="lt-label lt-faint">archived</span>}
                </a>
              );
            })}
          </div>
        </details>
      ) : (
        <p className="lt-ws-row">
          <Tile workspace={current} />
          <span className="lt-ws-name">
            <span className="lt-sr-only">Workspace: </span>
            {current?.name ?? 'No workspace yet'}
          </span>
        </p>
      )}

      {usage !== null && slots.map((slot) => createPortal(<UsagePill usage={usage} />, slot))}
    </>
  );
}
