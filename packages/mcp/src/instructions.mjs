/** What the client tells the model before it calls anything. Shared by stdio and hosted. */
import { ERROR_TYPES, RATE_LIMIT_GROUPS, TERMINAL_STATUSES } from './registry.mjs';

const BODY = `Looptake is the open-source AI video studio, hosted at looptake.com or on your own server. These tools make images, videos, speech and music on any model in its catalog, make videos with more than one shot, and post them through ViceVox to TikTok, Instagram, YouTube and other networks. Every account is a ViceVox account: put its id under \`selectedAccounts.vicevox\`.

Start with looptake_get_me: it answers the workspace, the credits left and the scopes of the key. Then pick one of three ways to work:
- One clip, picture or sound: looptake_advise_models or looptake_list_models → looptake_quote_model → looptake_start_lab_run → looptake_get_lab_run.
- A video with more than one shot: looptake_create_production → looptake_get_production → looptake_run_stage and looptake_approve_stage for each stage → looptake_export_production.
- A posting calendar: looptake_list_accounts → looptake_generate_suggestions (at most ${RATE_LIMIT_GROUPS.generations.limit} calls per ${RATE_LIMIT_GROUPS.generations.windowSeconds} s) → looptake_get_generation → looptake_accept_generation → looptake_create_post → looptake_get_post and looptake_get_analytics.

Rules:
- Writing suggestions takes a few credits, and media takes more. Accepting, scheduling and posting take none. Quote a job and tell the person its price before you run it. A failed job costs nothing.
- A post cannot be taken back. Show the options and stop before you publish.
- Tools whose description begins IRREVERSIBLE refuse to run without \`confirm: true\`. Do not set it on your own judgement; set it after the person has agreed to that specific call.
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
