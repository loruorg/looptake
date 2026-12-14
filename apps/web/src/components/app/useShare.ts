/**
 * What priced work would take of the month, asked again whenever the items change. The screen
 * prices the work from the catalog or the flat price table; the API answers the share, so the
 * plan's budget never reaches the browser.
 */
import { useEffect, useState } from 'react';
import { estimateShare } from '../../lib/usage';
import type { PricedItem, Share } from '../../lib/usage';

export type ShareState =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready'; readonly share: Share }
  | { readonly kind: 'error' };

/** Waits this long after the last change before it asks. */
const DEBOUNCE_MS = 250;

export function useShare(items: readonly PricedItem[]): ShareState {
  const [state, setState] = useState<ShareState>({ kind: 'loading' });
  const key = JSON.stringify(items);
  useEffect(() => {
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      estimateShare(JSON.parse(key) as PricedItem[], controller.signal).then(
        (share) => setState({ kind: 'ready', share }),
        (error: unknown) => {
          if (!(error instanceof DOMException && error.name === 'AbortError')) setState({ kind: 'error' });
        },
      );
    }, DEBOUNCE_MS);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [key]);
  return state;
}

/** The share of flat-priced work: `units` of a kind at its unit price. */
export function flatItems(kind: string, usd: number, units = 1): readonly PricedItem[] {
  return [{ model: kind, tier: '*', usd: usd * units }];
}
