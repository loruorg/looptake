/** The copy of each group of the API reference, and of each endpoint of a long group. */
import type { APIRoute, GetStaticPaths } from 'astro';
import { REFERENCE_COPIES } from '../../../lib/apiMarkdown';
import { REFERENCE } from '../../../data/docs';

export const prerender = true;

export const getStaticPaths: GetStaticPaths = () =>
  REFERENCE_COPIES.map(({ path, text }) => ({ params: { copy: path.slice(REFERENCE.href.length + 1) }, props: { text } }));

export const GET: APIRoute<{ text: string }> = ({ props }) =>
  new Response(props.text, { headers: { 'content-type': 'text/markdown; charset=utf-8' } });
