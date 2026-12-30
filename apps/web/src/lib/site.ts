/** Facts that appear on more than one page. Import them; do not retype them. */

export const SITE_ORIGIN = 'https://looptake.com';

export const SITE_NAME = 'Looptake';

/** The company behind Looptake: the other party to the terms and the data controller. */
export const COMPANY_NAME = 'Internet Technology Services LLC';

export const SITE_TAGLINE = 'Open-source AI video studio with every Higgsfield feature.';

/** The second line, after the tagline. */
export const SITE_PROMISE = 'Make clips, ads, music videos and whole series with the same cast in every shot.';

/** Fallback meta description. check-meta fails a page that uses it unchanged on two pages. */
export const SITE_DESCRIPTION =
  'Looptake is the open-source AI video studio with every Higgsfield feature: script, cast, storyboard, shots, edit and posting, on every top model. Start free.';

export const SUPPORT_CONTACT_EMAIL = 'support@looptake.com';
export const CONTACT_EMAIL = 'contact@looptake.com';

export const API_BASE = `${SITE_ORIGIN}/api/v1`;

/** Live API key prefix. */
export const API_KEY_PREFIX = 'lt_live_';

/** CLI package and binary. */
export const CLI_PACKAGE = 'looptake';
export const CLI_BINARIES = ['looptake'] as const;

/** Hosted MCP endpoint (Streamable HTTP, Bearer API key) and the local stdio package. */
export const MCP_URL = `${SITE_ORIGIN}/mcp`;
export const MCP_PACKAGE = '@looptake/mcp';

/** The TypeScript SDK on npm. */
export const SDK_PACKAGE = '@looptake/sdk';

/** Who can use the API and MCP, in one sentence, for every page that says it. */
export const API_ACCESS =
  'API keys come with every paid plan and every self-hosted server. The hosted MCP server also takes an OAuth sign-in, on every account.';

/** Publishing targets, in reading order. */
export const PLATFORMS = ['TikTok', 'Instagram Reels', 'YouTube Shorts'] as const;

/** Generated media has no automatic expiry. */
export const MEDIA_RETENTION = 'until you delete it or ask us to remove it';

/** Social card image. */
export const DEFAULT_OG_IMAGE: string | null = '/og/home.png';
export const OG_IMAGE_SIZE = { width: 1200, height: 630 } as const;

/** Square brand mark for Organization.logo. Not the social card. */
export const ORGANIZATION_LOGO = '/icon-512.png';

/** X handle for twitter:site. Null until the account exists. */
export const TWITTER_HANDLE: string | null = null;

/** Organization sameAs. Only URLs that resolve. */
export const SOCIAL_PROFILES: readonly string[] = [
  'https://github.com/loruorg/looptake',
  'https://hub.docker.com/r/loruorg/looptake',
  'https://www.npmjs.com/package/looptake',
];

export const FOUNDED_YEAR = 2026;
