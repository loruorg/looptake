/**
 * The characters of the home page. Nothing loads before the page has, and nothing at all under
 * reduced motion or with Save-Data: the still drawings stay.
 */
import { quiet } from '../../cast/director';

export function startGags(): void {
  if (quiet()) return;
  const begin = () => {
    const go = () => void import('./all').then(({ startAll }) => startAll());
    if ('requestIdleCallback' in window) requestIdleCallback(go, { timeout: 1500 });
    else setTimeout(go, 300);
  };
  if (document.readyState === 'complete') begin();
  else addEventListener('load', begin, { once: true });
}
