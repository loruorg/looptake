/**
 * Post-build step: the Markdown copy of each page in `dist/`, at its address plus `.md` (the home
 * page at `/index.md`), for assistants and coding agents. The copy is the `<main>` of the built
 * page, so no page is left out and no copy says what its page does not. A route that makes its own
 * copy (`src/pages/developers/reference.md.ts`) keeps it.
 *
 * It also writes `page-index.json`, which the site worker reads to answer an address without a page
 * (`workers/web/src/readers.ts`).
 *
 * Leave out a part that only works on the page, or repeats it, with `data-no-copy`.
 *
 *   node scripts/markdown.mjs
 */
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ELEMENT_NODE, TEXT_NODE, parse } from 'ultrahtml';
import { copyPath, pageIndex } from '../src/lib/pageIndex.ts';

const SITE = 'https://looptake.com';
/** Many agents cut a page that they fetch at about this size. */
export const MAX_BYTES = 50 * 1024;

const NAMED = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', middot: '·', times: '×', hellip: '...', rarr: '→' };
const decode = (text) =>
  text.replace(/&(?:#(\d+)|#x([\da-f]+)|(\w+));/gi, (all, decimal, hex, name) =>
    name ? (NAMED[name] ?? all) : String.fromCodePoint(Number.parseInt(decimal ?? hex, hex ? 16 : 10)),
  );

const DROPPED = new Set(
  'script style svg template button input select textarea label fieldset nav noscript canvas video audio iframe form img picture astro-island lt-blob'.split(' '),
);
const BLOCKS = new Set(
  'address article aside blockquote details div dl figcaption figure footer h1 h2 h3 h4 h5 h6 header hr li main ol p pre section table ul'.split(' '),
);

const isText = (node) => node.type === TEXT_NODE;
const isElement = (node) => node.type === ELEMENT_NODE;
const attribute = (node, name) => (node.attributes && Object.hasOwn(node.attributes, name) ? decode(node.attributes[name]) : undefined);
const hasClass = (node, name) => (attribute(node, 'class') ?? '').split(/\s+/).includes(name);
const dropped = (node) =>
  !isText(node) &&
  (!isElement(node) ||
    DROPPED.has(node.name) ||
    ['hidden', 'data-no-copy'].some((name) => attribute(node, name) !== undefined) ||
    attribute(node, 'aria-hidden') === 'true' ||
    hasClass(node, 'lt-sr-only') ||
    hasClass(node, 'lt-anchor'));
const visible = (node) => (node.children ?? []).filter((child) => !dropped(child) && !(isText(child) && !child.value.trim()));
const squash = (text) => text.replace(/\s+/g, ' ');

/** The text of some nodes, with a space between elements that only their styling keeps apart. */
function joined(nodes, read) {
  let text = '';
  let afterElement = false;
  for (const node of nodes) {
    const part = read(node);
    if (!part) continue;
    const apart = afterElement && isElement(node) && !/\s$/.test(text) && !/^[\s.,;:!?)\]%/]/.test(part);
    text += (apart ? ' ' : '') + part;
    afterElement = isElement(node);
  }
  return text;
}
const plain = (node) => (isText(node) ? decode(node.value) : dropped(node) ? '' : joined(node.children ?? [], plain));
const words = (node) => squash(plain(node)).trim();

/** Texts that stand on their own lines on the page become sentences on one line. */
const sentences = (texts) =>
  texts.filter(Boolean).reduce((all, text) => (all ? `${all}${/[.:;,!?]$/.test(all) ? '' : '.'} ${text}` : text), '');

/** Links are absolute, and go to the copy of a page that has one. A copy has no anchors. */
function address(href, page, copies) {
  if (href.startsWith('#')) return undefined;
  const url = new URL(href, SITE + page);
  if (url.origin !== SITE || url.search || !copies.has(url.pathname)) return url.href;
  return SITE + copyPath(url.pathname);
}

function converter(page, copies) {
  const inline = (node) => {
    if (isText(node)) return squash(decode(node.value));
    if (dropped(node)) return '';
    if (node.name === 'br') return '\n';
    const inner = joined(node.children ?? [], inline);
    const text = inner.trim();
    if (!text) return inner && ' ';
    const wrap = (open, close = open) => inner.replace(text, () => open + text + close);
    if (node.name === 'a') {
      const href = address(attribute(node, 'href') ?? '', page, copies);
      // An address that is its own text stays as it is.
      if (/^https?:\/\/\S+$/.test(text)) return inner;
      return href ? wrap('[', `](${href})`) : inner;
    }
    if (node.name === 'code' || node.name === 'kbd') return wrap('`');
    if (node.name === 'strong') return wrap('**');
    if (node.name === 'em') return wrap('_');
    return inner;
  };
  const lineOf = (nodes) => squash(joined(nodes, inline)).trim();

  /** A link around several texts: the first is its name, the others describe it. */
  const isCard = (node) => node.name === 'a' && visible(node).length > 1 && visible(node).every(isElement);
  const isBlock = (node) =>
    isElement(node) && !dropped(node) && (BLOCKS.has(node.name) || isCard(node) || (node.name !== 'a' && visible(node).some(isBlock)));

  const cell = (node) => {
    const parts = visible(node);
    const text = parts.length > 1 && parts.every((part) => isElement(part) && BLOCKS.has(part.name)) ? sentences(parts.map((part) => lineOf([part]))) : lineOf(parts);
    return text.replaceAll('|', '\\|');
  };
  const table = (node) => {
    const rows = [];
    const visit = (parent) => {
      for (const child of visible(parent)) {
        if (child.name === 'tr') rows.push(visible(child).filter((c) => c.name === 'th' || c.name === 'td'));
        else visit(child);
      }
    };
    visit(node);
    const width = Math.max(0, ...rows.map((row) => row.length));
    if (width === 0) return [];
    const print = (row) => `| ${Array.from({ length: width }, (_, i) => row[i] ?? '').join(' | ')} |`;
    // A table of names and values has no header row.
    const headed = rows[0].every((c) => c.name === 'th');
    const [head, ...body] = [...(headed ? [] : [[]]), ...rows.map((row) => row.map(cell))];
    return [[print(head), `|${' --- |'.repeat(width)}`, ...body.map(print)].join('\n')];
  };
  const list = (node) =>
    visible(node)
      .filter((child) => child.name === 'li')
      .map((item, i) => {
        const mark = node.name === 'ol' ? `${i + 1}. ` : '- ';
        const own = blocks(item.children ?? []).map((part) => part.replace(/^#+ (.*)$/, '**$1**'));
        // An item that is one card is a list item already.
        if (own[0]?.startsWith('- ')) own[0] = own[0].slice(2);
        return own.length ? mark + own.join('\n').replaceAll('\n', `\n${' '.repeat(mark.length)}`) : '';
      })
      .filter(Boolean)
      .join('\n');
  const terms = (node) => {
    const rows = [];
    const visit = (parent) => {
      for (const child of visible(parent)) {
        if (child.name === 'dt') rows.push([words(child), []]);
        else if (child.name === 'dd') rows.at(-1)?.[1].push(lineOf([child]));
        else visit(child);
      }
    };
    visit(node);
    return rows.map(([term, values]) => `- ${term}: ${sentences(values)}`).join('\n');
  };
  const code = (node) => {
    const raw = (child) => (isText(child) ? decode(child.value) : (child.children ?? []).map(raw).join(''));
    const lang = /(?:^|\s)language-(\w+)/.exec(attribute(node, 'class') ?? '')?.[1] ?? '';
    return `\`\`\`${lang === 'text' || lang === 'plaintext' ? '' : lang}\n${raw(node).replace(/^\n|\s+$/g, '')}\n\`\`\``;
  };
  /** The text of a heading, with its link when the whole heading is one. */
  const heading = (node) => {
    const [only, ...rest] = visible(node);
    return only?.name === 'a' && rest.length === 0 ? lineOf([only]) : words(node);
  };
  /** A card is one link with a title and a line. On a hub, a list of them is all of the page. */
  const linkCard = (node) => {
    const parts = visible(node);
    const at = parts.findIndex((part) => /^h[2-4]$/.test(part.name) && visible(part).length === 1 && visible(part)[0].name === 'a');
    if (at < 0 || parts.some((part, i) => i !== at && part.name !== 'p' && part.name !== 'span')) return undefined;
    const rest = parts.filter((_, i) => i !== at).map((part) => lineOf([part]));
    return `- ${heading(parts[at])}${rest.some(Boolean) ? `: ${sentences(rest)}` : ''}`;
  };

  const block = (node) => {
    if (/^h[1-6]$/.test(node.name)) return [`${'#'.repeat(Number(node.name[1]))} ${heading(node)}`];
    if (isCard(node)) {
      const [title, ...rest] = visible(node).map(words).filter(Boolean);
      const href = address(attribute(node, 'href') ?? '', page, copies);
      return [`- ${href ? `[${title}](${href})` : title}${rest.length ? `: ${sentences(rest)}` : ''}`];
    }
    if (hasClass(node, 'lt-card-link-wrap')) {
      const card = linkCard(node);
      if (card) return [card];
    }
    if (hasClass(node, 'lt-code-title')) return [`${words(node)}:`];
    switch (node.name) {
      case 'hr':
        return [];
      case 'pre':
        return [code(node)];
      case 'table':
        return table(node);
      case 'ul':
      case 'ol':
        return [list(node)].filter(Boolean);
      case 'dl':
        return [terms(node)].filter(Boolean);
      case 'details': {
        // A question and its answer. The question becomes a heading.
        const summary = (node.children ?? []).find((child) => child.name === 'summary');
        const rest = (node.children ?? []).filter((child) => child !== summary);
        return [...(summary ? [`### ${words(summary)}`] : []), ...blocks(rest)];
      }
      case 'aside':
      case 'blockquote':
        return [blocks(node.children ?? []).join('\n\n').replace(/^/gm, '> ').replace(/ +$/gm, '')];
      default:
        return blocks(node.children ?? []);
    }
  };
  /** The paragraphs, headings, lists and tables of some nodes. */
  function blocks(nodes) {
    const out = [];
    let run = [];
    const flush = () => {
      const text = joined(run, inline).replace(/ *\n */g, '\n').trim();
      if (text) out.push(text);
      run = [];
    };
    for (const node of nodes) {
      if (isBlock(node)) {
        flush();
        out.push(...block(node));
      } else run.push(node);
    }
    flush();
    return out;
  }
  return blocks;
}

/** Rows of links can come as separate blocks. They are one list. */
const paragraphs = (parts) =>
  parts.reduce((all, part, i) => all + (i === 0 ? '' : /^- /.test(part) && /^- /.test(parts[i - 1]) ? '\n' : '\n\n') + part, '');

/** The parser ends a tag at the first `>`, also in an attribute value. */
const safeValues = (html) => html.replace(/="[^"]*"/g, (value) => value.replaceAll('>', '&gt;'));

/**
 * @param {string} html a built page
 * @param {string} page its path
 * @param {ReadonlySet<string>} copies the paths of all pages with a copy
 */
export function markdownOf(html, page, copies) {
  const start = html.indexOf('<main');
  const end = html.lastIndexOf('</main>');
  if (start < 0 || end < start) throw new Error(`${page}: no <main> to make the Markdown copy from.`);
  const parts = converter(page, copies)(parse(safeValues(html.slice(start, end + '</main>'.length))).children);
  const at = parts.findIndex((part) => part.startsWith('# '));
  if (at < 0) throw new Error(`${page}: no h1 for the title of the Markdown copy.`);
  const [title] = parts.splice(at, 1);
  return `${paragraphs([title, `Source: ${SITE}${page === '/' ? '' : page}`, ...parts])}\n`;
}

const textOf = (html, pattern) => decode(pattern.exec(html)?.[1] ?? '').trim();

function build() {
  const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
  const pages = readdirSync(dist, { recursive: true })
    .map((file) => file.split(sep).join('/'))
    .filter((file) => file.endsWith('.html'))
    .sort()
    .map((file) => ({ path: file === 'index.html' ? '/' : `/${file.slice(0, -'.html'.length)}`, html: readFileSync(join(dist, file), 'utf8') }))
    .filter(({ html }) => !/<meta name="robots" content="noindex/.test(html));
  const copies = new Set(pages.map(({ path }) => path));
  for (const { path, html } of pages) {
    const file = join(dist, copyPath(path));
    if (!existsSync(file)) writeFileSync(file, markdownOf(html, path, copies));
  }

  const long = readdirSync(dist, { recursive: true })
    .filter((file) => file.endsWith('.md'))
    .map((file) => ({ file, bytes: statSync(join(dist, file)).size }))
    .filter(({ bytes }) => bytes > MAX_BYTES);
  if (long.length > 0) {
    const names = long.map(({ file, bytes }) => `  /${file.split(sep).join('/')}: ${bytes} bytes`).join('\n');
    throw new Error(`These Markdown copies are over ${MAX_BYTES} bytes. Move a part to its own page, or give the page a route for its copy:\n${names}`);
  }

  const index = pageIndex(
    pages.map(({ path, html }) => ({
      path,
      title: textOf(html, /<title>([^<]*)/),
      line: textOf(html, /<meta name="description" content="([^"]*)"/),
    })),
  );
  writeFileSync(join(dist, 'page-index.json'), JSON.stringify(index));
  process.stdout.write(`markdown: ${copies.size} pages have a Markdown copy\n`);
}

if (import.meta.main) build();
