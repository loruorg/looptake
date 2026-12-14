/**
 * `/openapi/v1.json`: the OpenAPI 3.1 document, built from the registry at build time so it moves
 * with the reference and llms.txt. Pretty-printed; the CDN compresses it.
 */
import type { APIRoute } from 'astro';
import { buildOpenApi } from '../../lib/openapi';

/** The site is `output: 'static'`, so this is the default; stated because the file is an API. */
export const prerender = true;

export const GET: APIRoute = () =>
  new Response(JSON.stringify(buildOpenApi(), null, 2), {
    headers: { 'content-type': 'application/json' },
  });
