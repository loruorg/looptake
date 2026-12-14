/**
 * The sign-up screen's island: reads `?prompt=` and `?length=` in the browser (the page is
 * prerendered) and passes the next address to `AuthForm`. Uses `useSyncExternalStore` so the first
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

/** `/app/create` with the prompt and length the marketing site sent, if any. */
function readNext(): string {
  const query = new URLSearchParams(window.location.search);
  const carried = new URLSearchParams();
  const prompt = query.get('prompt')?.trim().slice(0, 600);
  const length = query.get('length');
  if (prompt) carried.set('prompt', prompt);
  if (length && ['15s', '30s', '60s'].includes(length)) carried.set('length', length);
  const tail = carried.toString();
  return tail ? `/app/create?${tail}` : '/app/create';
}

function serverNext(): string {
  return '/app/create';
}

export default function SignUpIsland() {
  const next = useSyncExternalStore(subscribe, readNext, serverNext);

  return <AuthForm mode="sign-up" next={next} />;
}
