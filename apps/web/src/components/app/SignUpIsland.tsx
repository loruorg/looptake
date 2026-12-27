/**
 * The sign-up screen's island: reads what a form on the site sent (the page is prerendered) and
 * passes the next address to `AuthForm`. Uses `useSyncExternalStore` so the first
 * client render has it and the inputs are not remounted.
 */
import { useSyncExternalStore } from 'react';
import AuthForm from './AuthForm';

/**
 * The query string never changes for the life of this page: there is no in-page navigation
 * here, so there is nothing to subscribe to and the unsubscribe is a no-op.
 */
function subscribe(): () => void {
  return () => {};
}

/** An address with the parameters that have a value. */
function carry(path: string, values: Readonly<Record<string, string | undefined>>): string | undefined {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(values)) if (value) query.set(key, value);
  return query.size ? `${path}?${query}` : undefined;
}

/**
 * Where the marketing site's form leads: a new production for the home page's `?idea=` (with its
 * `?template=`), Create for a `?prompt=` and `?length=`. With neither, `AuthForm` picks.
 */
function readNext(): string | undefined {
  const query = new URLSearchParams(window.location.search);
  const text = (key: string) => query.get(key)?.trim().slice(0, 600) || undefined;
  const template = query.get('template') ?? '';
  const length = query.get('length') ?? '';
  return (
    carry('/app/productions', { template: /^[a-z-]{1,40}$/.test(template) ? template : undefined, idea: text('idea') }) ??
    carry('/app/create', { prompt: text('prompt'), length: ['15s', '30s', '60s'].includes(length) ? length : undefined })
  );
}

function serverNext(): undefined {
  return undefined;
}

export default function SignUpIsland() {
  const next = useSyncExternalStore(subscribe, readNext, serverNext);

  return <AuthForm mode="sign-up" next={next} />;
}
