/** /llms.txt: the short index for agents. */
import type { APIRoute } from 'astro';
import { buildLlmsTxt } from '../lib/llms';

export const prerender = true;

export const GET: APIRoute = async () =>
  new Response(await buildLlmsTxt(), {
    headers: { 'content-type': 'text/plain; charset=utf-8' },
  });
