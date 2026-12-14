/** /llms-full.txt: every endpoint, guide and page in one file, generated from the data modules. */
import type { APIRoute } from 'astro';
import { buildLlmsFullTxt } from '../lib/llms';

export const prerender = true;

export const GET: APIRoute = async () =>
  new Response(await buildLlmsFullTxt(), {
    headers: { 'content-type': 'text/plain; charset=utf-8' },
  });
