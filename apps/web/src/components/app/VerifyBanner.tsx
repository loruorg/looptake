/**
 * A small banner in the app shell while the signed-in address is not verified.
 *
 * Draws nothing until `GET /account` says `emailVerified: false`, and nothing when the read fails.
 */
import { useEffect, useState } from 'react';
import { SESSION_API, apiRequest, field } from '../../lib/api';
import { VerifyPrompt } from './VerifyPrompt';

export default function VerifyBanner() {
  const [shown, setShown] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    apiRequest<unknown>('GET', `${SESSION_API}/account`, { signal: controller.signal }).then(
      (data) => {
        if (field(data, 'emailVerified') === false) setShown(true);
      },
      () => {},
    );
    return () => controller.abort();
  }, []);

  return shown ? <VerifyPrompt lead="Verify your email address. We sent you a link." /> : null;
}
