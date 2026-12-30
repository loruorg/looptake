/** /developers/reference.md: the index of the API reference for agents. */
import type { APIRoute } from 'astro';
import { referenceIndex } from '../../lib/apiMarkdown';

export const prerender = true;

export const GET: APIRoute = () => new Response(referenceIndex(), { headers: { 'content-type': 'text/markdown; charset=utf-8' } });
