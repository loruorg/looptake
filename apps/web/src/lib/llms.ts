/** Builds /llms.txt (short index) and /llms-full.txt (whole API plus every page) from the data modules. */
import { getCollection } from 'astro:content';
import {
  API_ACCESS,
  API_BASE,
  API_KEY_PREFIX,
  CLI_PACKAGE,
  MCP_PACKAGE,
  MCP_URL,
  PLATFORMS,
  SDK_PACKAGE,
  SITE_NAME,
  SITE_ORIGIN,
  SITE_PROMISE,
  SITE_TAGLINE,
  SUPPORT_CONTACT_EMAIL,
} from './site';
import {
  ENDPOINT_COUNT,
  ERROR_TYPES,
  MCP_TOOLS,
  RATE_LIMIT_GROUPS,
  RATE_LIMIT_HEADERS,
  RESOURCES,
  SCOPES,
  STUDIO_ENDPOINT_COUNT,
  WEBHOOK_EVENTS,
  curlFor,
  endpointById,
  endpointsFor,
  responseFenceFor,
  responseFor,
  signature,
  typeLabel,
  type Endpoint,
  type Field,
} from '../data/api-spec';
import { FORMAT_COUNT, FORMATS, STUDIO_FORMATS, TURBO_FORMATS } from '../data/formats';
import {
  CLAIMS,
  CREDIT_RULE_TEXT,
  FREE_ACTIONS,
  PAST_DUE_GRACE_DAYS,
  TEAM_LIMITS,
  quotaLabel,
} from '../data/plans';
import { CLOUD_PLANS } from '../data/cloudPlans';
import { DOCS, REFERENCE, docHref } from '../data/docs';
import { INDUSTRIES } from '../data/industries';
import { USE_CASES } from '../data/usecases';
import { ROUNDUPS } from '../data/best';
import { ALTERNATIVES_PAGES, COMPARE_PAGES } from '../data/competitors';
import { GITHUB_URL, HEADER_SECTIONS, STANDALONE_PAGES } from '../data/nav';
import { APPS } from '../data/apps';
import { CATALOG } from '../data/catalog.gen';
import { EFFECTS } from '../data/effects';
import { MOVE_PAGES } from '../data/presetPages';

const FENCE = '```';
const LLMS_URL = `${SITE_ORIGIN}/llms.txt`;
const LLMS_FULL_URL = `${SITE_ORIGIN}/llms-full.txt`;
const OPENAPI_URL = `${SITE_ORIGIN}/openapi/v1.json`;
const DEVELOPERS_URL = `${SITE_ORIGIN}/developers`;
const REFERENCE_URL = `${SITE_ORIGIN}${REFERENCE.href}`;
const EXAMPLES_PER_FAMILY = 3;

// ── primitives ──

/** Joins blocks with a blank line. Em dashes from registry prose become commas. */
function doc(blocks: readonly string[]): string {
  const text = blocks.filter((b) => b.trim().length > 0).join('\n\n');
  return `${text.replace(/\s*\u2014\s*/g, ', ')}\n`;
}

const fence = (lang: string, body: string): string => `${FENCE}${lang}\n${body}\n${FENCE}`;
const list = (items: readonly string[]): string => items.map((i) => `- ${i}`).join('\n');
const pageUrl = (href: string): string => (href === '/' ? SITE_ORIGIN : `${SITE_ORIGIN}${href}`);
const plural = (n: number, word: string): string => `${n} ${word}${n === 1 ? '' : 's'}`;

function fieldLine(field: Field): string {
  const facts: string[] = [typeLabel(field), field.required ? 'required' : 'optional'];
  if (field.format) facts.push(`format ${field.format}`);
  if (field.default !== undefined) facts.push(`default ${JSON.stringify(field.default)}`);
  const bounded = field.min !== undefined && field.max !== undefined;
  if (!bounded && field.min !== undefined) facts.push(`minimum ${field.min}`);
  if (!bounded && field.max !== undefined) facts.push(`maximum ${field.max}`);
  if (field.values?.length) facts.push(`one of: ${field.values.join(' | ')}`);
  return `- ${field.name} (${facts.join('; ')}): ${field.description}`;
}

function fieldBlock(label: string, fields: readonly Field[] | undefined): string {
  return fields?.length ? `${label}\n${fields.map(fieldLine).join('\n')}` : '';
}

function endpointBlock(endpoint: Endpoint): string {
  const limit = RATE_LIMIT_GROUPS[endpoint.rateLimit];
  return [
    `### ${signature(endpoint)}`,
    endpoint.summary,
    endpoint.description,
    list([
      `Scope: ${endpoint.scope === 'any' ? 'none required' : endpoint.scope}`,
      `Success: ${endpoint.status}${endpoint.status === 202 ? ' (poll statusUrl)' : ''}`,
      `Rate limit: ${limit.limit} per ${limit.windowSeconds} s (${limit.id})`,
      `Uses the plan: ${endpoint.usage ? `per ${endpoint.usage.per}` : 'no'}`,
      `Idempotency-Key: ${endpoint.idempotent ? 'honoured' : 'ignored'}`,
      `Paginated: ${endpoint.paginated ? 'yes' : 'no'}`,
    ]),
    endpoint.notes?.length ? `Notes:\n${list(endpoint.notes)}` : '',
    fieldBlock('Path parameters:', endpoint.pathParams),
    fieldBlock('Query parameters:', endpoint.query),
    fieldBlock('Body fields:', endpoint.body),
    `Example request:\n${fence('bash', curlFor(endpoint))}`,
    `Example response (${endpoint.status}):\n${fence(responseFenceFor(endpoint), responseFor(endpoint))}`,
  ]
    .filter((p) => p.trim().length > 0)
    .join('\n\n');
}

// ── shared copy ──

const WHAT_IT_IS = [
  `${SITE_NAME} is an AI video studio for videos with more than one shot, and for single clips. The code is open source under AGPL-3.0: ${GITHUB_URL}. Run it on your own server with Docker and your own model keys, or use Looptake Cloud at ${SITE_ORIGIN}.`,
  'A production takes one idea, a script or a video to remake through ten stages: brief, script, cast, storyboard, shots, sound, edit, render, review and publish. Each stage runs on by itself or waits for an approval. A series keeps its cast, places and story between episodes.',
  `Create runs ${CATALOG.models.length} image, video, voice, transcription and music models from ${new Set(CATALOG.models.map((m) => m.lab)).size} labs, and compares up to 6 on one prompt. ${MOVE_PAGES.length} camera moves, ${APPS.length} apps, ${EFFECTS.length} effects, lip-sync, dubbing, upscale, captions, face swap, relight and background removal.`,
  'Elements are saved characters, places, props, products and voices. Write @ and the name in a prompt, and every shot uses the same sheet.',
  `Posting goes through ViceVox to ${PLATFORMS.join(', ')} and other networks. Analytics feed the next batch.`,
  'Teams get workspaces, brand kits, review links, an audit log and the roles owner, admin, editor, client, reviewer and contributor.',
].join('\n\n');

const DEV_SURFACE = [
  `REST API: ${API_BASE}. Header \`Authorization: Bearer ${API_KEY_PREFIX}...\` (or \`X-API-Key\`). Test keys start lt_test_ and never post.`,
  `CLI: \`npx ${CLI_PACKAGE}\` (binary \`looptake\`), with --json, --wait and stable exit codes.`,
  `MCP, hosted: Streamable HTTP at ${MCP_URL}. Sign in with OAuth, or send \`Authorization: Bearer <API key>\`.`,
  `MCP, local: \`npx -y ${MCP_PACKAGE}\` over stdio with LOOPTAKE_API_KEY in the environment.`,
  `TypeScript SDK: \`npm install ${SDK_PACKAGE}\`.`,
  `OpenAPI 3.1: ${OPENAPI_URL}.`,
  `Self-hosted servers have the same API and MCP. Set LOOPTAKE_API_BASE to the server's address, such as https://studio.example.com/api/v1.`,
  `${API_ACCESS} Model calls and language-model calls (scripts, ideas, captions) use the plan. Scheduling and posting use nothing.`,
];

const limit = (q: number | 'unlimited'): string => quotaLabel(q).toLowerCase();

const JOB_WORDS = { video: '10-second 720p videos with sound', short: '5-second 720p videos with sound', image: '1K images' } as const;

/** One plan in a line: price, credits, jobs at once and about-N counts. */
function planLine(plan: (typeof CLOUD_PLANS)[number]): string {
  if (plan.monthly === null) return `${plan.name}: custom credits, agreed with sales.`;
  const seat = plan.audience === 'business' ? ' a seat' : '';
  const price = plan.monthly === 0 ? 'free' : `$${plan.monthly}${seat} a month, or $${plan.yearly}${seat} a month billed yearly`;
  const about = plan.about.filter((a) => a.count > 1).map((a) => `about ${a.count} ${JOB_WORDS[a.job.id]}`).join(' or ');
  return `${plan.name}: ${price}; ${(plan.credits ?? 0).toLocaleString('en-US')} credits a month${seat}; ${plural(plan.parallel ?? 0, 'job')} at once${seat}; that is ${about}${seat ? ' per seat' : ''}.`;
}

/** The plans in a few lines, for both files. */
const PRICING = [
  CLAIMS.billing,
  CLAIMS.plans,
  ...CLOUD_PLANS.map(planLine),
  CREDIT_RULE_TEXT,
  'No plan has an unlimited or relaxed queue. Jobs on your own provider keys take no credits.',
  'Every job shows its credits before it runs. A failed job uses nothing. When the month\'s credits are used up, a model or language-model call answers 402 usage_limit_reached: use your own provider keys, upgrade, or wait for the reset. There is no overage, no top-up and no credit pack.',
  `Billing is by Stripe, monthly or yearly. Upgrades apply now, downgrades at the period end. A failed payment keeps the plan ${PAST_DUE_GRACE_DAYS} days, then the team moves to Free.`,
  'Self-hosted: free, with no plans and no limits. Usage is recorded at the provider cost, and optional USD spend caps apply per team and workspace.',
  `The same limits apply to every team and only stop abuse: ${limit(TEAM_LIMITS.workspaces)} workspaces, ${limit(TEAM_LIMITS.accounts)} connected accounts, ${limit(TEAM_LIMITS.automationsPerMonth)} automations a month, ${limit(TEAM_LIMITS.contentPiecesPerMonth)} content pieces and ${limit(TEAM_LIMITS.turboPostsPerMonth)} Turbo posts a month, ${TEAM_LIMITS.influencers} AI avatars, ${limit(TEAM_LIMITS.scriptCharacters)}-character scripts, up to ${TEAM_LIMITS.maxResolution.toUpperCase()}. Free exports carry a watermark; paid plans do not.`,
];

const ENVELOPE = [
  'Every response uses one envelope. `pagination` appears only on lists.',
  fence('json', '{ "success": true, "data": {}, "pagination": { "total": 120, "page": 1, "limit": 20, "pages": 6 } }'),
  fence('json', '{ "success": false, "error": { "type": "forbidden_scope", "message": "This key does not carry posts:write." } }'),
  'Branch on `error.type`, never on `error.message`.',
].join('\n\n');

const AGENT_TIPS = [
  'Call GET /me (or looptake_get_me) first: the plan, the month\'s usage and the scopes on the key.',
  'Read the workspace brand before generating.',
  'Generate a few ideas and keep one. Each call uses the plan and is rate limited.',
  'Preview with POST /posts/preview before creating a post.',
  'Ask a person before publishing. Offer schedule draft for the first post: it stays in Looptake until a person publishes it.',
  'Send Idempotency-Key on every POST that publishes or uses the plan.',
  'Use an lt_test_ key while building.',
];

// ── site index ──

interface SitePage {
  readonly href: string;
  readonly title: string;
  readonly description: string;
}

interface PageFamily {
  readonly hub: string;
  readonly label: string;
  readonly purpose: string;
  readonly pages: readonly SitePage[];
}

/** The only seed fields read here, so data modules can change freely around them. */
interface Seed {
  readonly slug: string;
  readonly title?: string;
  readonly metaTitle?: string;
  readonly metaDescription?: string;
}

function seedPages(seeds: readonly (Seed | null | undefined)[], href: (slug: string) => string): SitePage[] {
  return seeds
    .filter((s): s is Seed => Boolean(s?.slug))
    .map((s) => ({ href: href(s.slug), title: s.metaTitle ?? s.title ?? s.slug, description: s.metaDescription ?? '' }));
}

async function blogPages(): Promise<SitePage[]> {
  const posts = await getCollection('blog', ({ data }) => !data.draft);
  return posts
    .sort((a, b) => b.data.published.getTime() - a.data.published.getTime())
    .map((post) => ({
      href: `/blog/${post.id}`,
      title: post.data.metaTitle ?? post.data.title,
      description: post.data.description ?? '',
    }));
}

const NAV_BLURBS = new Map<string, string>(
  HEADER_SECTIONS.flatMap((section) =>
    section.links.filter((l) => l.blurb).map((l) => [l.href, l.blurb ?? ''] as [string, string]),
  ),
);

async function siteFamilies(): Promise<PageFamily[]> {
  const families: PageFamily[] = [
    { hub: '/for', label: 'Industries', purpose: 'AI video for one industry each.', pages: seedPages(INDUSTRIES, (s) => `/for/${s}`) },
    { hub: '/use-cases', label: 'Use cases', purpose: 'One job each, shown in the product.', pages: seedPages(USE_CASES, (s) => `/use-cases/${s}`) },
    { hub: '/compare', label: 'Comparisons', purpose: 'Looptake against one named tool.', pages: seedPages(COMPARE_PAGES.map((c) => c.compare), (s) => `/compare/${s}`) },
    { hub: '/alternatives', label: 'Alternatives', purpose: 'Options when leaving a named tool.', pages: seedPages(ALTERNATIVES_PAGES.map((c) => c.alternatives), (s) => `/alternatives/${s}`) },
    { hub: '/best', label: 'Best-of guides', purpose: 'Ranked roundups with stated criteria.', pages: seedPages(ROUNDUPS, (s) => `/best/${s}`) },
    { hub: '/blog', label: 'Blog', purpose: 'Models, techniques, formats and running a channel.', pages: await blogPages() },
    {
      hub: '/developers',
      label: 'Developer docs',
      purpose: 'REST API, SDK, CLI, MCP and self-hosting. Full content is in llms-full.txt.',
      pages: [
        ...seedPages(DOCS, docHref),
        { href: REFERENCE.href, title: REFERENCE.label, description: NAV_BLURBS.get(REFERENCE.href) ?? '' },
      ],
    },
  ];
  return families.filter((f) => f.pages.length > 0);
}

interface SiteIndex {
  readonly families: readonly PageFamily[];
  readonly standalone: readonly SitePage[];
  readonly total: number;
}

async function siteIndex(): Promise<SiteIndex> {
  const families = await siteFamilies();
  const named = new Set<string>();
  for (const f of families) {
    named.add(f.hub);
    for (const p of f.pages) named.add(p.href);
  }
  const standalone = STANDALONE_PAGES.filter((l) => !named.has(l.href)).map((l) => ({
    href: l.href,
    title: l.label,
    description: NAV_BLURBS.get(l.href) ?? '',
  }));
  for (const p of standalone) named.add(p.href);
  return { families, standalone, total: named.size };
}

function pageLine(page: SitePage): string {
  const link = `[${page.title}](${pageUrl(page.href)})`;
  return page.description ? `- ${link}: ${page.description}` : `- ${link}`;
}

// ── llms.txt ──

export async function buildLlmsTxt(): Promise<string> {
  const index = await siteIndex();

  const familyLines = index.families
    .map((f) =>
      [
        `- [${f.label}](${pageUrl(f.hub)}): ${plural(f.pages.length, 'page')}. ${f.purpose}`,
        ...f.pages.slice(0, EXAMPLES_PER_FAMILY).map((p) => `  - [${p.title}](${pageUrl(p.href)})`),
      ].join('\n'),
    )
    .join('\n');

  return doc([
    `# ${SITE_NAME}`,
    `> ${SITE_TAGLINE} ${SITE_PROMISE}`,
    WHAT_IT_IS,
    '## Developers and agents',
    list(DEV_SURFACE),
    `Whole API in one file: [llms-full.txt](${LLMS_FULL_URL}). Setup: [MCP](${SITE_ORIGIN}${docHref('mcp')}), [CLI](${SITE_ORIGIN}${docHref('cli')}), [for agents](${SITE_ORIGIN}/agents).`,
    '## API essentials',
    ENVELOPE,
    list([
      `Errors: ${ERROR_TYPES.map((e) => `${e.type} (${e.status})`).join(', ')}.`,
      `Rate limits per key: ${Object.values(RATE_LIMIT_GROUPS).map((g) => `${g.label.toLowerCase()} ${g.limit} per ${g.windowSeconds} s`).join(', ')}.`,
      'Async work returns 202 with a statusUrl to poll.',
      'Send Idempotency-Key on every POST that publishes or uses the plan.',
    ]),
    `${ENDPOINT_COUNT} endpoints in ${RESOURCES.length} groups:`,
    list(RESOURCES.map((r) => `**${r.name}** (${endpointsFor(r.id).length}): ${r.blurb}`)),
    '## Pricing',
    list(PRICING),
    `Details: ${SITE_ORIGIN}/pricing`,
    '## Site map',
    `${index.total} pages. Each hub links all of its pages; ${LLMS_FULL_URL} lists every page with its description.`,
    familyLines,
    'Other pages:',
    index.standalone.map(pageLine).join('\n'),
    '## Docs',
    DOCS.map((d) => `- [${d.title}](${SITE_ORIGIN}${docHref(d.slug)}): ${d.lede}`).join('\n'),
    list([`[Developer overview](${DEVELOPERS_URL})`, `[API reference](${REFERENCE_URL})`, `[Source code](${GITHUB_URL})`, `Support: ${SUPPORT_CONTACT_EMAIL}`]),
  ]);
}

// ── llms-full.txt ──

/** One condensed guide per doc slug. A doc with no entry is skipped. */
const GUIDES: Record<string, string> = {
  'getting-started': [
    `Create a key in the dashboard (${SITE_ORIGIN}/app/settings/developers) with generations:write, posts:write and accounts:read. Export it as LOOPTAKE_API_KEY.`,
    'GET /me needs no scope: use it as the health check. GET /accounts gives the account ids to post to.',
    fence('bash', curlFor(endpointById('post-generations'))),
    'Pass suggestionId to POST /posts to accept and schedule in one call:',
    fence('bash', curlFor(endpointById('post-posts'))),
    'Poll GET /posts/{id} until posted, partial, failed or cancelled. Also stop on draft, and on renderStatus failed.',
  ].join('\n\n'),
  authentication: [
    `Keys belong to a team, carry fixed scopes, are shown once and stored hashed. Live keys start ${API_KEY_PREFIX}; lt_test_ keys never post.`,
    `${SCOPES.length} scopes:`,
    list(SCOPES.map((s) => `${s.name}: ${s.grants}`)),
    "401 unauthorized covers every auth failure. 403 forbidden_scope names the missing scope. Another team's resource is 404.",
  ].join('\n\n'),
  generations:
    `POST /generations is synchronous and billed for the language model call: caption (hook), postCaption, hashtags, why, angle, score (0 to 100) and, for template formats, a deck. count 1 to 10; prompt steers; format pins; influencerId writes for an AI avatar. Accept with POST /generations/{id}/accept (counts against quota). POST /generations/{id}/variants rewrites only the hook. Automation ideas are read via GET /automations/{id}/posts.`,
  'posts-and-scheduling':
    'POST /posts takes one source, first wins: suggestionId, contentId, deck with format (returns 202), videoUrl or images. Every account is a ViceVox account: selectedAccounts takes only the vicevox key, a list of account ids. schedule is asap, scheduled or draft; only POST /posts/{id}/publish releases a draft. perPlatform.vicevox sets the caption, hashtags, title, visibility and destination for every account on the post. declarations go to the networks that take them; none is required. POST /posts/preview shows what each account would receive and creates nothing. POST /posts/import takes CSV (caption, videoUrl, optional scheduledTime and hashtags), all or nothing, drafts by default. PATCH edits words, /reschedule moves, DELETE cancels before publishing. GET /calendar needs from and to.',
  automations:
    'An automation is a cadence plus target accounts. draft takes PATCH and generate; generating is a wait; review takes launch; launched takes extend, pause or cancel; paused takes resume or cancel. Other calls return 409. generate publishes nothing. launch honours Idempotency-Key.',
  influencers: `POST /influencers creates a reusable AI avatar (one preview of the plan). Use subject "synthetic" for invented characters; a real person needs a consent block. POST /influencers/{id}/videos renders a talking head (uses the plan per second) and returns 202; poll GET /videos/{id} until ready or failed. A failed render uses nothing.`,
  'plans-and-limits': [
    `Free on every plan: ${FREE_ACTIONS.join(', ').toLowerCase()}.`,
    `GET /usage (scope usage:read) returns the plan, the period, the credits balance (used, total, left) and about how many more of a few jobs fit. With billing off it returns costUsd instead. GET /billing/invoices lists Stripe invoices. 402 usage_limit_reached means the month or a spend cap cannot cover the job; 429 quota_exceeded is a monthly team limit; 429 rate_limited clears after Retry-After.`,
  ].join('\n\n'),
  'errors-and-rate-limits': [
    list(ERROR_TYPES.map((e) => `**${e.type}** (${e.status}): ${e.meaning} ${e.recover}`)),
    list(Object.values(RATE_LIMIT_GROUPS).map((g) => `${g.label}: ${g.limit} per ${g.windowSeconds} s. ${g.applies}`)),
    list(RATE_LIMIT_HEADERS.map((h) => `${h.name}: ${h.meaning}`)),
  ].join('\n\n'),
  webhooks: [
    list(WEBHOOK_EVENTS.map((e) => `${e.name}: ${e.fires}`)),
    'Header Looptake-Signature is t=<unix>,v1=<hex HMAC-SHA-256 of "<t>.<raw body>"> keyed with the endpoint secret. Deduplicate on Looptake-Delivery. Delivery is at least once.',
  ].join('\n\n'),
  cli: [
    fence(
      'bash',
      `npx ${CLI_PACKAGE} login\nnpx ${CLI_PACKAGE} generate --count 3 --prompt "September launch" --json\nnpx ${CLI_PACKAGE} posts create --suggestion-id <id> --vicevox <account-id> --at 2026-09-01T15:00:00Z --wait`,
    ),
    'One command per endpoint. --json prints data only on stdout. --wait polls 202 jobs. --dry-run sends nothing. Idempotency keys are automatic. LOOPTAKE_API_KEY beats the stored login. Exit codes: 0 ok, 1 failure, 2 usage, 3 auth, 4 not found, 5 conflict, 6 usage limit reached, 7 quota exceeded, 8 rate limited, 9 --wait timeout (the job is still running; do not re-run).',
  ].join('\n\n'),
  mcp: [
    `Hosted: Streamable HTTP at ${MCP_URL}, header Authorization: Bearer <API key>. Local: npx -y ${MCP_PACKAGE} over stdio with LOOPTAKE_API_KEY (optional LOOPTAKE_WORKSPACE, LOOPTAKE_READ_ONLY).`,
    fence('json', `{ "mcpServers": { "looptake": { "url": "${MCP_URL}", "headers": { "Authorization": "Bearer ${API_KEY_PREFIX}..." } } } }`),
    fence('json', `{ "mcpServers": { "looptake": { "command": "npx", "args": ["-y", "${MCP_PACKAGE}"], "env": { "LOOPTAKE_API_KEY": "${API_KEY_PREFIX}..." } } } }`),
    `${MCP_TOOLS.length} tools, each listed only when the key has its scope. Tools that publish, spend or delete need confirm: true.`,
    list(MCP_TOOLS.map((t) => `${t.name} (${t.scope})${t.confirm ? ` [confirm: ${t.confirm}]` : ''}: ${t.does}`)),
    'Agent tips:',
    list(AGENT_TIPS),
  ].join('\n\n'),
  reference:
    "Ids are lower-case UUIDs. Timestamps are ISO 8601 UTC; schedules also take an IANA timezone. Pagination: page and limit (max 100). Most calls take workspaceId, else the key's default workspace. 202 responses carry statusUrl; poll with backoff.",
};

export async function buildLlmsFullTxt(): Promise<string> {
  const index = await siteIndex();
  const blocks: string[] = [
    `# ${SITE_NAME}: full API and site reference`,
    `> ${SITE_TAGLINE} ${SITE_PROMISE}`,
    WHAT_IT_IS,
    `Generated from the same registry as ${OPENAPI_URL} and ${REFERENCE_URL}. Short index: ${LLMS_URL}. Support: ${SUPPORT_CONTACT_EMAIL}.`,
    '# Developer surface',
    list(DEV_SURFACE),
    ENVELOPE,
    '## Formats',
    `${FORMAT_COUNT} formats. ${TURBO_FORMATS.length} template formats render from a deck with no AI media and use only the writing; ${STUDIO_FORMATS.length} generate AI media and use the plan.`,
    list(FORMATS.map((f) => `**${f.id}** (${f.name}, ${f.tier}): ${f.blurb}`)),
    '## Pricing',
    list(PRICING),
    '# Endpoints',
    `${ENDPOINT_COUNT} endpoints. ${STUDIO_ENDPOINT_COUNT} are studio renders under /content/.`,
  ];

  for (const resource of RESOURCES) {
    const endpoints = endpointsFor(resource.id);
    if (endpoints.length > 0) blocks.push(`## ${resource.name}`, resource.blurb, ...endpoints.map(endpointBlock));
  }

  blocks.push('# Guides');
  for (const page of DOCS) {
    const body = GUIDES[page.slug];
    if (body) blocks.push(`## ${page.title}`, `${page.lede} Source: ${SITE_ORIGIN}${docHref(page.slug)}`, body);
  }

  blocks.push('# Site content', `${index.total} pages.`);
  for (const f of index.families) {
    blocks.push(`## ${f.label}`, `${f.purpose} Hub: ${pageUrl(f.hub)}`, f.pages.map(pageLine).join('\n'));
  }
  blocks.push('## Other pages', index.standalone.map(pageLine).join('\n'));

  return doc(blocks);
}
