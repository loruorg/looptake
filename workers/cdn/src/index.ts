/**
 * cdn.looptake.com: public, cached reads of `media/*` from the private B2 bucket.
 * Every other prefix (scratch, invoices, likeness) stays private and is only reachable through
 * presigned URLs minted by the API.
 */
import { AwsClient } from 'aws4fetch';

interface Env {
  S3_ENDPOINT: string;
  S3_REGION: string;
  S3_BUCKET: string;
  S3_KEY_ID: string;
  S3_SECRET: string;
}

const KEY = /^\/media\/[A-Za-z0-9._\/-]+$/;
const PASS = ['content-type', 'content-length', 'content-range', 'accept-ranges', 'etag', 'last-modified'];

export default {
  async fetch(request: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
    if (request.method !== 'GET' && request.method !== 'HEAD') return new Response(null, { status: 405 });
    const url = new URL(request.url);
    if (!KEY.test(url.pathname) || url.pathname.includes('..')) return new Response('not found', { status: 404 });

    const head = request.method === 'HEAD';
    const ranged = request.headers.has('range');
    const cache = caches.default;
    const cacheKey = new Request(url.origin + url.pathname, { method: 'GET' });
    if (!ranged) {
      const hit = await cache.match(cacheKey);
      if (hit) return head ? new Response(null, hit) : hit;
    }

    // Always a GET: Cloudflare sends a HEAD to the origin as a GET, which breaks a signature made for
    // HEAD, and the bucket then answers 403.
    const aws = new AwsClient({ accessKeyId: env.S3_KEY_ID, secretAccessKey: env.S3_SECRET, service: 's3', region: env.S3_REGION });
    const origin = await aws.fetch(`${env.S3_ENDPOINT}/${env.S3_BUCKET}${url.pathname}`, {
      headers: ranged ? { range: request.headers.get('range')! } : {},
    });
    if (origin.status === 404 || origin.status === 403) return new Response('not found', { status: 404 });

    const headers = new Headers();
    for (const name of PASS) {
      const value = origin.headers.get(name);
      if (value) headers.set(name, value);
    }
    headers.set('cache-control', 'public, max-age=31536000, immutable');
    headers.set('access-control-allow-origin', '*');
    headers.set('x-content-type-options', 'nosniff');
    if (head) {
      ctx.waitUntil(origin.body?.cancel() ?? Promise.resolve());
      return new Response(null, { status: origin.status, headers });
    }
    const response = new Response(origin.body, { status: origin.status, headers });
    if (!ranged && origin.status === 200) ctx.waitUntil(cache.put(cacheKey, response.clone()));
    return response;
  },
};
