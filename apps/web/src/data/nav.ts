/**
 * Site navigation and information architecture. Header, drawer, footer and hub pages read it;
 * `scripts/check-links.mjs` reads HUBS to check every hub lists all its children.
 */

import { FREE_TOOLS } from './freeTools';

export interface NavLink {
  readonly href: string;
  readonly label: string;
  /** One line, shown in the mega-menu and on hub pages. */
  readonly blurb?: string;
}

export interface NavSection {
  readonly id: string;
  readonly label: string;
  readonly hub?: string;
  readonly links: readonly NavLink[];
}

// ── header ──

/** The source code. */
export const GITHUB_URL = 'https://github.com/looptake/looptake';

export const HEADER_SECTIONS: readonly NavSection[] = [
  {
    id: 'make',
    label: 'Make',
    links: [
      { href: '/use-cases/ai-micro-drama', label: 'AI micro-drama', blurb: 'Vertical episodes with cliffhangers.' },
      { href: '/use-cases/ai-series', label: 'AI series', blurb: 'One cast, many episodes.' },
      { href: '/use-cases/anime-character-in-real-life', label: 'Characters in real life', blurb: 'Anime characters in real scenes.' },
      { href: '/use-cases/ai-music-video', label: 'Music videos', blurb: 'Cuts on the beat of your track.' },
      { href: '/use-cases/ai-ugc-ads', label: 'UGC ads', blurb: 'Creator-style ads, labelled as AI.' },
      { href: '/use-cases/ai-product-video', label: 'Product videos', blurb: 'From a product photo to a promo.' },
      { href: '/use-cases/explainer-videos', label: 'Explainers', blurb: 'Steps and facts with motion.' },
    ],
  },
  {
    id: 'compare',
    label: 'Compare',
    links: [
      { href: '/higgsfield-alternative', label: 'Higgsfield alternative', blurb: 'Every feature, open source.' },
      { href: '/compare', label: 'All comparisons', blurb: 'Looptake against other studios.' },
      { href: '/alternatives', label: 'Alternatives', blurb: 'Switching from another tool.' },
      { href: '/best', label: 'Best-of guides', blurb: 'Tool roundups by category.' },
    ],
  },
  {
    id: 'developers',
    label: 'Developers',
    links: [
      { href: '/developers', label: 'Overview', blurb: 'API, CLI and MCP.' },
      { href: '/developers/reference', label: 'API reference', blurb: 'Every endpoint.' },
      { href: '/developers/docs/getting-started', label: 'Getting started', blurb: 'Your first job in five minutes.' },
      { href: '/developers/docs/mcp', label: 'MCP server', blurb: 'Hosted or local, for any agent.' },
      { href: '/agents', label: 'For AI agents', blurb: 'llms.txt and tool schemas.' },
    ],
  },
];

export const HEADER_PRICING: NavLink = { href: '/pricing', label: 'Pricing' };

/** Top-level links after the groups. */
export const HEADER_LINKS: readonly NavLink[] = [{ href: '/resources', label: 'Free tools' }, HEADER_PRICING];

export const HEADER_ACTIONS = {
  secondary: { href: '/app/sign-in', label: 'Sign in' },
  primary: { href: '/app/sign-up', label: 'Start free' },
} as const;

// ── footer ──

export const FOOTER_SECTIONS: readonly NavSection[] = [
  {
    id: 'studio',
    label: 'Studio',
    links: [
      { href: '/productions', label: 'Productions' },
      { href: '/camera-moves', label: 'Camera moves' },
      { href: '/effects', label: 'Effects' },
      { href: '/apps', label: 'Apps' },
      { href: '/providers', label: 'Providers' },
    ],
  },
  {
    id: 'make',
    label: 'Make',
    hub: '/use-cases',
    links: [
      ...HEADER_SECTIONS[0].links.map(({ href, label }) => ({ href, label })),
      { href: '/use-cases', label: 'All use cases' },
    ],
  },
  {
    id: 'product',
    label: 'Product',
    links: [
      { href: '/roadmap', label: 'Roadmap' },
      { href: '/pricing', label: 'Pricing' },
      { href: '/about', label: 'About' },
    ],
  },
  {
    id: 'compare',
    label: 'Compare',
    links: [
      { href: '/higgsfield-alternative', label: 'Higgsfield alternative' },
      { href: '/compare', label: 'Comparisons' },
      { href: '/alternatives', label: 'Alternatives' },
      { href: '/best', label: 'Best-of guides' },
      { href: '/best/open-source-ai-video-generators', label: 'Open-source tools' },
      { href: '/for', label: 'By industry' },
    ],
  },
  {
    id: 'developers',
    label: 'Developers',
    hub: '/developers',
    links: [
      { href: '/developers', label: 'Overview' },
      { href: '/developers/reference', label: 'API reference' },
      { href: '/developers/docs/cli', label: 'CLI' },
      { href: '/developers/docs/mcp', label: 'MCP server' },
      { href: '/agents', label: 'For AI agents' },
      { href: '/llms.txt', label: 'llms.txt' },
      { href: GITHUB_URL, label: 'GitHub' },
    ],
  },
  {
    id: 'tools',
    label: 'Tools',
    links: [
      { href: '/ai-video-generator', label: 'AI video generator' },
      { href: '/ai-ugc', label: 'AI UGC' },
      { href: '/ai-influencers', label: 'AI avatars' },
      { href: '/viral-video-remix', label: 'Video remix' },
      { href: '/clip-long-videos', label: 'Clip long videos' },
      { href: '/tiktok-automation', label: 'Automations' },
      { href: '/integrations', label: 'Integrations' },
      { href: '/for/agencies', label: 'For agencies' },
      { href: '/resources', label: 'Free tools' },
    ],
  },
  {
    id: 'learn',
    label: 'Learn',
    links: [
      { href: '/blog', label: 'Blog' },
      { href: '/how-it-works', label: 'How it works' },
      { href: '/templates', label: 'Templates' },
      { href: '/glossary', label: 'Glossary' },
      { href: '/viral-content-principles', label: 'Content principles' },
      { href: '/auto-post-to-tiktok', label: 'Post to TikTok' },
      { href: '/auto-post-to-instagram', label: 'Post to Instagram' },
      { href: '/auto-post-to-youtube', label: 'Post to YouTube' },
      { href: '/faq', label: 'FAQ' },
    ],
  },
];

// ── hubs ──

export interface Hub {
  readonly path: string;
  readonly label: string;
  /** The `src/data/` module that lists the children. */
  readonly data: string;
  /**
   * Children the hub must have. The build fails on a mismatch. `'posts'` counts the published files
   * in `src/content/blog`, because a post can arrive as one file, without a change here.
   */
  readonly expected: number | 'posts';
}

export const HUBS: readonly Hub[] = [
  { path: '/blog', label: 'Blog', data: 'blog', expected: 'posts' },
  { path: '/for', label: 'Industries', data: 'industries', expected: 12 },
  { path: '/use-cases', label: 'Use cases', data: 'usecases', expected: 10 },
  { path: '/camera-moves', label: 'Camera moves', data: 'presetPages', expected: 57 },
  { path: '/effects', label: 'Effects', data: 'presetPages', expected: 46 },
  { path: '/apps', label: 'Apps', data: 'presetPages', expected: 48 },
  { path: '/best', label: 'Best-of guides', data: 'best', expected: 9 },
  { path: '/templates', label: 'Templates', data: 'templates', expected: 4 },
  // Higgsfield's alternatives page is /higgsfield-alternative, outside the hub's folder.
  { path: '/alternatives', label: 'Alternatives', data: 'competitors', expected: 9 },
  { path: '/compare', label: 'Comparisons', data: 'competitors', expected: 10 },
  // Counts everything under /developers/: the docs plus the reference.
  { path: '/developers', label: 'Developer docs', data: 'docs', expected: 19 },
  { path: '/integrations', label: 'Integrations', data: 'integrations', expected: 5 },
];

/** Every top-level page outside a hub, so nothing is unreachable. */
export const STANDALONE_PAGES: readonly NavLink[] = [
  { href: '/', label: 'Home' },
  { href: '/productions', label: 'Productions' },
  { href: '/providers', label: 'Providers' },
  { href: '/higgsfield-alternative', label: 'Higgsfield alternative' },
  { href: '/ai-video-generator', label: 'AI video generator' },
  { href: '/viral-video-remix', label: 'Viral video remix' },
  { href: '/clip-long-videos', label: 'Clip long videos' },
  { href: '/pricing', label: 'Pricing' },
  { href: '/how-it-works', label: 'How it works' },
  { href: '/glossary', label: 'AI video glossary' },
  { href: '/ai-influencers', label: 'AI avatars and influencers' },
  { href: '/ai-ugc', label: 'AI UGC' },
  { href: '/tiktok-automation', label: 'Automations' },
  { href: '/auto-post-to-tiktok', label: 'Auto-post to TikTok' },
  { href: '/auto-post-to-instagram', label: 'Auto-post to Instagram' },
  { href: '/auto-post-to-youtube', label: 'Auto-post to YouTube' },
  { href: '/faq', label: 'FAQ' },
  { href: '/roadmap', label: 'Roadmap' },
  { href: '/agents', label: 'For AI agents' },
  { href: '/resources', label: 'Free tools' },
  ...FREE_TOOLS.map(({ href, name }) => ({ href, label: name })),
  { href: '/viral-content-principles', label: 'Viral content principles' },
  { href: '/developers', label: 'Developers' },
  { href: '/developers/reference', label: 'API reference' },
  { href: '/terms', label: 'Terms' },
  { href: '/privacy', label: 'Privacy' },
];
