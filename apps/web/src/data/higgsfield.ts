/**
 * What the site says about Higgsfield: only facts from its own pricing page and help center, each
 * with the page it comes from and the day it was read. The pricing page, /higgsfield-alternative
 * and the Higgsfield comparison all read this file, so they never disagree.
 */

/** The day the figures were read. */
export const HIGGSFIELD_CHECKED = '2026-12-12';

export const HIGGSFIELD_SOURCES = {
  pricing: 'https://higgsfield.ai/pricing.md',
  credits: 'https://higgsfield.ai/creator-hub/help-center/credits/how-credits-work',
  packs: 'https://higgsfield.ai/creator-hub/help-center/credits/how-credit-packs-work',
  unlimited: 'https://higgsfield.ai/creator-hub/help-center/credits/what-are-unlimited-models-and-which-plans-include-them',
  uses: 'https://higgsfield.ai/creator-hub/help-center/credits/what-uses-my-credits',
  failed: 'https://higgsfield.ai/creator-hub/help-center/troubleshooting/generation-is-stuck-or-failed',
  ownership: 'https://higgsfield.ai/creator-hub/help-center/account/who-owns-my-generations-and-can-i-use-them-commercially',
  refunds: 'https://higgsfield.ai/creator-hub/help-center/refunds/how-do-i-request-a-refund',
} as const;

/** Plan prices in USD: monthly, then the price a month billed yearly. Per seat for Team and Scale. */
export const HIGGSFIELD_PLANS = {
  starter: { monthly: 19, yearly: 19 },
  plus: { monthly: 59, yearly: 35 },
  /** The 3,000-credit Ultra; the first month is $89. */
  ultra: { monthly: 129, yearly: 59 },
  team: { monthly: 60, yearly: 45 },
  scale: { monthly: 119.99, yearly: 80 },
} as const;

/** Rules from the help center, as short facts. */
export const HIGGSFIELD_RULES = {
  /** Credits reset each cycle with no rollover on individual plans. */
  noRollover: true,
  /** Credit packs expire after this many days. */
  packDays: 90,
  /** Unlimited runs only on higgsfield.ai, in the standard queue. */
  unlimitedWebOnly: true,
  /** MCP, CLI, Canvas and Supercomputer never use Unlimited or free generations. */
  agentsAlwaysCharged: true,
  /** A job can be cancelled only while it is queued. */
  cancelOnlyQueued: true,
  /** Renewals are never refunded; a first purchase may be, within 7 days and minus a fee of up to 6%. */
  refundFeePercent: 6,
} as const;
