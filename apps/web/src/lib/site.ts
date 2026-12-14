/** Facts that appear on more than one page. Import them; do not retype them. */

export const SITE_ORIGIN = 'https://looptake.com';

export const SITE_NAME = 'Looptake';

export const SITE_TAGLINE = 'Make the whole video.';

/** Footer, OG card and llms.txt header. */
export const SITE_PROMISE = 'The open-source AI studio for series, ads and stories.';

/** Fallback meta description. check-meta fails a page that uses it unchanged on two pages. */
export const SITE_DESCRIPTION =
  'Looptake is the open-source AI studio for series, ads and stories: script, cast, storyboard, shots, edit and posting, on every top model. Self-host it or use the Cloud.';

export const PRIVACY_CONTACT_EMAIL = 'privacy@looptake.com';
export const SUPPORT_CONTACT_EMAIL = 'support@looptake.com';
/** Also published at /.well-known/security.txt. */
export const SECURITY_CONTACT_EMAIL = 'security@looptake.com';

export const API_BASE = `${SITE_ORIGIN}/api/v1`;

/** Live API key prefix. */
export const API_KEY_PREFIX = 'lt_live_';

/** CLI package and binary. */
export const CLI_PACKAGE = 'looptake';
export const CLI_BINARIES = ['looptake'] as const;

/** Hosted MCP endpoint (Streamable HTTP, Bearer API key) and the local stdio package. */
export const MCP_URL = `${SITE_ORIGIN}/mcp`;
export const MCP_PACKAGE = '@looptake/mcp';

/** Publishing targets, in reading order. */
export const PLATFORMS = ['TikTok', 'Instagram Reels', 'YouTube Shorts'] as const;

/** Paid invoices are kept this long after account deletion, as tax law requires. */
export const INVOICE_RETENTION_YEARS = 10;

/** Privacy request commitments. Kept by a person, not enforced by code. */
export const DSR_ACK_DAYS = 3;
export const DSR_RESPOND_DAYS = 21;
export const DSR_GDPR_LIMIT = 'one calendar month';
export const DSR_CCPA_LIMIT_DAYS = 45;

/** Generated media has no automatic expiry. */
export const MEDIA_RETENTION = 'until you delete it or ask us to remove it';

/** Request and security logs are deleted after this many days. */
export const LOG_RETENTION_DAYS = 30;

/** Last change to the Terms and privacy notice, and the notice period for material changes. */
export const POLICY_LAST_UPDATED = '2026-12-14';
export const POLICY_LAST_UPDATED_LABEL = new Intl.DateTimeFormat('en-GB', {
  day: 'numeric',
  month: 'long',
  year: 'numeric',
  timeZone: 'UTC',
}).format(new Date(`${POLICY_LAST_UPDATED}T00:00:00Z`));
export const POLICY_CHANGE_NOTICE_DAYS = 30;

/** Social card image. */
export const DEFAULT_OG_IMAGE: string | null = '/og/default.png';
export const OG_IMAGE_SIZE = { width: 1200, height: 630 } as const;

/** Square brand mark for Organization.logo. Not the social card. */
export const ORGANIZATION_LOGO = '/icon-512.png';

/** X handle for twitter:site. Null until the account exists. */
export const TWITTER_HANDLE: string | null = null;

/** Organization sameAs. Only URLs that resolve. */
export const SOCIAL_PROFILES: readonly string[] = [];

export const FOUNDED_YEAR = 2026;
