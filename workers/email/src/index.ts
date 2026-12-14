/**
 * Transactional mail for the Looptake backend.
 *
 * POST /send with `Authorization: Bearer <EMAIL_TOKEN>` and a JSON body
 * `{ to, subject, text, html?, replyTo? }`. Sends through Cloudflare Email Sending.
 */

interface SendEmail {
  send(message: {
    to: string;
    from: string;
    subject: string;
    text: string;
    html?: string;
    replyTo?: string;
  }): Promise<unknown>;
}

interface Env {
  EMAIL: SendEmail;
  EMAIL_TOKEN: string;
  FROM: string;
}

interface Body {
  to?: unknown;
  subject?: unknown;
  text?: unknown;
  html?: unknown;
  replyTo?: unknown;
}

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

function json(status: number, body: object): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
}

/** Constant-time compare so the token cannot be guessed byte by byte. */
function same(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === '/health') return json(200, { ok: true });
    if (url.pathname !== '/send' || request.method !== 'POST') return json(404, { error: 'not found' });

    const auth = request.headers.get('authorization') ?? '';
    if (!env.EMAIL_TOKEN || !same(auth, `Bearer ${env.EMAIL_TOKEN}`)) return json(401, { error: 'unauthorized' });

    let body: Body;
    try {
      body = await request.json();
    } catch {
      return json(400, { error: 'body must be JSON' });
    }
    const { to, subject, text, html, replyTo } = body;
    if (typeof to !== 'string' || !EMAIL.test(to)) return json(400, { error: 'to must be an email address' });
    if (typeof subject !== 'string' || !subject || subject.length > 200) return json(400, { error: 'subject is required' });
    if (typeof text !== 'string' || !text) return json(400, { error: 'text is required' });
    if (html !== undefined && typeof html !== 'string') return json(400, { error: 'html must be a string' });
    if (replyTo !== undefined && (typeof replyTo !== 'string' || !EMAIL.test(replyTo)))
      return json(400, { error: 'replyTo must be an email address' });

    try {
      await env.EMAIL.send({ to, from: env.FROM, subject, text, html, replyTo });
    } catch (error) {
      return json(502, { error: error instanceof Error ? error.message : 'send failed' });
    }
    return json(202, { ok: true });
  },
};
