/**
 * One GET with four states, for read-only screens.
 *
 * Aborts the stale request when inputs change; keeps the previous `data` while refetching; treats
 * an abort as no error; reads the fetcher from a ref, so the caller's dependency list decides
 * when it runs.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

export interface Loaded<T> {
  /** The last successful answer, or null before the first one. Survives a refetch. */
  readonly data: T | null;
  /** True while a request is in flight, including the first one. */
  readonly pending: boolean;
  /** The last failure, cleared by a successful load. Never an abort. */
  readonly error: unknown;
  /** Run it again with the same inputs. Safe to hand straight to a retry button. */
  readonly reload: () => void;
}

export function useLoad<T>(
  run: (signal: AbortSignal) => Promise<T>,
  deps: readonly unknown[],
): Loaded<T> {
  const [data, setData] = useState<T | null>(null);
  const [pending, setPending] = useState(true);
  const [error, setError] = useState<unknown>(null);
  const [nonce, setNonce] = useState(0);

  const runRef = useRef(run);
  runRef.current = run;

  useEffect(() => {
    const controller = new AbortController();
    let live = true;
    setPending(true);
    setError(null);

    runRef.current(controller.signal).then(
      (value) => {
        if (!live) return;
        setData(value);
        setPending(false);
      },
      (cause: unknown) => {
        // An aborted request is this hook's own doing. Reporting it would tell a person their
        // filter change failed, which is the opposite of what happened.
        if (cause instanceof DOMException && cause.name === 'AbortError') return;
        if (!live) return;
        setError(cause);
        setPending(false);
      },
    );

    return () => {
      live = false;
      controller.abort();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, nonce]);

  const reload = useCallback(() => setNonce((n) => n + 1), []);

  return { data, pending, error, reload };
}
