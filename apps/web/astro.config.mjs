// @ts-check
import { readdirSync, readFileSync } from 'node:fs';
import { defineConfig } from 'astro/config';
import react from '@astrojs/react';
import sitemap from '@astrojs/sitemap';
import { satteri } from '@astrojs/markdown-satteri';
import tailwindcss from '@tailwindcss/vite';
import { embedHtml } from './src/lib/embeds.ts';

/**
 * Heading anchors for markdown bodies: every `h2` and `h3` gets an id and a `#` self-link
 * (styled by `.lt-anchor` in `global.css`).
 *
 * A hast plugin, since Sätteri is Astro's markdown processor. Runs before Astro's heading-id
 * plugin, which keeps existing ids; so `headings[].text` ends with `#`, which
 * `src/pages/blog/[...slug].astro` trims.
 */

/** The state key on the per-document data bag. Namespaced: the bag is shared by every plugin. */
const SLUG_STATE = 'looptakeHeadingSlugs';

/**
 * Lowercase, non-alphanumerics to single hyphens, no leading or trailing hyphen.
 *
 * @param {string} text
 * @returns {string}
 */
function slugify(text) {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}

/** @type {import('satteri').HastPluginDefinition} */
const headingAnchors = {
  name: 'looptake-heading-anchors',
  element: {
    filter: ['h2', 'h3'],
    visit(node, ctx) {
      const text = ctx.textContent(node).trim();

      /*
        Duplicate titles get numbered ids. The counter is on `ctx.data`, so it restarts per file.
      */
      const existing = ctx.data[SLUG_STATE];
      const seen = existing instanceof Map ? existing : new Map();
      if (!(existing instanceof Map)) ctx.data[SLUG_STATE] = seen;

      const base = slugify(text) || 'section';
      const taken = seen.get(base) ?? 0;
      seen.set(base, taken + 1);

      // An id an author wrote by hand wins. Overwriting one would break whatever already
      // links to it, which is the entire thing a hand-written id is for.
      const declared = node.properties?.id;
      const id =
        typeof declared === 'string' && declared
          ? declared
          : taken === 0
            ? base
            : `${base}-${taken}`;
      if (id !== declared) ctx.setProperty(node, 'id', id);

      ctx.appendChild(node, {
        type: 'element',
        tagName: 'a',
        properties: {
          className: ['lt-anchor'],
          href: `#${id}`,
          // The anchor's own text is one character, so the accessible name has to come from
          // somewhere else. A list of links all named "#" is a list of nothing.
          'aria-label': `Permalink to ${text}`,
        },
        children: [{ type: 'text', value: '#' }],
      });
    },
  },
};

/**
 * Showcase media and catalog tables in markdown: a paragraph holding only `![caption](clip:slug)`
 * (or another scheme from `src/lib/embeds.ts`) becomes that figure, built from the same data as
 * the site, so a post never quotes a stale price or a missing clip.
 */
/** @type {import('satteri').HastPluginDefinition} */
const showcaseEmbeds = {
  name: 'looptake-showcase-embeds',
  element: {
    filter: ['p'],
    visit(node, ctx) {
      const children = (node.children ?? []).filter(
        (child) => !(child.type === 'text' && !child.value.trim()),
      );
      const only = children[0];
      if (children.length !== 1 || only.type !== 'element' || only.tagName !== 'img') return;
      const src = String(only.properties?.src ?? '');
      const html = embedHtml(src, String(only.properties?.alt ?? ''));
      if (html) ctx.replaceNode(node, { type: 'raw', value: html });
    },
  },
};

/**
 * Images in posts load when they come near the screen. Those of the blog's own set all have one size,
 * so the page keeps their place before they load.
 */
const OWN_IMAGE = /^https:\/\/cdn\.looptake\.com\/media\/blog\/[^/]+\/inline-\d+\.webp$/;

/** @type {import('satteri').HastPluginDefinition} */
const postImages = {
  name: 'looptake-post-images',
  element: {
    filter: ['img'],
    visit(node, ctx) {
      ctx.setProperty(node, 'loading', 'lazy');
      ctx.setProperty(node, 'decoding', 'async');
      if (!OWN_IMAGE.test(String(node.properties?.src ?? ''))) return;
      ctx.setProperty(node, 'width', 1376);
      ctx.setProperty(node, 'height', 768);
    },
  },
};

/**
 * Wraps markdown tables in `.lt-table-wrap` and adds `.lt-table`, so they scroll on narrow screens
 * instead of being clipped. The wrapper is a focusable `role="region"` named after the preceding
 * heading (with the `#` from `headingAnchors` trimmed).
 */
const LAST_HEADING = 'looptakeLastHeading';

/** @type {import('satteri').HastPluginDefinition} */
const tableWrappers = {
  name: 'looptake-table-wrappers',
  element: {
    filter: ['h2', 'h3', 'table'],
    visit(node, ctx) {
      if (node.tagName !== 'table') {
        ctx.data[LAST_HEADING] = ctx.textContent(node).replace(/#$/, '').trim();
        return;
      }

      ctx.setProperty(node, 'className', ['lt-table']);

      const heading = ctx.data[LAST_HEADING];
      ctx.wrapNode(node, {
        type: 'element',
        tagName: 'div',
        properties: {
          className: ['lt-table-wrap'],
          tabIndex: 0,
          role: 'region',
          'aria-label': typeof heading === 'string' && heading ? `Table: ${heading}` : 'Table',
        },
        children: [],
      });
    },
  },
};

/**
 * `lastmod`, only where a real date exists: blog posts (`updated` or `published`). Other pages
 * are generated from data with no per-entry date, so they get none; a build timestamp would be an
 * unreliable signal. Frontmatter is read with a regex, since `getCollection` is not available here.
 */
const BLOG_DIR = new URL('./src/content/blog/', import.meta.url);

/** @type {Map<string, string>} slug → ISO date */
const BLOG_LASTMOD = new Map(
  readdirSync(BLOG_DIR)
    .filter((name) => name.endsWith('.md'))
    .flatMap((name) => {
      const head = readFileSync(new URL(name, BLOG_DIR), 'utf8').split('---')[1] ?? '';
      // `updated` wins where it exists; it is set only on a genuine revision, which is exactly
      // what `lastmod` means. Quoted and unquoted YAML dates both land here.
      /** @param {string} key */
      const stamp = (key) => head.match(new RegExp(`^${key}:\\s*['"]?([0-9-]{10})`, 'm'))?.[1];
      const date = stamp('updated') ?? stamp('published');
      return date ? [[name.slice(0, -3), new Date(`${date}T00:00:00Z`).toISOString()]] : [];
    })
);

/**
 * Static output on Cloudflare Pages: every route is prerendered to `dist/`, with no SSR. The API
 * is a separate origin, and signed-in features are client-side islands under /app.
 */
export default defineConfig({
  site: 'https://looptake.com',
  output: 'static',
  trailingSlash: 'never',
  build: {
    /**
     * One external stylesheet, never inline: a hashed inline `<style>` would make the browser
     * drop `'unsafe-inline'` from `style-src` and break every `style` attribute.
     */
    inlineStylesheets: 'never',
    format: 'file',
  },
  integrations: [
    /**
     * React, for islands only (the routes under /app and the free tools).
     */
    react(),
    sitemap({
      /**
       * Kept out of the sitemap: `/app` (and its subpaths), `/review`, `/report`, `/s`, `/embed` and
       * the 404 pages. `/app` is `noindex` but not disallowed in robots.txt, so crawlers can read the
       * `noindex`. The other four stand in for token URLs, which must never be listed.
       */
      filter: (page) => {
        const path = new URL(page).pathname;
        return !/^\/(app|review|report|s|embed)(\/|$)/.test(path) && !/(^|\/)404$/.test(path);
      },
      /**
       * The translated pages (home, pricing, models) are listed with their twins as alternates.
       * Keys are the URL prefixes in `src/i18n/locales.ts`; values are the hreflang tags.
       */
      i18n: {
        defaultLocale: 'en',
        locales: { en: 'en', ko: 'ko', ja: 'ja', 'zh-cn': 'zh-CN', 'zh-tw': 'zh-TW', es: 'es', 'pt-br': 'pt-BR', de: 'de' },
      },
      /**
       * No `changefreq` (ignored by Google). `lastmod` only where real; see `BLOG_LASTMOD`.
       */
      serialize: (item) => {
        const slug = new URL(item.url).pathname.match(/^\/blog\/(.+)$/)?.[1];
        const lastmod = slug ? BLOG_LASTMOD.get(slug) : undefined;
        return lastmod ? { ...item, lastmod } : item;
      },
    }),
  ],
  /**
   * Content Security Policy, the generated half: per-page hashes for Astro's inline scripts in a
   * meta policy (`public/_headers` omits `script-src`, since header and meta policies intersect).
   *
   * Astro also hashes its inline `astro-island` style, which disables `'unsafe-inline'` in
   * `style-src`; `style-src-attr` keeps `style` attributes working.
   */
  security: {
    csp: {
      algorithm: 'SHA-256',
      styleDirective: {
        resources: [
          { resource: "'self'", kind: 'element' },
          { resource: "'unsafe-inline'", kind: 'attribute' },
        ],
      },
    },
  },
  /**
   * Markdown, for the blog and the playbooks. Prism, not Shiki: Shiki colours tokens with inline
   * `style` attributes; Prism emits classes coloured from the palette in `global.css`.
   */
  markdown: {
    syntaxHighlight: 'prism',
    /*
     * GFM (tables, strikethrough) and smart punctuation, set on the processor; the `markdown.*`
     * keys are deprecated.
     */
    processor: satteri({
      features: { gfm: true, smartPunctuation: true },
      hastPlugins: [showcaseEmbeds, headingAnchors, tableWrappers, postImages],
    }),
  },
  vite: {
    plugins: [tailwindcss()],
  },
});
