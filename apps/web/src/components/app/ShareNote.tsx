/**
 * One line that says what priced work takes of the month: "About 2% of your month · about 23 more
 * like this", or the provider cost with billing off. Nothing while it loads or when the read fails.
 */
import { shareLine } from '../../lib/usage';
import type { PricedItem } from '../../lib/usage';
import { useShare } from './useShare';

export default function ShareNote({ items, className }: { readonly items: readonly PricedItem[]; readonly className?: string }) {
  const state = useShare(items);
  if (state.kind !== 'ready') return null;
  return <span className={className}>{shareLine(state.share, items.length)}</span>;
}
