/** The downloads: a CSV for each table and a text file for each document. */
import type { APIRoute, GetStaticPaths } from 'astro';
import { TEMPLATES, documentText, downloadHref, tableCsv, type Template } from '../../data/templates';

export const getStaticPaths = (() =>
  TEMPLATES.map((template) => ({
    params: { file: downloadHref(template).replace('/templates/', '') },
    props: { template },
  }))) satisfies GetStaticPaths;

export const GET: APIRoute<{ template: Template }> = ({ props: { template } }) =>
  new Response(template.kind === 'table' ? tableCsv(template) : documentText(template), {
    headers: { 'Content-Type': template.kind === 'table' ? 'text/csv; charset=utf-8' : 'text/plain; charset=utf-8' },
  });
