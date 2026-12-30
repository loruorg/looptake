#!/usr/bin/env node
/**
 * Turns the showcase manifests in `content/showcase/` (JSON arrays, one file per batch) into
 * `src/data/showcase-v3.gen.ts`. Every entry is a real generation: this script only checks and
 * copies, it never fills a field.
 *
 *   node scripts/import-showcase.mjs            write the file
 *   node scripts/import-showcase.mjs --check    fail when the file is stale
 *
 * Optional clip fields: `silent` (true when the video has no sound track), `order` (a number; lower comes first in its group, before clips with no
 * order) and `replaces` (the slug of an older clip: the new clip takes its place on every page).
 *
 * A clip needs every field of `ShowcaseClip`, a group from `GROUPS`, a catalog model and media on
 * the CDN under `media/showcase/v3/`, `v4/`, `v5/` or `v6/`. An image (`kind: "image"`) needs its own smaller set. A bad
 * entry stops the import with its file and slug; nothing is half written.
 */
import { readFile, readdir, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const web = dirname(here);
const OUT = join(web, 'src/data/showcase-v3.gen.ts');
const CATALOG = join(web, '../../crates/core/src/catalog.json');
/** Showcase media lives under one of these. */
const CDN = ['v3', 'v4', 'v5', 'v6'].map((batch) => `https://cdn.looptake.com/media/showcase/${batch}/`);

/** The groups a clip may have. Each is a named slot on the site (see `src/data/home.ts`); `archive`
 * keeps a clip for the pages that name it by slug, off every slot. */
const GROUPS = ['mascots', 'viral', 'hero', 'production', 'ugc-ads', 'promos', 'images', 'explainers', 'presets', 'archive'];

const CLIP_TEXT = ['slug', 'title', 'hook', 'group', 'model', 'tier', 'prompt'];
const CLIP_MEDIA = ['video', 'preview', 'poster', 'thumb'];
const IMAGE_TEXT = ['slug', 'title', 'model', 'prompt', 'batch'];
const IMAGE_MEDIA = ['image', 'thumb'];

const DIR = join(web, 'content/showcase');
const flag = process.argv[2];

const models = new Set(JSON.parse(await readFile(CATALOG, 'utf8')).models.map((m) => m.id));
const problems = [];
const clips = [];
const images = [];
const seen = new Set();
const skipped = [];

function need(entry, where, keys, kind) {
  for (const key of keys) {
    const value = entry[key];
    const ok = kind === 'media' ? typeof value === 'string' && CDN.some((root) => value.startsWith(root)) : typeof value === 'string' && value.trim();
    if (!ok) problems.push(`${where}: ${key} ${kind === 'media' ? `is not under ${CDN.join(' or ')}` : 'is missing'}`);
  }
}

const files = (await readdir(DIR)).filter((name) => name.endsWith('.json')).sort();
for (const file of files) {
  let entries;
  try {
    entries = JSON.parse(await readFile(join(DIR, file), 'utf8'));
  } catch (error) {
    problems.push(`${file}: not JSON (${error.message})`);
    continue;
  }
  if (!Array.isArray(entries)) {
    problems.push(`${file}: not an array`);
    continue;
  }
  // The cast library's manifest (entries keyed by `handle`) belongs to Cast, not the showcase.
  if (entries.length && entries.every((entry) => entry && 'handle' in entry && !('slug' in entry))) {
    skipped.push(file);
    continue;
  }
  for (const entry of entries) {
    const where = `${file} ${entry?.slug ?? '(no slug)'}`;
    if (seen.has(entry?.slug)) problems.push(`${where}: slug used twice`);
    seen.add(entry?.slug);
    if (!models.has(entry?.model)) problems.push(`${where}: model ${entry?.model} is not in the catalog`);
    if (!(entry?.usd >= 0)) problems.push(`${where}: usd is missing`);

    if (entry?.kind === 'image') {
      need(entry, where, IMAGE_TEXT, 'text');
      need(entry, where, IMAGE_MEDIA, 'media');
      images.push({
        slug: entry.slug,
        // A still belongs to its group, or to its batch when it has none (the mascot sheets).
        group: entry.group ?? entry.batch,
        title: entry.title,
        model: entry.model,
        image: entry.image,
        thumb: entry.thumb,
        usd: entry.usd,
        ...(entry.aspect ? { aspect: entry.aspect } : {}),
        prompt: entry.prompt,
      });
      continue;
    }

    need(entry, where, CLIP_TEXT, 'text');
    need(entry, where, CLIP_MEDIA, 'media');
    if (entry.medium !== undefined) need(entry, where, ['medium'], 'media');
    if (!GROUPS.includes(entry.group)) problems.push(`${where}: group ${entry.group} is not one of ${GROUPS.join(', ')}`);
    if (!['9:16', '16:9', '1:1'].includes(entry.aspect)) problems.push(`${where}: aspect ${entry.aspect}`);
    if (!(entry.seconds > 0)) problems.push(`${where}: seconds is missing`);
    if (entry.order !== undefined && !Number.isFinite(entry.order)) problems.push(`${where}: order is not a number`);
    if (entry.replaces !== undefined && (typeof entry.replaces !== 'string' || entry.replaces === entry.slug)) {
      problems.push(`${where}: replaces must name another slug`);
    }
    clips.push({
      slug: entry.slug,
      title: entry.title,
      hook: entry.hook,
      group: entry.group,
      model: entry.model,
      tier: entry.tier,
      seconds: entry.seconds,
      usd: entry.usd,
      aspect: entry.aspect,
      video: entry.video,
      preview: entry.preview,
      ...(entry.medium ? { medium: entry.medium } : {}),
      poster: entry.poster,
      thumb: entry.thumb,
      prompt: entry.prompt,
      ...(entry.brief ? { brief: entry.brief } : {}),
      ...(Array.isArray(entry.characters) && entry.characters.length ? { characters: entry.characters } : {}),
      ...(entry.silent === true ? { silent: true } : {}),
      ...(entry.order !== undefined ? { order: entry.order } : {}),
      ...(entry.replaces ? { replaces: entry.replaces } : {}),
    });
  }
}

const replaced = clips.filter((c) => c.replaces).map((c) => c.replaces);
for (const slug of replaced.filter((slug, i) => replaced.indexOf(slug) !== i)) problems.push(`${slug}: replaced twice`);
for (const clip of clips.filter((c) => c.replaces && replaced.includes(c.slug))) problems.push(`${clip.slug}: replaces and is replaced`);

if (problems.length) {
  process.stderr.write(`import-showcase: ${problems.length} problem(s)\n${problems.map((p) => `  ${p}`).join('\n')}\n`);
  process.exit(1);
}

const rank = (clip) => clip.order ?? Number.POSITIVE_INFINITY;
const byGroup = (a, b) =>
  GROUPS.indexOf(a.group) - GROUPS.indexOf(b.group) || (rank(a) === rank(b) ? 0 : rank(a) < rank(b) ? -1 : 1) || a.slug.localeCompare(b.slug);
clips.sort(byGroup);
images.sort((a, b) => a.group.localeCompare(b.group) || a.slug.localeCompare(b.slug));

const text = `/**
 * GENERATED FILE: DO NOT EDIT. Written by \`scripts/import-showcase.mjs\` from the showcase
 * manifests in \`content/showcase/\`. Regenerate: node scripts/import-showcase.mjs
 */
import type { ShowcaseClip, ShowcaseStill } from './showcase';

export const SHOWCASE_V3: readonly ShowcaseClip[] = ${JSON.stringify(clips, null, 2)};

export const SHOWCASE_V3_IMAGES: readonly ShowcaseStill[] = ${JSON.stringify(images, null, 2)};
`;

if (flag === '--check') {
  const current = await readFile(OUT, 'utf8').catch(() => '');
  if (current !== text) {
    process.stderr.write('import-showcase: src/data/showcase-v3.gen.ts is stale. Run the import.\n');
    process.exit(1);
  }
  process.stdout.write(`import-showcase: ${clips.length} clips, ${images.length} images${skipped.length ? `, skipped ${skipped.join(', ')}` : ''}. OK\n`);
} else {
  await writeFile(OUT, text);
  process.stdout.write(
    `import-showcase: wrote ${clips.length} clips and ${images.length} images from ${files.length - skipped.length} manifest(s) in content/showcase${skipped.length ? `, skipped ${skipped.join(', ')} (not a showcase manifest)` : ''}\n`,
  );
}
