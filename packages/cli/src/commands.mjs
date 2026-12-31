/**
 * The command table: the only place a command is declared. Dispatch and `--help` both walk it.
 * Method, path, scope, rate limit, cost, idempotency and flags come from the API registry.
 */
import { ENDPOINTS, RESOURCES, endpointById, endpointsFor } from './api-spec.gen.mjs';
import { usageError } from './exit.mjs';
import { GLOBAL_OPTIONS, IDEMPOTENCY_OPTION, WAIT_OPTIONS, hasAnyAccount, mergeSelectedAccounts, optionsForEndpoint, platformAccountOptions } from './options.mjs';
import { CREATE_OPTIONS, createCommand, createDryRun } from './create.mjs';
import { EDIT_OPTIONS, bulkCommand, bulkDryRun, clipCommand, clipDryRun, editCommand, editDryRun, remixCommand, remixDryRun } from './remix.mjs';
import { checkCommand, checkDryRun, initCommand, initDryRun, instructionsCommand, signupCommand, signupDryRun } from './agent-commands.mjs';
import { loginCommand, loginDryRun, logoutCommand, logoutDryRun, mcpCommand, mcpDryRun } from './local-commands.mjs';

/** An API-backed command. Everything not passed here is derived from the endpoint. */
function api(words, endpoint, extra = {}) {
  return { words, endpoint, ...extra };
}

/** The fourteen studio renders, named by their path slug: `looptake content character-swap …`. */
const studioCommands = endpointsFor('studio').map((ep) =>
  api(['content', ep.path.replace('/content/', '')], ep.id, {
    wait: 'content',
    examples: [`looptake content ${ep.path.replace('/content/', '')} --wait --json`],
  }),
);

export const COMMANDS = Object.freeze([
  // ── identity and credentials ──────────────────────────────────────────
  {
    words: ['login'],
    // The namespace the docs advertise, and the one the reference's getting-started uses. Kept as
    // aliases rather than as the primary spelling because `looptake login` is what a decade of CLIs
    // has taught people to type, and moving it would break every script that already runs it.
    aliases: [['auth', 'login']],
    summary: 'Store an API key for this machine.',
    description:
      'Reads the key from --key, from LOOPTAKE_API_KEY, from stdin when something is piped in, or from a hidden prompt. The key is verified against GET /me before it is written, because storing a key that does not work only moves the failure to the next command. The file is ~/.config/looptake/config.json at mode 0600.',
    extraOptions: [
      { flag: 'force', name: 'force', in: 'local', type: 'boolean', description: 'Store the key without verifying it first.' },
    ],
    handler: loginCommand,
    dryRun: loginDryRun,
    examples: ['looptake login', 'echo "$LOOPTAKE_API_KEY" | looptake login', 'looptake login --key lt_live_… --json'],
  },
  {
    words: ['logout'],
    aliases: [['auth', 'logout']],
    summary: 'Forget the stored API key.',
    description: 'Removes the key from the config file and leaves the rest of the file alone. An LOOPTAKE_API_KEY in the environment still wins over the file, so logging out does not disarm a shell that exported one.',
    handler: logoutCommand,
    dryRun: logoutDryRun,
  },
  api(['whoami'], 'get-me', {
    aliases: [['auth', 'whoami']],
    summary: 'Show the team, plan usage and scopes this key carries.',
    examples: ['looptake whoami', 'looptake whoami --json', 'looptake auth whoami'],
  }),

  // ── usage ─────────────────────────────────────────────────────────────
  api(['usage'], 'get-usage', { examples: ['looptake usage', 'looptake usage --json'] }),
  api(['billing', 'invoices'], 'get-billing-invoices'),

  // ── workspaces ────────────────────────────────────────────────────────
  api(['workspaces', 'list'], 'get-workspaces'),
  api(['workspaces', 'create'], 'post-workspaces', {
    examples: ['looptake workspaces create --name Northwind --website-url https://northwind.example'],
  }),
  api(['workspaces', 'get'], 'get-workspace', { examples: ['looptake workspaces get 91e14cbf-2c80-4b3b-a6bf-776bbde6b54c'] }),
  api(['workspaces', 'update'], 'patch-workspace', {
    examples: ['looptake workspaces update 91e14cbf-2c80-4b3b-a6bf-776bbde6b54c --timezone Europe/Lisbon'],
  }),
  api(['workspaces', 'archive'], 'post-workspace-archive', {
    summary: 'Stop a workspace without losing it.',
    examples: ['looptake workspaces archive d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f'],
  }),
  api(['workspaces', 'restore'], 'post-workspace-restore', {
    summary: 'Resume an archived workspace.',
    examples: ['looptake workspaces restore d0e2f3a4-5b6c-4d7e-8f90-1a2b3c4d5e6f'],
  }),
  api(['workspaces', 'default'], 'post-workspace-default', {
    summary: 'Set the workspace a call that omits --workspace-id lands in.',
    examples: ['looptake workspaces default 91e14cbf-2c80-4b3b-a6bf-776bbde6b54c'],
  }),
  api(['brand-kit', 'get'], 'get-workspace-brand-kit', {
    examples: ['looptake brand-kit get 91e14cbf-2c80-4b3b-a6bf-776bbde6b54c'],
  }),
  api(['brand-kit', 'update'], 'patch-workspace-brand-kit', {
    examples: ['looptake brand-kit update 91e14cbf-2c80-4b3b-a6bf-776bbde6b54c --primary-color "#ff0066" --watermark'],
  }),
  api(['brand-kit', 'reset'], 'delete-workspace-brand-kit', {
    examples: ['looptake brand-kit reset 91e14cbf-2c80-4b3b-a6bf-776bbde6b54c'],
  }),

  // ── accounts ──────────────────────────────────────────────────────────
  api(['accounts', 'list'], 'get-accounts', { examples: ['looptake accounts list --owner-type brand'] }),
  api(['accounts', 'vicevox'], 'get-vicevox', { examples: ['looptake accounts vicevox'] }),
  api(['accounts', 'vicevox-key'], 'post-vicevox-api-key', { examples: ['looptake accounts vicevox-key --vicevox-key btk1_…'] }),

  // ── generations ───────────────────────────────────────────────────────
  {
    words: ['create'],
    endpoint: 'post-videos',
    summary: 'Make a video from one sentence.',
    description:
      'POST /videos with the prompt as the first argument. --wait polls until the video is ready. --post tiktok posts it to the first connected ViceVox account on that network, now or at --at.',
    wait: 'creation',
    extraOptions: CREATE_OPTIONS,
    optionOverrides: { prompt: { required: false } },
    handler: createCommand,
    dryRun: createDryRun,
    examples: [
      'looptake create "Three mistakes new runners make" --length 30s --wait',
      'looptake create "Cold brew at home in one jar" --voice nova --post tiktok --at 2026-09-01T15:00:00Z',
    ],
  },
  {
    words: ['remix'],
    endpoint: 'post-remix',
    summary: 'Remix a viral video onto your topic.',
    description: 'POST /remix with the link as the first argument. The new video copies the structure, never the media. --wait polls until it is ready.',
    wait: 'creation',
    optionOverrides: { url: { required: false } },
    handler: remixCommand,
    dryRun: remixDryRun,
    examples: ['looptake remix https://www.tiktok.com/@runcoach/video/7412345678901234567 --topic "Meal prep for nurses" --wait'],
  },
  {
    words: ['edit'],
    endpoint: 'post-video-edit',
    summary: 'Re-render a video from edited scenes.',
    description: 'POST /videos/{id}/edit with the video id as the first argument and one --scene per scene, hook first. No AI rewrite. --wait polls the new video.',
    wait: 'creation',
    extraOptions: EDIT_OPTIONS,
    optionOverrides: { scenes: { required: false } },
    handler: editCommand,
    dryRun: editDryRun,
    examples: ['looptake edit 3f2b8f4e-6a51-4c55-9d0b-5c0f1b7e2a10 --scene "Three mistakes new runners make" --scene "Too fast, too soon" --wait'],
  },
  {
    words: ['clip'],
    endpoint: 'post-clips',
    summary: 'Cut a long video into scored 9:16 clips.',
    description: 'POST /clips with a public video URL or an asset id as the first argument. Uses the plan per started minute of source. --wait polls until the clips are ready.',
    wait: 'creation',
    handler: clipCommand,
    dryRun: clipDryRun,
    examples: ['looptake clip https://cdn.example.com/podcast-ep-12.mp4 --count 5 --wait', 'looptake clip a7273471-d932-4f9a-958e-79abdd1f3fd7 --length 30s'],
  },
  {
    words: ['bulk'],
    endpoint: 'post-videos-bulk',
    summary: 'Make up to 100 videos from a CSV file.',
    description: 'POST /videos/bulk with the CSV file as the first argument. Columns: prompt, length, format, schedule_at, accounts. --validate-only checks the rows; --wait polls the batch.',
    wait: 'bulk',
    handler: bulkCommand,
    dryRun: bulkDryRun,
    examples: ['looptake bulk prompts.csv --validate-only', 'looptake bulk prompts.csv --timezone Europe/Lisbon --wait'],
  },
  api(['bulk-status'], 'get-videos-bulk', { wait: 'bulk', examples: ['looptake bulk-status 2b4c6d8e-0f1a-4b3c-9d5e-7f8a9b0c1d2e --wait'] }),
  api(['generate'], 'post-generations', {
    aliases: [['generations', 'create']],
    examples: ['looptake generate --count 3 --format walloftext', 'looptake generate --count 5 --prompt "September launch" --json'],
  }),
  api(['generations', 'list'], 'get-generations', { examples: ['looptake generations list --status pending --limit 20'] }),
  api(['generations', 'get'], 'get-generation', { examples: ['looptake generations get 6522d1ec-2c11-4d3a-b078-6f6cfe9f217b --json'] }),
  api(['generations', 'accept'], 'post-generation-accept', {
    wait: 'content',
    examples: ['looptake generations accept 6522d1ec-2c11-4d3a-b078-6f6cfe9f217b --wait'],
  }),
  api(['generations', 'variants'], 'post-generation-variants', {
    examples: ['looptake generations variants 6522d1ec-2c11-4d3a-b078-6f6cfe9f217b --count 3'],
  }),

  // ── posts ─────────────────────────────────────────────────────────────
  api(['posts', 'create'], 'post-posts', {
    wait: 'post',
    extraOptions: platformAccountOptions(),
    // `selectedAccounts` is required by the API, but the CLI offers --vicevox
    // as well, so the requirement is checked after those have been merged in rather than by the
    // parser, which would reject a perfectly good `--vicevox acc_1`.
    optionOverrides: { selectedAccounts: { required: false } },
    transform: postsCreateTransform,
    examples: [
      'looptake posts create --suggestion-id 6522d1ec-2c11-4d3a-b078-6f6cfe9f217b --vicevox ff9d429b-07c5-4320-a98c-ac6e1791b828 --schedule asap --wait',
      'looptake posts create --deck @deck.json --format walloftext --vicevox ff9d429b-07c5-4320-a98c-ac6e1791b828 --at 2026-09-01T15:00:00Z',
    ],
  }),
  // The look before the leap. Same accounts flags as `create` and the same
  // `selectedAccounts`-after-merge rule, and deliberately no `--wait` and no idempotency key:
  // nothing is created, so there is no status to poll and no stored response to replay.
  api(['posts', 'preview'], 'post-posts-preview', {
    extraOptions: platformAccountOptions(),
    optionOverrides: { selectedAccounts: { required: false } },
    transform: postsPreviewTransform,
    examples: [
      'looptake posts preview --vicevox ff9d429b-07c5-4320-a98c-ac6e1791b828 --vicevox 1c74c860-000b-4136-88a7-a17f31019346 --caption "One stockout costs more than a year of forecasting" --json',
    ],
  }),
  // `--csv @plan.csv` or `--csv @-` (stdin), via `coerceOne`'s `@` handling. No `--wait`: each row
  // continues separately; use `looptake posts get <id> --wait`.
  api(['posts', 'import'], 'post-posts-import', {
    extraOptions: platformAccountOptions(),
    optionOverrides: { selectedAccounts: { required: false } },
    transform: postsImportTransform,
    examples: [
      'looptake posts import --csv @plan.csv --vicevox ff9d429b-07c5-4320-a98c-ac6e1791b828 --timezone Europe/Lisbon --validate-only',
      'looptake posts import --csv @plan.csv --vicevox ff9d429b-07c5-4320-a98c-ac6e1791b828 --timezone Europe/Lisbon',
    ],
  }),
  api(['posts', 'list'], 'get-posts', { examples: ['looptake posts list --status scheduled --limit 50 --json'] }),
  api(['posts', 'get'], 'get-post', { wait: 'post', examples: ['looptake posts get 973821cf-5cc7-44f7-8795-e68da31c59ef --wait --timeout 300'] }),
  api(['posts', 'cancel'], 'delete-post', { examples: ['looptake posts cancel 973821cf-5cc7-44f7-8795-e68da31c59ef'] }),
  // Both decisions are here because the table has to reach every published endpoint, and both say
  // in their own help that a key cannot make one: the API requires the credential to be a person,
  // so these exit 3 (forbidden) for any key, however many scopes it holds.
  api(['posts', 'approve'], 'post-post-approve', {
    examples: ['looptake posts approve 973821cf-5cc7-44f7-8795-e68da31c59ef --reason "Checked against the pricing page."'],
  }),
  api(['posts', 'reject'], 'post-post-reject', {
    examples: [
      'looptake posts reject 973821cf-5cc7-44f7-8795-e68da31c59ef --reason "The claim in line two is not one we can make."',
      'looptake posts reject 973821cf-5cc7-44f7-8795-e68da31c59ef',
    ],
  }),
  // The release. `posts:write`, and no `wait: 'post'` — a draft released to next Tuesday would hold
  // a `--wait` open for a week, because `WaitKind::Post` polls to a terminal status and being
  // scheduled is not one. `posts get --wait` is the command for watching one that is on its way.
  api(['posts', 'publish'], 'post-post-publish', {
    examples: ['looptake posts publish 973821cf-5cc7-44f7-8795-e68da31c59ef'],
  }),
  // The edit half of the calendar. `posts:write`, unlike the two decisions above it, so a key can
  // move a post — and the help says what that does to an approval, because a customer whose post
  // silently went back into the review queue would otherwise learn it from the response body.
  api(['posts', 'reschedule'], 'post-post-reschedule', {
    examples: [
      'looptake posts reschedule 973821cf-5cc7-44f7-8795-e68da31c59ef --scheduled-time 2026-09-04T09:00:00Z',
      'looptake posts reschedule 973821cf-5cc7-44f7-8795-e68da31c59ef --scheduled-time 2026-09-04T09:00:00Z --timezone Europe/Lisbon',
    ],
  }),
  // Edit the words. The post keeps its id, approval and short links; the help says an edit re-opens
  // approval.
  api(['posts', 'edit'], 'patch-post', {
    examples: [
      'looptake posts edit 973821cf-5cc7-44f7-8795-e68da31c59ef --caption "The maths nobody runs before they run out of stock."',
      'looptake posts edit 973821cf-5cc7-44f7-8795-e68da31c59ef --hashtags retail,inventory',
    ],
  }),
  api(['calendar'], 'get-calendar', { examples: ['looptake calendar --from 2026-09-01 --to 2026-09-30'] }),

  // ── automations ───────────────────────────────────────────────────────
  api(['automations', 'create'], 'post-automations', {
    extraOptions: platformAccountOptions(),
    transform: ({ values, body }) => mergeSelectedAccounts(values, body),
    examples: ['looptake automations create --name "September daily" --cadence @cadence.json --vicevox ff9d429b-07c5-4320-a98c-ac6e1791b828'],
  }),
  api(['automations', 'list'], 'get-automations'),
  api(['automations', 'get'], 'get-automation', { wait: 'automation' }),
  api(['automations', 'update'], 'patch-automation', { examples: ['looptake automations update 4ecde50a-7af3-43b9-b66e-a36422c7e51f --name "October daily"'] }),
  api(['automations', 'generate'], 'post-automation-generate', {
    // `automationGenerate`, not `automation`: this command asked for a run to be filled, so a
    // status that is not a generated run is a failure and has to exit non-zero.
    wait: 'automationGenerate',
    examples: ['looptake automations generate 4ecde50a-7af3-43b9-b66e-a36422c7e51f --wait --timeout 900'],
  }),
  api(['automations', 'extend'], 'post-automation-extend', { wait: 'automationGenerate', examples: ['looptake automations extend 4ecde50a-7af3-43b9-b66e-a36422c7e51f --days 14'] }),
  api(['automations', 'launch'], 'post-automation-launch', { examples: ['looptake automations launch 4ecde50a-7af3-43b9-b66e-a36422c7e51f'] }),
  api(['automations', 'pause'], 'post-automation-pause', {
    examples: ['looptake automations pause 4ecde50a-7af3-43b9-b66e-a36422c7e51f'],
  }),
  api(['automations', 'resume'], 'post-automation-resume', {
    examples: ['looptake automations resume 4ecde50a-7af3-43b9-b66e-a36422c7e51f'],
  }),
  api(['automations', 'cancel'], 'post-automation-cancel'),
  api(['automations', 'posts'], 'get-automation-posts', { examples: ['looptake automations posts 4ecde50a-7af3-43b9-b66e-a36422c7e51f --status scheduled'] }),

  // ── influencers ───────────────────────────────────────────────────────
  api(['influencers', 'list'], 'get-influencers', { examples: ['looptake influencers list --search Mara'] }),
  api(['influencers', 'create'], 'post-influencers', {
    examples: [
      'looptake influencers create --name Nova --image-url https://cdn.example.com/nova.jpg --subject synthetic',
      'looptake influencers create --name Mara --image-url https://cdn.example.com/mara.jpg --subject real_person --consent @consent.json',
    ],
  }),
  api(['influencers', 'consent-artefact'], 'post-influencer-consent-artefact', {
    examples: ['looptake influencers consent-artefact --kind written_release --filename release.pdf --bytes 184320 --json'],
  }),
  api(['influencers', 'consent'], 'post-influencer-consent', {
    examples: [
      'looptake influencers consent d076f17e-4529-48a3-b5fe-860bc329c5b4 --action withdraw --statement "The subject withdrew by email on 12 August."',
      'looptake influencers consent d076f17e-4529-48a3-b5fe-860bc329c5b4 --action attest --statement "Release on file." --artefact @artefact.json',
    ],
  }),
  api(['influencers', 'get'], 'get-influencer'),
  api(['influencers', 'delete'], 'delete-influencer', {
    examples: ['looptake influencers delete d076f17e-4529-48a3-b5fe-860bc329c5b4'],
  }),
  api(['influencers', 'videos'], 'get-influencer-videos', { examples: ['looptake influencers videos d076f17e-4529-48a3-b5fe-860bc329c5b4'] }),
  api(['influencers', 'render'], 'post-influencer-videos', {
    summary: 'Render a talking-head video for an influencer. Uses the plan per second of video.',
    wait: 'video',
    examples: ['looptake influencers render d076f17e-4529-48a3-b5fe-860bc329c5b4 --script "Three numbers decide your reorder point." --duration 12 --wait'],
  }),
  api(['videos', 'get'], 'get-video', { wait: 'video', examples: ['looptake videos get 08363fcd-f524-4126-b68d-fd64f2f9c09e --wait'] }),

  // ── assets ────────────────────────────────────────────────────────────
  api(['assets', 'list'], 'get-assets', { examples: ['looptake assets list --kind video --turbo-enabled true'] }),
  api(['assets', 'create'], 'post-assets', { examples: ['looptake assets create --url https://cdn.example.com/aisle.mp4 --kind video'] }),
  api(['assets', 'upload'], 'post-uploads', {
    examples: ['looptake assets upload --filename aisle.mp4 --content-type video/mp4 --bytes 4812004 --json'],
  }),
  api(['assets', 'complete'], 'post-upload-complete', {
    examples: ['looptake assets complete a7273471-d932-4f9a-958e-79abdd1f3fd7 --name "Warehouse aisle"'],
  }),
  api(['assets', 'update'], 'patch-asset', { examples: ['looptake assets update a7273471-d932-4f9a-958e-79abdd1f3fd7 --name "Warehouse aisle" --turbo-enabled false'] }),
  api(['assets', 'delete'], 'delete-asset', { examples: ['looptake assets delete a7273471-d932-4f9a-958e-79abdd1f3fd7'] }),
  api(['assets', 'link'], 'get-asset-share', { examples: ['looptake assets link a7273471-d932-4f9a-958e-79abdd1f3fd7'] }),
  api(['assets', 'share'], 'post-asset-share', {
    examples: ['looptake assets share a7273471-d932-4f9a-958e-79abdd1f3fd7 --title "Shop front"'],
  }),
  api(['assets', 'unshare'], 'delete-asset-share', { examples: ['looptake assets unshare a7273471-d932-4f9a-958e-79abdd1f3fd7'] }),

  // ── content ───────────────────────────────────────────────────────────
  api(['content', 'status'], 'get-content', { wait: 'content', examples: ['looptake content status c02119cb-ed7a-40ed-87fe-c18edc1fa1a2 --wait'] }),
  api(['content', 'download'], 'get-content-download', {
    // A 409 here is not a failure: it means this call started the render. With --wait the CLI
    // keeps asking until the media exists, which is what the endpoint's own note prescribes.
    retryOnConflict: true,
    wait: 'self',
    examples: ['looptake content download c02119cb-ed7a-40ed-87fe-c18edc1fa1a2 --wait --json'],
  }),
  ...studioCommands,

  // ── analytics, trends ─────────────────────────────────────────────────
  api(['analytics', 'overview'], 'get-analytics-overview', { examples: ['looptake analytics overview --window 28d'] }),
  api(['analytics', 'posts'], 'get-analytics-posts', { examples: ['looptake analytics posts --sort views --order desc --limit 10'] }),
  // The one command whose stdout is a file rather than an envelope. `--json` is refused on it by
  // the dispatcher rather than ignored; see `runApiCommand`.
  api(['analytics', 'export'], 'get-analytics-export', {
    summary: 'Write per-post performance to stdout as CSV.',
    examples: ['looptake analytics export --from 2026-08-01 --to 2026-08-31 > august.csv'],
  }),
  api(['analytics', 'share'], 'post-analytics-reports', {
    summary: 'Mint a link that shows one period of numbers to somebody with no account.',
    examples: ['looptake analytics share --recipient-label "Dana at Acme" --window 28d'],
  }),
  api(['analytics', 'revoke'], 'delete-analytics-report', {
    summary: 'Kill a shared report link.',
    examples: ['looptake analytics revoke b1f0c2d4-8f3a-4a2e-9c17-6b0d5e8a4412'],
  }),
  api(['trends'], 'get-trends', { examples: ['looptake trends --platform tiktok --kind sound'] }),

  // ── webhooks ──────────────────────────────────────────────────────────
  api(['webhooks', 'list'], 'get-webhooks'),
  api(['webhooks', 'create'], 'post-webhooks', {
    examples: ['looptake webhooks create --url https://example.com/hooks/looptake --events post.published,post.failed'],
  }),
  api(['webhooks', 'update'], 'patch-webhook', {
    examples: ['looptake webhooks update ae7ede5e-9f5a-42a3-8901-40b74b2130af --active=true'],
  }),
  api(['webhooks', 'delete'], 'delete-webhook', { examples: ['looptake webhooks delete ae7ede5e-9f5a-42a3-8901-40b74b2130af'] }),

  // ── AI providers ──────────────────────────────────────────────────────
  api(['providers', 'list'], 'get-providers', { examples: ['looptake providers list', 'looptake providers list --scope instance'] }),
  api(['providers', 'add'], 'post-providers', {
    // `--key` is the API key on every command.
    optionOverrides: { key: { flag: 'provider-key', name: 'providerKey', wire: 'key' } },
    examples: ['looptake providers add --kind fal --provider-key "$FAL_KEY"'],
  }),
  api(['providers', 'update'], 'patch-provider', {
    optionOverrides: { key: { flag: 'provider-key', name: 'providerKey', wire: 'key' } },
    examples: ['looptake providers update 4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c --enabled=false'],
  }),
  api(['providers', 'remove'], 'delete-provider', { examples: ['looptake providers remove 4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c'] }),
  api(['providers', 'test'], 'post-provider-test', { examples: ['looptake providers test 4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c'] }),
  api(['providers', 'routes'], 'get-provider-routes', { examples: ['looptake providers routes --model bytedance/seedance-2.0'] }),
  api(['providers', 'set-routes'], 'post-provider-routes', {
    examples: [
      'looptake providers set-routes --model bytedance/seedance-2.0 --routes \'[{"connectionId":"4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c"}]\'',
    ],
  }),
  api(['providers', 'default'], 'post-provider-defaults', { examples: ['looptake providers default --role speech --model hexgrad/kokoro-82m'] }),
  api(['providers', 'add-model'], 'post-provider-models', {
    examples: ['looptake providers add-model 4f9c2a1e-7b3d-4e8f-9a6c-1d2e3f4a5b6c --slug flux-local --kind image --upstream flux --template @flux.json'],
  }),
  api(['providers', 'remove-model'], 'delete-provider-model', { examples: ['looptake providers remove-model --model custom/flux-local'] }),

  // ── the Lab ───────────────────────────────────────────────────────────
  api(['models', 'list'], 'get-models', { examples: ['looptake models list --kind video --tag dialogue'] }),
  api(['models', 'quote'], 'post-models-quote', {
    examples: ['looptake models quote --model bytedance/seedance-2.5 --tier 480p --seconds 4'],
  }),
  api(['lab', 'run'], 'post-lab-runs', {
    wait: 'labRun',
    optionOverrides: {
      // `--key` is the API key on every command.
      key: { flag: 'music-key', name: 'musicKey', wire: 'key' },
      turns: {
        type: 'object',
        description: 'A dialogue, for speech, as JSON or @file: 2 to 40 turns `{speaker, text, voice?, instructions?}`, such as `[{"speaker":"Ana","text":"…"},{"speaker":"Ben","text":"…"}]`. Every model must have `multiSpeaker`.',
      },
    },
    examples: [
      'looptake lab run --kind video --prompt "A raccoon behind a café counter sighs at the camera" --models bytedance/seedance-2.5,bytedance/seedance-2.0-fast --draft --seconds 4',
    ],
  }),
  api(['lab', 'runs'], 'get-lab-runs', { examples: ['looptake lab runs --limit 5', 'looptake lab runs --kind lipsync,avatar --liked --search raccoon'] }),
  api(['lab', 'get'], 'get-lab-run', { wait: 'labRun', examples: ['looptake lab get 5d8f2c1a-7b3e-4c9d-8e1f-2a3b4c5d6e7f'] }),
  api(['lab', 'finish'], 'post-lab-item-finish', {
    examples: ['looptake lab finish 0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d', 'looptake lab finish 0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d --upscale'],
  }),
  api(['lab', 'plan'], 'post-lab-chains', {
    optionOverrides: {
      steps: {
        type: 'object',
        description: 'The steps as JSON or @file: `[{"tool":"video","from":[],"settings":{…}},{"tool":"caption","from":[1],"settings":{}}]`. A plan card from `lab brief` carries them.',
      },
      sources: { type: 'object', required: false, description: 'What the plan cites, as JSON or @file: `[{"kind":"trend","id":"…","label":"…"}]`.' },
    },
    examples: ['looptake lab plan --title "Bottle ad, captioned" --steps @plan.json'],
  }),
  api(['lab', 'plan-get'], 'get-lab-chain', { examples: ['looptake lab plan-get 3c9d2e1f-8a7b-4c6d-9e0f-1a2b3c4d5e6f'] }),
  api(['lab', 'link'], 'get-lab-item-share', { examples: ['looptake lab link 0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d'] }),
  api(['lab', 'share'], 'post-lab-item-share', {
    examples: ['looptake lab share 0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d --title "Fox in the snow" --show-prompt'],
  }),
  api(['lab', 'unshare'], 'delete-lab-item-share', { examples: ['looptake lab unshare 0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d'] }),
  api(['lab', 'mark'], 'patch-lab-item', {
    examples: ['looptake lab mark 0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d --liked=true', 'looptake lab mark 0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d --downloaded'],
  }),
  api(['lab', 'advise'], 'post-lab-advise', {
    examples: ['looptake lab advise --prompt "A raccoon at a café counter, talking" --seconds 8 --audio --budget-usd 1'],
  }),
  api(['lab', 'compose'], 'post-lab-compose', { examples: ['looptake lab compose --idea "A raccoon runs the late shift at a café" --seconds 8'] }),
  api(['lab', 'brief'], 'post-lab-brief', {
    optionOverrides: {
      messages: {
        type: 'object',
        required: false,
        description: 'The conversation as JSON, `[{"role":"user","content":"…"}]`, or @file. --say adds a customer turn at the end.',
      },
    },
    extraOptions: [
      { flag: 'say', name: 'say', in: 'local', type: 'string', description: 'The brief in plain words, sent as the last customer turn.' },
    ],
    transform: briefTransform,
    examples: [
      'looptake lab brief --say "3 TikTok ads for my orange water bottle, realistic, under $5 total"',
      'looptake lab brief --messages @conversation.json',
    ],
  }),

  // ── looks ──────────────────────────────────────────────
  api(['apps', 'list'], 'get-apps', { examples: ['looptake apps list', 'looptake apps list --all'] }),
  api(['apps', 'effects'], 'get-effects', { examples: ['looptake apps effects --json'] }),
  api(['apps', 'get'], 'get-app', { examples: ['looptake apps get headshot'] }),
  api(['apps', 'run'], 'post-app-run', {
    optionOverrides: {
      inputs: { type: 'object', description: 'One string per input key, as JSON or @file: `{"photo":"https://cdn.example.com/me.jpg"}`.' },
    },
    examples: ['looptake apps run melt --inputs \'{"photo":"https://cdn.example.com/me.jpg"}\''],
  }),
  api(['apps', 'camera-moves'], 'get-camera-moves', { examples: ['looptake apps camera-moves --json'] }),
  api(['looks', 'list'], 'get-looks'),
  api(['looks', 'create'], 'post-looks', {
    examples: ['looptake looks create --name "Sodium night" --prompt "Shot on an old phone at night, orange cast." --palette "#ff8a00,#1a1a2e"'],
  }),
  api(['looks', 'delete'], 'delete-look', { examples: ['looptake looks delete 7f0b4e3c-9d5a-4e1f-8a3b-4c5d6e7f8091'] }),
  api(['looks', 'from-image'], 'post-looks-from-image', { examples: ['looptake looks from-image --image-url https://cdn.example.com/night.jpg'] }),

  // ── elements ──────────────────────────────────────────────────────────
  api(['elements', 'list'], 'get-elements', { examples: ['looptake elements list --kind character'] }),
  api(['elements', 'get'], 'get-element'),
  api(['elements', 'create'], 'post-elements', {
    examples: ['looptake elements create --kind location --name "The kitchen" --description "A tiled kitchen at night."'],
  }),
  api(['elements', 'edit'], 'patch-element', { examples: ['looptake elements edit ee1a2b3c-4d5e-4f60-8a71-b2c3d4e5f601 --persona "Dry and kind."'] }),
  api(['elements', 'delete'], 'delete-element'),
  api(['elements', 'versions'], 'get-element-versions'),
  api(['elements', 'version'], 'get-element-version'),
  api(['elements', 'add-image'], 'post-element-images'),
  api(['elements', 'consent'], 'post-element-consent'),
  api(['elements', 'resolve'], 'post-elements-resolve', {
    examples: ['looptake elements resolve --prompt "@mina in @kitchen" --kind video'],
  }),
  api(['elements', 'builder'], 'get-elements-builder'),
  api(['elements', 'starters'], 'get-elements-starters'),
  api(['elements', 'copy-starter'], 'post-elements-starter', { examples: ['looptake elements copy-starter loopy'] }),
  api(['elements', 'from-prompt'], 'post-elements-from-prompt', {
    examples: ['looptake elements from-prompt --prompt "a grumpy lighthouse keeper cat"'],
  }),
  api(['elements', 'from-photos'], 'post-elements-from-photos'),
  api(['elements', 'from-product'], 'post-elements-from-product', { examples: ['looptake elements from-product --url https://shop.example/thermo'] }),
  api(['elements', 'from-script'], 'post-elements-from-script', { examples: ['looptake elements from-script --script @script.txt'] }),
  api(['elements', 'check'], 'post-element-check'),
  api(['elements', 'cast'], 'post-elements-from-builder', {
    examples: ['looptake elements cast --name Vera --brief \'{"style":"clay","look":"feminine"}\''],
  }),
  api(['elements', 'sheet'], 'post-element-sheet'),
  api(['elements', 'voice-preview'], 'post-element-voice-preview'),

  // ── productions and series ────────────────────────────────────────────
  api(['productions', 'templates'], 'get-production-templates'),
  api(['productions', 'list'], 'get-productions', { examples: ['looptake productions list --status approval'] }),
  api(['productions', 'create'], 'post-productions', {
    wait: 'production',
    examples: ['looptake productions create --title "The note in the dryer" --template micro-drama --idea "A nurse finds a note in a dryer at 3 a.m." --seconds 75'],
  }),
  api(['productions', 'get'], 'get-production', { wait: 'production', examples: ['looptake productions get 3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8'] }),
  api(['productions', 'update'], 'patch-production', {
    examples: ['looptake productions update 3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8 --revision 3 --script @script.json'],
  }),
  api(['productions', 'delete'], 'delete-production'),
  api(['productions', 'run'], 'post-production-stage-run', {
    wait: 'production',
    examples: ['looptake productions run 3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8 script --notes "Make the ending sadder."'],
  }),
  api(['productions', 'approve'], 'post-production-stage-approve', {
    wait: 'production',
    examples: ['looptake productions approve 3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8 storyboard'],
  }),
  api(['productions', 'cancel'], 'post-production-cancel'),
  api(['productions', 'retake'], 'post-production-takes', {
    examples: ['looptake productions retake 3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8 --owner 6a7b8c9d-0e1f-4a2b-8c3d-4e5f6a7b8c9d --purpose video'],
  }),
  api(['productions', 'pick'], 'post-production-take-pick'),
  api(['productions', 'timeline'], 'get-production-timeline'),
  api(['productions', 'edit'], 'patch-production-timeline', {
    examples: ['looptake productions edit 3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8 --revision 9 --timeline @timeline.json'],
  }),
  api(['productions', 'export'], 'get-production-export'),
  api(['productions', 'publish'], 'post-production-publish', {
    examples: ['looptake productions publish 3d1f6a2b-7c8e-4f90-a1b2-c3d4e5f6a7b8 --accounts 5b0e4f0a-2c1d-4e3f-9a8b-7c6d5e4f3a2b --caption "Episode 1."'],
  }),
  api(['series', 'list'], 'get-series-list'),
  api(['series', 'create'], 'post-series', {
    examples: ['looptake series create --title "Dryer Wars" --bible \'{"premise":"Two rival laundromats on one street."}\''],
  }),
  api(['series', 'get'], 'get-series'),
  api(['series', 'update'], 'patch-series'),

  // ── brand ─────────────────────────────────────────────────────────────
  api(['brand', 'analyze'], 'post-brand-analyze', {
    wait: 'brand',
    examples: ['looptake brand analyze --url https://northwind.example --wait'],
  }),
  api(['brand', 'clear'], 'delete-brand', {
    examples: ['looptake brand clear --workspace-id 91e14cbf-2c80-4b3b-a6bf-776bbde6b54c'],
  }),

  // ── local ─────────────────────────────────────────────────────────────
  {
    words: ['instructions'],
    summary: 'Print the guide for coding agents.',
    description:
      'Prints how to set up, make a video, make a production, post and connect MCP, and what only a person can do. It is Markdown, the same text as https://looptake.com/developers/docs/agents.md. Needs no key.',
    handler: instructionsCommand,
    // It sends and changes nothing, so a dry run is the same.
    dryRun: instructionsCommand,
    examples: ['looptake instructions'],
  },
  {
    words: ['check'],
    summary: 'Say what the setup still needs.',
    description:
      'Reads the key, its scopes, the credits left and the accounts to post to. Each missing thing comes with the command or the page that fixes it. Exits 0 when the key can make videos, else 3. Posting is optional: `data.ready.post` says if it works.',
    handler: checkCommand,
    dryRun: checkDryRun,
    examples: ['looptake check', 'looptake check --json'],
  },
  {
    words: ['signup'],
    summary: 'Make an account and its API key.',
    description:
      'Makes an account on Looptake Cloud, on the Free plan, and an API key with every scope. Stores the key for the next commands. The password goes to a file at mode 0600 beside the config, for the web app. No browser is needed. No job that takes credits starts until the person opens the link that Looptake sends to the address. An account accepts the terms at https://looptake.com/terms, so tell the user first. With --base it makes the first account of your own server, which becomes the admin.',
    extraOptions: [
      { flag: 'email', name: 'email', in: 'local', type: 'string', description: 'The address the user signs in with.' },
    ],
    handler: signupCommand,
    dryRun: signupDryRun,
    examples: ['looptake signup --email you@example.com', 'looptake signup --base http://localhost:8080/api/v1 --email you@example.com'],
  },
  {
    words: ['init'],
    summary: 'Add the Looptake skill to this project.',
    description:
      'Writes a short skill to .claude/skills/looptake and .agents/skills/looptake, so a coding agent in this project finds `looptake instructions`. Needs no key.',
    extraOptions: [
      { flag: 'dir', name: 'dir', in: 'local', type: 'string', description: 'The project folder. Defaults to the current one.' },
      { flag: 'global', name: 'global', in: 'local', type: 'boolean', description: 'Write to your home folder, for every project.' },
      { flag: 'force', name: 'force', in: 'local', type: 'boolean', description: 'Replace a skill file that has other text.' },
    ],
    handler: initCommand,
    dryRun: initDryRun,
    examples: ['looptake init', 'looptake init --global'],
  },
  {
    words: ['mcp'],
    summary: 'Run the Looptake MCP server on stdio.',
    description:
      'Starts the stdio MCP server, from an installed @looptake/mcp or with `npx -y @looptake/mcp`, so an agent can drive the same API through tools instead of a shell. The resolved API key and base URL are passed to the child in its environment, so `looptake login` is enough to configure it. Everything after `--` is forwarded to the server.',
    extraOptions: [
      { flag: 'print-entry', name: 'printEntry', in: 'local', type: 'boolean', description: 'Print the resolved server entry point and exit without starting it.' },
    ],
    handler: mcpCommand,
    dryRun: mcpDryRun,
    examples: ['looptake mcp', 'looptake mcp --print-entry'],
  },
]);

// ─────────────────────────── local validation ───────────────────────────

/** `--say` is one more customer turn; without it, `--messages` must carry the conversation. */
function briefTransform({ values, body }) {
  const turns = Array.isArray(body.messages) ? body.messages : [];
  if (typeof values.say === 'string' && values.say.trim() !== '') turns.push({ role: 'user', content: values.say.trim() });
  if (turns.length === 0) throw usageError('a brief needs words', 'Pass --say "…", or --messages with the conversation as JSON.');
  body.messages = turns;
}

/** The four content sources, in the order the API resolves them. */
const POST_SOURCES = ['suggestionId', 'contentId', 'deck', 'videoUrl', 'images'];

function postsCreateTransform({ values, body }) {
  mergeSelectedAccounts(values, body);

  if (!POST_SOURCES.some((key) => body[key] !== undefined)) {
    throw usageError(
      'a post needs a content source',
      'One of --suggestion-id, --content-id, --deck (with --format), --video-url or --images.',
    );
  }
  if (body.deck !== undefined && body.format === undefined) {
    throw usageError('--deck needs --format', 'The format tells the renderer how to read the deck.');
  }
  if (!hasAnyAccount(body.selectedAccounts)) {
    throw usageError(
      'no accounts selected',
      'Pass --vicevox with account ids from `looptake accounts list`, or --selected-accounts with the JSON object.',
    );
  }
  // A time without a schedule mode is unambiguous, and inferring it here saves a round trip that
  // would come back as `invalid_input`.
  if (body.scheduledTime !== undefined && body.schedule === undefined) body.schedule = 'scheduled';
  if (body.schedule === 'scheduled' && body.scheduledTime === undefined) {
    throw usageError('--schedule scheduled needs --scheduled-time', 'An ISO 8601 time in the future, for example 2026-09-01T15:00:00Z.');
  }
}

/**
 * The import's local rules: accounts are required (as in `create`), and a note about
 * `--validate-only`, which catches a file read in the wrong timezone.
 */
function postsImportTransform({ values, body }) {
  mergeSelectedAccounts(values, body);
  if (!hasAnyAccount(body.selectedAccounts)) {
    throw usageError(
      'no accounts selected',
      'Every row in the file publishes to the same accounts. Pass --vicevox with account ids from `looptake accounts list`, or --selected-accounts with the JSON object.',
    );
  }
  if (typeof body.csv === 'string' && body.csv.trim() === '') {
    throw usageError(
      '--csv is empty',
      'Pass the file with --csv @plan.csv, or pipe it in with --csv @-. An import file starts with a header row naming its columns: caption, videoUrl, scheduledTime, hashtags.',
    );
  }
}

/**
 * The preview's only local rule: at least one account. No content source is needed.
 */
function postsPreviewTransform({ values, body }) {
  mergeSelectedAccounts(values, body);
  if (!hasAnyAccount(body.selectedAccounts)) {
    throw usageError(
      'no accounts selected',
      'A preview is per account. Pass --vicevox with account ids from `looptake accounts list`, or --selected-accounts with the JSON object.',
    );
  }
}

// ─────────────────────────── derived views ───────────────────────────

/** Every spelling of a command, including aliases, keyed by its words joined with a space. */
export function commandIndex(commands = COMMANDS) {
  const index = new Map();
  for (const command of commands) {
    index.set(command.words.join(' '), command);
    for (const alias of command.aliases ?? []) index.set(alias.join(' '), command);
  }
  return index;
}

/** Groups are the first word of any multi-word command: `posts`, `content`, `automations`, … */
export function commandGroups(commands = COMMANDS) {
  const groups = new Map();
  for (const command of commands) {
    if (command.words.length < 2) continue;
    const [group] = command.words;
    if (!groups.has(group)) groups.set(group, []);
    groups.get(group).push(command);
  }
  return groups;
}

const RESOURCE_BY_ID = new Map(RESOURCES.map((r) => [r.id, r]));

/** Group blurbs come from the registry's resource list, so a group is described once. */
export const GROUP_BLURBS = Object.freeze({
  workspaces: RESOURCE_BY_ID.get('workspaces').blurb,
  accounts: RESOURCE_BY_ID.get('accounts').blurb,
  generations: RESOURCE_BY_ID.get('generations').blurb,
  posts: RESOURCE_BY_ID.get('posts').blurb,
  automations: RESOURCE_BY_ID.get('automations').blurb,
  influencers: RESOURCE_BY_ID.get('influencers').blurb,
  assets: RESOURCE_BY_ID.get('assets').blurb,
  content: `${RESOURCE_BY_ID.get('content').blurb} ${RESOURCE_BY_ID.get('studio').blurb}`,
  analytics: RESOURCE_BY_ID.get('analytics').blurb,
  webhooks: RESOURCE_BY_ID.get('webhooks').blurb,
  brand: RESOURCE_BY_ID.get('brand').blurb,
  elements: RESOURCE_BY_ID.get('elements').blurb,
  videos: 'One rendered influencer video, and the endpoint to poll it on.',
});

export const commandName = (command) => command.words.join(' ');

export const endpointFor = (command) => (command.endpoint ? endpointById(command.endpoint) : null);

export function summaryFor(command) {
  if (command.summary) return command.summary;
  const endpoint = endpointFor(command);
  return endpoint ? endpoint.summary : '';
}

export function descriptionFor(command) {
  if (command.description) return command.description;
  const endpoint = endpointFor(command);
  return endpoint ? endpoint.description : '';
}

/**
 * Every option a command accepts: the endpoint's own parameters, the command's extras, the wait
 * flags where waiting is possible, the idempotency override where the header is honoured, and
 * the globals. Help and dispatch both call this, which is why they cannot disagree.
 */
export function optionsFor(command) {
  const endpoint = endpointFor(command);
  const fromEndpoint = endpoint ? optionsForEndpoint(endpoint, command.optionOverrides ?? {}) : [];
  const wait = command.wait ? WAIT_OPTIONS : [];
  const idempotency = endpoint?.idempotent ? [IDEMPOTENCY_OPTION] : [];
  return [...fromEndpoint, ...(command.extraOptions ?? []), ...wait, ...idempotency, ...GLOBAL_OPTIONS];
}

/** Path parameters are positional: `looptake posts get 973821cf-5cc7-44f7-8795-e68da31c59ef`. */
export function positionalNames(command) {
  const endpoint = endpointFor(command);
  return (endpoint?.pathParams ?? []).map((p) => p.name);
}

/** Every endpoint id the table reaches. The test asserts this covers the whole registry. */
export function coveredEndpointIds(commands = COMMANDS) {
  return new Set(commands.map((c) => c.endpoint).filter(Boolean));
}

export const UNCOVERED_ENDPOINTS = ENDPOINTS.filter((e) => !coveredEndpointIds().has(e.id)).map((e) => e.id);
