/**
 * The language routing rules: which path a link goes to from a page in another language, what
 * the switcher offers, and which `hreflang` alternates a page declares. A wrong answer here is a
 * broken link on seven copies of a page, or a search engine told two pages are not the same page.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  DEFAULT_LOCALE,
  LOCALES,
  LOCALE_INFO,
  PREFIXED_LOCALES,
  TRANSLATED_PATHS,
  alternates,
  isLocale,
  isTranslated,
  localizeHref,
  splitPath,
  switchHref,
} from '../../src/i18n/locales';

test('English is the default and the only language without a prefix', () => {
  assert.equal(DEFAULT_LOCALE, 'en');
  assert.deepEqual([...PREFIXED_LOCALES], LOCALES.filter((l) => l !== 'en'));
  assert.equal(PREFIXED_LOCALES.length, 7);
});

test('every language has a BCP 47 tag, a name and an Open Graph locale', () => {
  for (const l of LOCALES) {
    assert.match(LOCALE_INFO[l].tag, /^[a-z]{2}(-[A-Z]{2})?$/);
    assert.ok(LOCALE_INFO[l].name);
    assert.match(LOCALE_INFO[l].og, /^[a-z]{2}_[A-Z]{2}$/);
  }
  assert.equal(LOCALE_INFO['zh-tw'].tag, 'zh-TW');
  assert.equal(LOCALE_INFO['pt-br'].tag, 'pt-BR');
});

test('isLocale accepts the site languages only', () => {
  assert.ok(isLocale('ja'));
  assert.ok(isLocale('zh-cn'));
  assert.ok(!isLocale('zh'));
  assert.ok(!isLocale('models'));
});

test('splitPath reads the language and the English path', () => {
  assert.deepEqual(splitPath('/ja/pricing'), { lang: 'ja', path: '/pricing' });
  assert.deepEqual(splitPath('/ja'), { lang: 'ja', path: '/' });
  assert.deepEqual(splitPath('/zh-tw/models.html'), { lang: 'zh-tw', path: '/models' });
  assert.deepEqual(splitPath('/pricing/'), { lang: 'en', path: '/pricing' });
  assert.deepEqual(splitPath('/'), { lang: 'en', path: '/' });
  assert.deepEqual(splitPath('/models/google/veo-3.1'), { lang: 'en', path: '/models/google/veo-3.1' });
});

test('the translated pages are home, pricing and the models index', () => {
  assert.deepEqual([...TRANSLATED_PATHS], ['/', '/pricing', '/models']);
  assert.ok(isTranslated('/models?kind=video'));
  assert.ok(!isTranslated('/models/google/veo-3.1'));
  assert.ok(!isTranslated('/blog'));
});

test('localizeHref prefixes translated pages and keeps every other link English', () => {
  assert.equal(localizeHref('/', 'de'), '/de');
  assert.equal(localizeHref('/pricing', 'de'), '/de/pricing');
  assert.equal(localizeHref('/models?kind=image#list', 'ko'), '/ko/models?kind=image#list');
  assert.equal(localizeHref('/blog', 'ko'), '/blog');
  assert.equal(localizeHref('/app/lab?recipe=x', 'ja'), '/app/lab?recipe=x');
  assert.equal(localizeHref('/pricing', 'en'), '/pricing');
  assert.equal(localizeHref('mailto:a@b.c', 'es'), 'mailto:a@b.c');
});

test('the switcher keeps a translated page and sends an English-only page home', () => {
  assert.equal(switchHref('/ja/pricing', 'es'), '/es/pricing');
  assert.equal(switchHref('/ja/pricing', 'en'), '/pricing');
  assert.equal(switchHref('/blog/ai-video-looks', 'ja'), '/ja');
  assert.equal(switchHref('/blog/ai-video-looks', 'en'), '/');
});

test('a translated page lists every language and x-default; other pages list none', () => {
  const list = alternates('/pricing');
  assert.equal(list.length, LOCALES.length + 1);
  assert.deepEqual(list.find((a) => a.hreflang === 'pt-BR'), { hreflang: 'pt-BR', href: '/pt-br/pricing' });
  assert.deepEqual(list.at(-1), { hreflang: 'x-default', href: '/pricing' });
  assert.deepEqual(alternates('/'), [...LOCALES.map((l) => ({ hreflang: LOCALE_INFO[l].tag, href: localizeHref('/', l) })), { hreflang: 'x-default', href: '/' }]);
  assert.deepEqual(alternates('/blog'), []);
});
