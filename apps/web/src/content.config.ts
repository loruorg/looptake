// Content collections. Frontmatter is validated at content sync; meta lengths are checked by scripts/check-meta.mjs.
import { defineCollection } from 'astro:content';
import { glob } from 'astro/loaders';
import { z } from 'astro/zod';

const blog = defineCollection({
  loader: glob({ pattern: '*.md', base: './src/content/blog' }),
  schema: z.object({
    /** The h1 and the card title on /blog. */
    title: z.string().min(1),
    /** Meta description and card blurb. */
    description: z.string().min(1),
    /** The <title>, max 60 characters. Without it, the page uses `title`. */
    metaTitle: z.string().min(1).optional(),
    published: z.coerce.date(),
    /** Set only when a post is revised; dateModified falls back to published. */
    updated: z.coerce.date().optional(),
    /** BlogPosting keywords. Not shown on the page. */
    keywords: z.array(z.string()),
    /** Sibling post slugs for the related block. Unknown slugs are skipped. */
    related: z.array(z.string()).default([]),
    draft: z.boolean().default(false),
    /** Cover on the CDN: `.../media/blog/<slug>/cover.webp`, 1600x894. `og.jpg` (1200x630) and
     * `cover-800.webp` (800 wide) sit beside it. */
    image: z.string().url().regex(/\/cover\.webp$/).optional(),
    imageAlt: z.string().min(1).optional(),
  }).refine((data) => !data.image === !data.imageAlt, {
    message: 'image and imageAlt go together',
    path: ['imageAlt'],
  }),
});

export const collections = { blog };
