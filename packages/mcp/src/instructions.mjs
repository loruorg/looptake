/** What the client tells the model before it calls anything. Shared by stdio and hosted. */
import { ERROR_TYPES, RATE_LIMIT_GROUPS, TERMINAL_STATUSES } from './registry.mjs';

const BODY = `Looptake turns a brand's website into a daily short-form video engine: it generates short-form videos, schedules them, and posts them through ViceVox to TikTok, Instagram, YouTube and other networks. Every account is a ViceVox account: put its id under \`selectedAccounts.vicevox\`.

The loop, in the order it works: read the brand (looptake_get_me, looptake_list_workspaces, looptake_list_accounts) → generate suggestions (looptake_generate_suggestions, free, rate limited to ${RATE_LIMIT_GROUPS.generations.limit} calls per ${RATE_LIMIT_GROUPS.generations.windowSeconds}s) → read them back (looptake_list_generations, looptake_get_generation) → accept one (looptake_accept_generation) → schedule it (looptake_create_post) → watch it (looptake_get_post, looptake_get_analytics).

Rules that will save you a turn:
- Generation is free and publishing is not undoable. Generate widely, present the options, and stop before publishing.
- Tools whose description begins IRREVERSIBLE refuse to run without \`confirm: true\`. Do not set it on your own judgement; set it after the person you are working for has agreed to that specific call.
- Anything that answers 202 is queued, not done. Poll the tool named in the response until the status is terminal: a post is ${TERMINAL_STATUSES.post.join(', ')} (or any status once renderStatus is failed), a render is ${TERMINAL_STATUSES.render.join(' or ')}, a video is ${TERMINAL_STATUSES.video.join(' or ')}.
- Errors carry a machine-readable \`type\`: ${ERROR_TYPES.map((e) => e.type).join(', ')}. Read it rather than the message. \`invalid_input\` never succeeds on retry; \`rate_limited\` does after \`retryAfterSeconds\`; \`usage_limit_reached\` (402) does not until the plan's period resets, so offer the team's own provider keys or an upgrade; \`quota_exceeded\` does not until the month rolls over.`;

/** Hosted at /mcp: the key arrives as a Bearer header, so there is no env sentence. */
export const HOSTED_INSTRUCTIONS = BODY;

/** Local stdio. */
export const INSTRUCTIONS = `${BODY}
- The API key is supplied by the operator through the environment. There is no argument for it and you should never ask for one.`;

export const ADMIN_INSTRUCTIONS = `Looptake admin tools act on every team and user. Every change is written to the admin action log with its reason.
- Read before you change: find the user or team with looptake_admin_search_users or looptake_admin_list_teams first.
- Give a reason wherever a tool asks for one.
- Tools whose description begins IRREVERSIBLE refuse to run without \`confirm: true\`. Set it only after the operator has agreed to that specific call.`;
