/**
 * The dictionaries. Every language is typed against `en.ts`, which catches a missing static key
 * at `npm run check`; these tests catch what types cannot: a keyed record with a missing or extra
 * entry, an array of another length, a `{placeholder}` dropped or renamed in translation, a link
 * pointed somewhere else, a dash the copy rules forbid, and an empty string.
 *
 * Showcase clips, best-for lines and tags change with the data, so a language may lack one and
 * shows English for it; it may not keep one English no longer has.
 */
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { DICTIONARIES, fmt, num, t, tokens } from '../../src/i18n/index';
import { en } from '../../src/i18n/en';
import { LOCALES } from '../../src/i18n/locales';

/** Records keyed by data that a translation may trail behind. */
const TRAILING = new Set(['showcase', 'bestFor', 'tags']);

const holders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
const links = (s: string) => [...s.matchAll(/\]\(([^)]+)\)/g)].map((m) => m[1]);

/** Every problem in `tr` against `base`, as "path: problem". */
function compare(base: unknown, tr: unknown, path: string, out: string[], trailing = false): void {
  if (typeof base === 'string') {
    if (typeof tr !== 'string') return void out.push(`${path}: not a string`);
    if (!tr.trim()) out.push(`${path}: empty`);
    if (holders(base).join() !== holders(tr).join()) out.push(`${path}: placeholders differ`);
    if (links(base).join() !== links(tr).join()) out.push(`${path}: link targets differ`);
    if (/[—–]/.test(tr)) out.push(`${path}: dash`);
    return;
  }
  if (Array.isArray(base)) {
    if (!Array.isArray(tr) || tr.length !== base.length) return void out.push(`${path}: length differs`);
    base.forEach((item, i) => compare(item, tr[i], `${path}[${i}]`, out));
    return;
  }
  if (base && typeof base === 'object') {
    if (!tr || typeof tr !== 'object') return void out.push(`${path}: missing`);
    const b = base as Record<string, unknown>;
    const o = tr as Record<string, unknown>;
    for (const key of Object.keys(b)) {
      const child = `${path}.${key}`;
      if (!(key in o)) {
        if (!trailing) out.push(`${child}: missing`);
        continue;
      }
      compare(b[key], o[key], child, out, TRAILING.has(key));
    }
    for (const key of Object.keys(o)) if (!(key in b)) out.push(`${path}.${key}: not in English`);
  }
}

for (const lang of LOCALES.filter((l) => l !== 'en')) {
  test(`${lang} has every key, placeholder and link of English`, () => {
    const problems: string[] = [];
    compare(en, DICTIONARIES[lang], lang, problems);
    assert.deepEqual(problems, []);
  });
}

test('English copy has no dash the copy rules forbid', () => {
  const problems: string[] = [];
  compare(en, en, 'en', problems);
  assert.deepEqual(problems, []);
});

test('every format of the start bar is a production template', () => {
  const file = new URL('../../../../crates/core/src/production/templates.json', import.meta.url);
  const templates = (JSON.parse(readFileSync(file, 'utf8')) as { id: string }[]).map((template) => template.id);
  for (const id of Object.keys(en.home.hero.formats)) assert.ok(templates.includes(id), id);
});

test('the product names stay in English in every language', () => {
  for (const lang of LOCALES) {
    const dict = DICTIONARIES[lang];
    assert.match(dict.home.hero.formats['ugc-ad'], /UGC/, lang);
    assert.match(dict.home.hero.title, /Higgsfield/, lang);
    assert.match(dict.pricing.features.paid.join(' '), /ViceVox/, lang);
  }
});

test('no pricing copy names a model maker or a model', () => {
  for (const lang of LOCALES) {
    const pricing = JSON.stringify(DICTIONARIES[lang].pricing);
    assert.doesNotMatch(pricing, /Seedance|Nano Banana|Kling|Veo|Flux|Grok|Google|ByteDance|OpenAI/i, lang);
  }
});

test('t() falls back to English for a keyed entry a language lacks', () => {
  const slug = Object.keys(en.showcase)[0];
  const ja = t('ja');
  assert.ok(ja.showcase[slug]);
  assert.equal(t('en'), en);
  assert.equal(t('de'), t('de'), 'the merged dictionary is built once');
});

test('fmt fills placeholders and leaves an unknown one visible', () => {
  assert.equal(fmt('{n} credits', { n: '1,000' }), '1,000 credits');
  assert.equal(fmt('Run {count} models', { count: 4 }), 'Run 4 models');
  assert.equal(fmt('{a} and {b}', { a: 1 }), '1 and {b}');
});

test('tokens splits copy at its placeholders', () => {
  assert.deepEqual(tokens('{A} walks into {B}.'), [{ key: 'A' }, { text: ' walks into ' }, { key: 'B' }, { text: '.' }]);
  assert.deepEqual(tokens('plain'), [{ text: 'plain' }]);
});

test('num groups digits the way the language does', () => {
  assert.equal(num(1000, 'en'), '1,000');
  assert.equal(num(1000, 'de'), '1.000');
  assert.equal(num(5000, 'ja'), '5,000');
});
