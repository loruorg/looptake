/**
 * The team's ViceVox status, loaded once per page and shared by every component that asks, plus
 * the OAuth start and the result ViceVox's return carries.
 */
import { useCallback, useEffect, useState, useSyncExternalStore } from 'react';
import {
  fetchViceVoxStatus,
  readViceVoxResult,
  returnToFor,
  startViceVoxOAuth,
  viceVoxErrorMessage,
} from '../../lib/vicevox';
import type { ViceVoxResult, ViceVoxStatus } from '../../lib/vicevox';

export interface ViceVoxState {
  /** Null before the first answer. */
  readonly data: ViceVoxStatus | null;
  readonly error: unknown;
}

const EMPTY: ViceVoxState = { data: null, error: null };

let state: ViceVoxState = EMPTY;
let started = false;
const listeners = new Set<() => void>();

function publish(next: ViceVoxState): void {
  state = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Reads the status again. Keeps the last answer until the new one comes. */
export function reloadViceVoxStatus(): void {
  started = true;
  fetchViceVoxStatus().then(
    (data) => publish({ data, error: null }),
    (error: unknown) => publish({ data: state.data, error }),
  );
}

/** Puts an answer the page already has (connect, disconnect) in place of a new read. */
export function setViceVoxStatus(data: ViceVoxStatus): void {
  started = true;
  publish({ data, error: null });
}

/** The shared status. The first caller on a page starts the read. */
export function useViceVoxStatus(): ViceVoxState {
  const current = useSyncExternalStore(subscribe, () => state, () => EMPTY);
  useEffect(() => {
    if (!started) reloadViceVoxStatus();
  }, []);
  return current;
}

/**
 * The result ViceVox's return put in the address, read once per page and removed from it. Only
 * the first component that asks shows it, so the page shows it once.
 */
let result: ViceVoxResult | null | undefined;
let resultOwner: string | null = null;

export function useViceVoxResult(owner: string): ViceVoxResult | null {
  const [shown, setShown] = useState<ViceVoxResult | null>(null);
  useEffect(() => {
    if (result === undefined) {
      const found = readViceVoxResult(window.location.search);
      result = found?.result ?? null;
      if (found) {
        const { pathname, hash } = window.location;
        window.history.replaceState(window.history.state, '', `${pathname}${found.search}${hash}`);
      }
    }
    if (result === null) return;
    if (resultOwner === null) resultOwner = owner;
    if (resultOwner === owner) setShown(result);
  }, [owner]);
  return shown;
}

/** Starts OAuth and leaves for ViceVox. `busy` stays true while the page leaves. */
export function useViceVoxOAuth(): { readonly start: () => void; readonly busy: boolean; readonly error: string | null } {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const start = useCallback(() => {
    setBusy(true);
    setError(null);
    startViceVoxOAuth(returnToFor(window.location.pathname, window.location.search)).then(
      (url) => window.location.assign(url),
      (cause: unknown) => {
        setError(viceVoxErrorMessage(cause));
        setBusy(false);
      },
    );
  }, []);
  return { start, busy, error };
}
