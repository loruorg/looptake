/** The developer docs, in reading order. Sidebar, pager, hub and llms files render from this. */
import { ERROR_TYPE_COUNT, SCOPE_COUNT } from './api-spec';

export type DocGroupId = 'start' | 'loop' | 'operate' | 'tooling';

export interface DocGroup {
  readonly id: DocGroupId;
  readonly label: string;
}

export const DOC_GROUPS: readonly DocGroup[] = [
  { id: 'start', label: 'Start here' },
  { id: 'loop', label: 'Create and post' },
  { id: 'operate', label: 'Operate' },
  { id: 'tooling', label: 'CLI and MCP' },
];

export interface DocPage {
  /** URL segment under /developers/docs. Never renamed. */
  readonly slug: string;
  /** Sidebar label. */
  readonly label: string;
  /** The h1. */
  readonly title: string;
  /** The <title>, 60 characters or fewer, unique site-wide. */
  readonly metaTitle: string;
  /** 130 to 165 characters. */
  readonly metaDescription: string;
  readonly lede: string;
  readonly group: DocGroupId;
}

export const DOCS: readonly DocPage[] = [
  {
    slug: 'getting-started',
    label: 'Getting started',
    title: 'Getting started',
    metaTitle: 'Getting started with the Looptake API',
    metaDescription:
      'Get an API key, check it and make a video with curl or the CLI. Then connect a coding agent, write post ideas and schedule one through ViceVox with the Looptake API.',
    lede: 'From an API key to a finished video, with curl, the CLI or your agent.',
    group: 'start',
  },
  {
    slug: 'authentication',
    label: 'Authentication',
    title: 'Authentication and scopes',
    metaTitle: 'Looptake API authentication and scopes',
    metaDescription: `How Looptake API keys work: the lt_live_ prefix, the Bearer and X-API-Key headers, all ${SCOPE_COUNT} scopes, test keys, rotation, and the 401 and 403 errors you can get.`,
    lede: 'Keys belong to a team and carry a fixed set of scopes.',
    group: 'start',
  },
  {
    slug: 'generations',
    label: 'Generations',
    title: 'Generations',
    metaTitle: 'Generations API: AI video ideas and decks',
    metaDescription:
      'Generate short-form video ideas with hooks, scripts and captions from your brand, read the deck behind each one, accept it, and create A/B hook variants by API.',
    lede: 'A generation is a video idea: hook, caption, hashtags, hook score and, for template formats, the deck that renders it.',
    group: 'loop',
  },
  {
    slug: 'posts-and-scheduling',
    label: 'Posts and scheduling',
    title: 'Posts and scheduling',
    metaTitle: 'Posts and scheduling with the Looptake API',
    metaDescription:
      'Create, preview, schedule and publish videos through direct accounts or ViceVox. Content sources, visibility, editing and results.',
    lede: 'One endpoint creates a post for any mix of connected accounts and reports one result per account.',
    group: 'loop',
  },
  {
    slug: 'automations',
    label: 'Automations',
    title: 'Automations',
    metaTitle: 'Automations API: a month of videos at once',
    metaDescription:
      'Create a posting cadence, generate every slot, review the batch, then launch and extend it. The automation status machine and the call that is legal at each step.',
    lede: 'An automation is a cadence plus target accounts. It generates a whole run and publishes nothing until you launch it.',
    group: 'loop',
  },
  {
    slug: 'influencers',
    label: 'AI avatars',
    title: 'AI avatars and influencers',
    metaTitle: 'AI avatars API: presenters and talking heads',
    metaDescription:
      'Create a reusable AI avatar, render lip-synced talking-head videos from a script, and poll each job until it is ready. A failed render uses nothing.',
    lede: 'Create a presenter once and render talking-head videos from it. Renders are asynchronous and priced per second.',
    group: 'loop',
  },
  {
    slug: 'lab',
    label: 'Lab',
    title: 'The Lab: every model, one plan',
    metaTitle: 'Lab API: every image, video and audio model',
    metaDescription:
      'Run one prompt on up to six image, video and audio models, counted at the receipt: quotes, holds, dubbing, lip-sync, Draft and Finish, and the Director.',
    lede: 'Every image, video and audio model in one API. A job holds its quote, settles at the provider’s receipt, and the rest is released.',
    group: 'loop',
  },
  {
    slug: 'productions',
    label: 'Productions',
    title: 'Productions: a whole video from one idea',
    metaTitle: 'Productions API: script, shots, edit and post',
    metaDescription:
      'Make a multi-scene video through the API or MCP: a template, a script the Director writes, approval gates, Lab takes per shot, the edit, the checks and the post.',
    lede: 'A production turns one idea into a finished, multi-scene video: script, cast, storyboard, shots, sound, edit, render, review and post. You approve where you want to; every take is a Lab run.',
    group: 'loop',
  },
  {
    slug: 'plans-and-limits',
    label: 'Plans and limits',
    title: 'Plans, usage and team limits',
    metaTitle: 'Plans, usage and team limits',
    metaDescription:
      'How Looptake plans work: monthly credits, the credit table, the credits of each job before it runs, billing and the limits every team works under.',
    lede: 'A plan includes a month of model usage at the provider’s price. Editing, scheduling and posting are free.',
    group: 'operate',
  },
  {
    slug: 'errors-and-rate-limits',
    label: 'Errors and limits',
    title: 'Errors and rate limits',
    metaTitle: 'Errors and rate limits in the Looptake API',
    metaDescription: `All ${ERROR_TYPE_COUNT} Looptake API error types with their status codes and the fix for each, the rate-limit groups, the headers on every response, and safe retry rules.`,
    lede: `Every failure is one of ${ERROR_TYPE_COUNT} types. Branch on the type, never on the message.`,
    group: 'operate',
  },
  {
    slug: 'providers',
    label: 'AI providers',
    title: 'AI providers',
    metaTitle: 'AI providers: keys, routes and fallback in Looptake',
    metaDescription:
      'Run Looptake on any AI provider: OpenRouter, fal, Replicate, ComfyUI, a direct API or a local server. Set the route order and add your own models.',
    lede: 'Every model runs on a provider you connect. You choose the order, and a job moves to the next provider only when that is safe.',
    group: 'operate',
  },
  {
    slug: 'webhooks',
    label: 'Webhooks',
    title: 'Webhooks',
    metaTitle: 'Webhooks: events, signatures and retries',
    metaDescription:
      'Get Looptake events pushed to your HTTPS endpoint, signed with HMAC-SHA-256. Verify a signature in Python or Node, see what is retried, and read the delivery log.',
    lede: 'Signed events sent to a URL you own. Delivery is at least once.',
    group: 'operate',
  },
  {
    slug: 'self-host',
    label: 'Self-host',
    title: 'Self-host Looptake',
    metaTitle: 'Self-host Looptake with Docker Compose',
    metaDescription:
      'Run Looptake on your own server with one Docker image: requirements, Compose, configuration, model providers, S3 storage, email, upgrades, backups and proxies.',
    lede: 'Run the whole studio on your own server with one Docker image and your own provider keys. Free under AGPL-3.0.',
    group: 'operate',
  },
  {
    slug: 'agents',
    label: 'For coding agents',
    title: 'Guide for coding agents',
    metaTitle: 'Looptake for coding agents: setup and first video',
    metaDescription:
      'What a coding agent needs to use Looptake: set up a key, make a video, a clip or a whole production from the terminal, post it, and connect the MCP server.',
    lede: 'The text that npx looptake instructions prints. Give it to your agent.',
    group: 'tooling',
  },
  {
    slug: 'cli',
    label: 'CLI',
    title: 'The Looptake CLI',
    metaTitle: 'The Looptake CLI: npx looptake',
    metaDescription:
      'Run Looptake from a terminal with npx looptake: log in, generate, schedule and auto-post videos, and script it all with --json, --wait and stable exit codes.',
    lede: 'One npm package, one binary, a command for every endpoint.',
    group: 'tooling',
  },
  {
    slug: 'mcp',
    label: 'MCP',
    title: 'MCP server',
    metaTitle: 'Looptake MCP server: hosted and local',
    metaDescription:
      'Connect any MCP client to Looptake. Use the hosted endpoint with a Bearer API key or run it locally with npx @looptake/mcp. Setup for each client.',
    lede: 'The Looptake API as MCP tools. Hosted over HTTP or local over stdio, with the same scopes as your key.',
    group: 'tooling',
  },
  {
    slug: 'sdk',
    label: 'TypeScript SDK',
    title: 'TypeScript SDK',
    metaTitle: 'Looptake TypeScript SDK: @looptake/sdk',
    metaDescription:
      'Call the Looptake API from TypeScript with @looptake/sdk: typed methods for every endpoint, typed errors, Idempotency-Key, Retry-After and a lab run poller.',
    lede: 'One client with a typed method for every endpoint. No dependencies. Node 20 and later, and browsers.',
    group: 'tooling',
  },
  {
    slug: 'reference',
    label: 'Reference conventions',
    title: 'Reference conventions',
    metaTitle: 'Looptake API conventions: envelope and ids',
    metaDescription:
      'The conventions behind every Looptake API endpoint: the response envelope, pagination, ids, timestamps, 202 and polling, and idempotency keys for safe retries.',
    lede: 'Rules that hold for every endpoint. Learn them once, then read the reference as tables.',
    group: 'tooling',
  },
];

export const REFERENCE = {
  href: '/developers/reference',
  label: 'Full API reference',
} as const;

export const DEVELOPER_HUB = {
  href: '/developers',
  label: 'Developer overview',
} as const;

export const DOC_COUNT = DOCS.length;

export function docHref(slug: string): string {
  return `/developers/docs/${slug}`;
}

export function docBySlug(slug: string): DocPage {
  const found = DOCS.find((d) => d.slug === slug);
  if (!found) throw new Error(`unknown doc: ${slug}`);
  return found;
}

export function docsInGroup(group: DocGroupId): readonly DocPage[] {
  return DOCS.filter((d) => d.group === group);
}

export interface DocNeighbours {
  readonly prev: { readonly href: string; readonly label: string };
  readonly next: { readonly href: string; readonly label: string };
}

/** Pager: the hub comes before the first doc, the reference after the last. */
export function docNeighbours(slug: string): DocNeighbours {
  const i = DOCS.findIndex((d) => d.slug === slug);
  if (i < 0) throw new Error(`unknown doc: ${slug}`);
  const before = DOCS[i - 1];
  const after = DOCS[i + 1];
  return {
    prev: before ? { href: docHref(before.slug), label: before.title } : DEVELOPER_HUB,
    next: after ? { href: docHref(after.slug), label: after.title } : REFERENCE,
  };
}
