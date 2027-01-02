<div align="center">
  <img src="apps/web/public/favicon.svg" alt="Looptake logo" width="88">
  <h1>Looptake</h1>
  <h3>Open-source AI video studio with every Higgsfield feature</h3>
  <p>
    Make clips, ads, music videos and whole series with the same cast in every shot.<br>
    Run it on your own server with Docker, or use Looptake Cloud.
  </p>
  <p>
    <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
    <a href="https://hub.docker.com/r/looptake/looptake"><img alt="Docker pulls" src="https://img.shields.io/docker/pulls/looptake/looptake"></a>
    <a href="https://hub.docker.com/r/looptake/looptake/tags"><img alt="Docker version" src="https://img.shields.io/docker/v/looptake/looptake?sort=semver&label=version"></a>
    <a href="https://github.com/looptake/looptake/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/looptake/looptake?label=stars"></a>
    <a href="https://glama.ai/mcp/connectors/com.looptake/looptake"><img alt="Looptake on Glama" src="https://img.shields.io/badge/MCP-Glama-black"></a>
  </p>
  <p>
    <a href="#quick-start">Quick start</a> ·
    <a href="#self-host-or-cloud">Self-host or Cloud</a> ·
    <a href="#features">Features</a> ·
    <a href="#connect-an-agent-mcp">MCP</a> ·
    <a href="https://looptake.com/developers">Docs</a> ·
    <a href="https://looptake.com">Website</a>
  </p>
</div>

<p align="center">
  <img src="assets/readme/reel.webp" alt="Fifteen vertical clips in three sets: an anime girl with a stolen chicken jumps into a police car, a giant one eats a cargo ship, an old lady flees on a scooter, a dinosaur skeleton chases its rib through a museum, a horse rings a doorbell, and more." width="100%">
</p>
<p align="center"><sub>Every clip is made with AI. The anime girls are fan characters, not affiliated with the model makers.</sub></p>

A video with more than one shot needs a script, the same faces in every shot, sound, a cut and a
place to post it. Looptake does each step in one app, with every top model.

## Key facts

<!-- key-facts: node scripts/sync-key-facts.mjs writes this part -->
- What it is: An open-source AI video studio with every Higgsfield feature. It makes clips, ads, music videos and whole series with the same cast in every shot.
- Self-host: Free under AGPL-3.0 with Docker, your own provider keys or local models. There are no limits. See [the self-host guide](https://looptake.com/developers/docs/self-host).
- Looptake Cloud: The hosted version. The Free plan has 50 credits a month and a watermark, and needs no card. Paid plans cost from $9 a month, or $8 a month billed yearly. See [pricing](https://looptake.com/pricing).
- How to start: Run three commands on a server with Docker, or [sign up](https://looptake.com/app/sign-up) for the Free plan. An agent connects to https://looptake.com/mcp with your sign-in, or uses the CLI: npx looptake instructions.
- What is different: One production takes an idea to a finished video: script, cast, storyboard, shots, sound, edit and render. Each job shows its credits before it runs, and a failed job costs nothing.
<!-- /key-facts -->

## Quick start

```sh
mkdir looptake && cd looptake
curl -O https://raw.githubusercontent.com/looptake/looptake/main/docker-compose.yml
docker compose up -d
```

Open http://localhost:8080 and sign up. The first account becomes the admin, and sign-up closes
after it. The admin can open it again in Settings > Sign-up. Then add your model keys, or a local
model server, in Settings > Providers.

You need Docker with Compose v2, 2 CPU cores and 4 GB of RAM. The image
[`looptake/looptake`](https://hub.docker.com/r/looptake/looptake) is for linux/amd64 and
linux/arm64. Each release has the tags `0.3.1` and `0.3`, and `latest` follows `main`.

> [!IMPORTANT]
> Looptake keeps media in S3-compatible storage. The compose file bundles MinIO, which works with
> local models on the same machine. Cloud models read their inputs by URL, so they need a bucket
> that the internet can reach: Cloudflare R2, Backblaze B2 or AWS S3. A server that people open
> from other computers needs one too. Put its values in `.env`, as
> [Storage](https://looptake.com/developers/docs/self-host#storage) says.

The [self-host guide](https://looptake.com/developers/docs/self-host) has the full setup: your
own Postgres, email, a reverse proxy and more workers.

## Self-host or Cloud

Both run the same code. A self-hosted server has billing off.

| | Self-host | Looptake Cloud |
|---|---|---|
| Price | Free, under AGPL-3.0 | Free plan. Paid plans from $8/month, billed yearly. See [pricing](https://looptake.com/pricing). |
| Setup | The three commands above | None |
| Models | Any provider with your own keys, at the provider's price. Local models (Ollama, Kokoro, ComfyUI) at no cost per job. | Included in the plan, with no keys. Paid plans can add their own keys too. |
| Limits | None. Unlimited seats and use. | Monthly credits per plan. Every job takes credits from one table, also through the API and MCP. |
| Your data | The database, media and keys stay on your server and in your bucket. Each provider gets only the inputs of its own jobs. | Hosted by Looptake |
| Updates and backups | You run them, as [Upgrade and back up](#upgrade-and-back-up) says | Managed |

A Looptake Cloud key joins the two. Add it to your server in Settings > Providers, and your server
runs generations on your Cloud plan, with no other model keys.

## What you can make

<table>
  <tr>
    <td align="center" width="33%">
      <a href="https://looptake.com/use-cases/ai-micro-drama"><img src="assets/readme/micro-drama.jpg" width="180" alt="A frame from Drop it: anime thieves in an elevator, a dinosaur skull at the door"></a><br>
      <a href="https://looptake.com/use-cases/ai-micro-drama">Micro-dramas</a><br>
      <sub>Drop it: 6 scenes, 5 characters, 1 dinosaur</sub>
    </td>
    <td align="center" width="33%">
      <a href="https://looptake.com/use-cases/anime-character-in-real-life"><img src="assets/readme/fan-characters.jpg" width="180" alt="An anime cat girl sees herself in a toaster, a red dot on her forehead"></a><br>
      <a href="https://looptake.com/use-cases/anime-character-in-real-life">Characters in real life</a><br>
      <sub>Fan characters, not affiliated</sub>
    </td>
    <td align="center" width="33%">
      <a href="https://looptake.com/use-cases/ai-ugc-ads"><img src="assets/readme/ugc-ad.jpg" width="180" alt="A man with a taco breathes fire at a house plant"></a><br>
      <a href="https://looptake.com/use-cases/ai-ugc-ads">UGC ads</a><br>
      <sub>A creator ad for an invented hot sauce</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="33%">
      <a href="https://looptake.com/use-cases/ai-product-video"><img src="assets/readme/product-video.jpg" width="180" alt="Lightning strikes a purple drink can"></a><br>
      <a href="https://looptake.com/use-cases/ai-product-video">Product videos</a><br>
      <sub>One can, one bolt of lightning</sub>
    </td>
    <td align="center" width="33%">
      <a href="https://looptake.com/use-cases/ai-music-video"><img src="assets/readme/music-video.jpg" width="180" alt="An anime girl plays a church organ at a funeral"></a><br>
      <a href="https://looptake.com/use-cases/ai-music-video">Music videos</a><br>
      <sub>An organ solo at a funeral</sub>
    </td>
    <td align="center" width="33%">
      <a href="https://looptake.com/use-cases/explainer-videos"><img src="assets/readme/explainer.jpg" width="180" alt="A phone in the snow with the caption Broken"></a><br>
      <a href="https://looptake.com/use-cases/explainer-videos">Explainers</a><br>
      <sub>Why your phone dies in the cold</sub>
    </td>
  </tr>
</table>

Every person and brand in these clips is AI-made. The drink and the sauce do not exist.

## Features

### Productions

A production is one video with many shots. It goes from an idea to a posted render.

- Ten stages: brief, script, cast, storyboard, shots, sound, edit, render, review and publish. Each
  stage runs on by itself or waits for your approval.
- 10 templates: series episode, micro-drama, character skit, UGC ad, product film, music video,
  explainer, trailer, faceless story and documentary montage.
- The Director agent writes the script and the storyboard. Each shot gets a first frame, then a
  video take on the image and video models you choose.
- A series has a bible with the premise, the tone, the recurring cast and notes. Each episode is
  written from it.
- The timeline editor has trims, speed, transitions, title cards, captions from the voice, music
  that ducks under the voice, and sound effects.
- The review stage checks the render for loudness, peaks, black or frozen frames and silence, and
  a vision model looks at sampled frames. A failed check comes with a list of fixes.

### The rest of the studio

| Area | What you get |
|---|---|
| Create | Every top image, video, voice and music model on one screen. Compare up to 6 models on one prompt, with each price before you run. The Director sets the shot from 57 camera moves, 10 lenses, 12 camera bodies, 12 eras, 12 lights and 44 colour grades. |
| Apps | 49 one-click apps and 46 effects. An app runs up to 8 steps, for example to put a character into your own phone footage. |
| Edit | Lip-sync, lip re-sync, dubbing to another language, upscale, word-timed captions, face swap, remix (a new subject in the same shot), relight, expand and background removal. Clip tools: trim, reframe, speed, colour look, join, and extract or mute the sound. |
| Publish | Posting goes through ViceVox: connect it with OAuth, then use the calendar, approvals, automations and analytics. Posting needs a ViceVox subscription. |
| Teams | Workspaces, brand kits, white label, two-factor sign-in, and the roles owner, admin, editor, client, reviewer and contributor. |

## Providers

An admin adds providers in Settings > Providers. Looptake stores each key encrypted with the
server's app key.

| Provider | Runs |
|---|---|
| OpenRouter | Chat, image, video, speech, transcription and music, with one key |
| fal | Video, image and audio models |
| Replicate | Models on Replicate |
| Google Gemini API | Images, Veo video, Lyria music and speech |
| BytePlus ModelArk | Seedance video and Seedream images |
| ElevenLabs | Speech with word timings, sound effects, music, voice clones and transcription |
| Anthropic | Chat |
| OpenAI-compatible | OpenAI, xAI, Ollama, vLLM, LM Studio or a local speech server such as Kokoro: chat, speech, transcription and images |
| ComfyUI | Your workflow templates, usually on your own GPU. Templates for FLUX images, upscale and Wan 2.2 video come with it. |
| Looptake Cloud | The models of your Cloud plan |

- Each team can add its own keys. They run before the server's keys.
- An admin sets the order of providers for each model, or turns a model off. When a provider fails
  in a way that another one can fix, the job moves to the next one.
- With no paid key, Ollama, Kokoro and ComfyUI on your own hardware make a whole video.

See [Providers](https://looptake.com/developers/docs/providers) for each setting.

## Connect an agent (MCP)

<img src="assets/logo-400.png" alt="Looptake" width="100" align="right">

Looptake has a hosted MCP server at `https://looptake.com/mcp` (Streamable HTTP). Your client opens
Looptake in the browser, you sign in and approve it. You need no API key.

**Claude Code**, with the skill:

```sh
/plugin install looptake --marketplace looptake/looptake
```

Or the server only:

```sh
claude mcp add --transport http looptake https://looptake.com/mcp
```

**Gemini CLI**

```sh
gemini extensions install https://github.com/looptake/looptake
```

**Codex**

```sh
codex mcp add looptake --url https://looptake.com/mcp
codex mcp login looptake
```

**Kiro**

[Add to Kiro](https://kiro.dev/launch/mcp/add?name=looptake&config=%7B%22url%22%3A%22https%3A%2F%2Flooptake.com%2Fmcp%22%7D)

**Cursor and other clients**

```json
{ "mcpServers": { "looptake": { "url": "https://looptake.com/mcp" } } }
```

**An agent in a terminal**, with an [API key](https://looptake.com/developers/docs/authentication):

```sh
npx looptake instructions   # the guide for coding agents
npx looptake check          # what the setup still needs
npx looptake init           # adds a short skill to this project
```

With no account yet, `npx looptake signup --email you@example.com` makes one on Looptake Cloud, with a key and
no browser. Open the link in the email to use the free credits. Add `--base http://localhost:8080/api/v1` for the
first account of your own server.

**Local, over stdio**, with an [API key](https://looptake.com/developers/docs/authentication):

```json
{
  "mcpServers": {
    "looptake": {
      "command": "npx",
      "args": ["-y", "@looptake/mcp"],
      "env": { "LOOPTAKE_API_KEY": "lt_live_..." }
    }
  }
}
```

On your own server, use `https://studio.example.com/mcp`, or set `LOOPTAKE_API_BASE` for the local
one. Then ask: "Make a 30-second micro-drama about a lost umbrella. Stop at the storyboard."

The [MCP docs](https://looptake.com/developers/docs/mcp) list each tool and scope. Looptake is also
in the [MCP Registry](https://registry.modelcontextprotocol.io/v0/servers?search=com.looptake/looptake).

### Looptake on Glama

[Glama](https://glama.ai/mcp/servers/looptake/looptake) lists this server with its tools and quality
score. You can test it there in the [MCP Inspector](https://glama.ai/mcp/inspector) before you
install it. The hosted server has [its own page](https://glama.ai/mcp/connectors/com.looptake/looptake).

## For developers

| Tool | Use |
|---|---|
| [REST API v1](https://looptake.com/developers/reference) | Scoped keys, idempotent writes and an [OpenAPI document](https://looptake.com/openapi/v1.json) |
| [MCP server](https://looptake.com/developers/docs/mcp) | Hosted at `/mcp` on each server (OAuth or an API key), or local over stdio with `npx -y @looptake/mcp` |
| [CLI](https://looptake.com/developers/docs/cli) | `npx looptake` |
| [TypeScript SDK](https://looptake.com/developers/docs/sdk) | `@looptake/sdk` |
| [Claude skill](packages/skill) | Teaches a Claude agent to use the API |
| [Webhooks](https://looptake.com/developers/docs/webhooks) | Signed with HMAC-SHA-256 in the `Looptake-Signature` header |

One registry, [`apps/web/src/data/api-spec.ts`](apps/web/src/data/api-spec.ts), makes the API
reference, the OpenAPI document, `llms.txt`, the CLI commands, the MCP tools, the SDK and the skill
reference. The SDK, the CLI, the MCP server and the skill are MIT, so you can put them in your own
apps.

To use the CLI or the local MCP server with your own server, set its address:

```sh
export LOOPTAKE_API_BASE=https://studio.example.com/api/v1
export LOOPTAKE_API_KEY=lt_live_...
npx looptake --help
```

## Configuration

A self-hosted server reads a `.env` file next to `docker-compose.yml`. Each variable is optional.

| Variable | Default | Sets |
|---|---|---|
| `LOOPTAKE_PUBLIC_URL` | `http://localhost:8080` | The address that people open. Links in mail and share pages use it. |
| `POSTGRES_PASSWORD` | `looptake` | The Postgres password. Change it before the first start. |
| `LOOPTAKE_VERSION` | `latest` | The image tag. In production, pin a release such as `0.3.1`, or `0.3` for its fixes. |
| `LOOPTAKE_ADMIN_EMAILS` | Not set | Emails that become admins at sign-in |
| `LOOPTAKE_S3_ENDPOINT`, `_REGION`, `_BUCKET`, `_KEY_ID`, `_SECRET` | The bundled MinIO | Your own bucket |
| `LOOPTAKE_SMTP_URL`, `LOOPTAKE_SMTP_FROM` | Not set | Mail for verification, password reset and invites |
| `LOOPTAKE_APP_KEY_V1` | Made on the first start | The key that encrypts provider keys, 2FA secrets and webhook secrets |

You set everything else in the app: providers, ViceVox, teams, brand kits and sign-up. The
[configuration reference](https://looptake.com/developers/docs/self-host#configuration) lists each
variable. For development, [`.env.example`](.env.example) lists them all with a note.

## Upgrade and back up

Back up three things:

```sh
# The database
docker compose exec -T db pg_dump -U looptake -Fc looptake > looptake.dump
# The app key. Without it, the stored provider keys cannot be read.
docker compose cp looptake:/var/lib/looptake/app-key ./app-key
# The bucket, with rclone, aws s3 sync or mc mirror
rclone sync my-bucket:looptake ./looptake-bucket
```

If you set `LOOPTAKE_APP_KEY_V1` in `.env`, back up `.env` instead of the app key file. Keep the
key and the database dump in different places. For the bundled MinIO, back up the
`looptake_minio` volume. The [Backups](https://looptake.com/developers/docs/self-host#backups)
guide shows how to restore.

To upgrade, back up the database first. Then pull the new image and start it. The migrations run
on start.

```sh
docker compose pull
docker compose up -d
```

An older image cannot run on a migrated database. To go back, restore the dump.

## Development

You need Rust 1.100+, Node 22.23.4+, PostgreSQL and an S3-compatible bucket.
`docker compose up -d minio minio-init` gives a local bucket at http://minio.localhost:9000.
Without `ffmpeg`, set `LOOPTAKE_ENCODER=null`.

```sh
cp .env.example .env
cargo run -p looptake-server -- serve   # migrations, then the API and the worker
cd apps/web && npm install && npm run dev
```

The database role of the app must not be a superuser, have `BYPASSRLS` or own the tables.
`Db::connect` refuses such a role. The migrations use `LOOPTAKE_MIGRATE_DATABASE_URL`, the owner.

Run the checks before a pull request:

```sh
scripts/verify.sh          # every gate: fmt, clippy, generated files, all tests, web build
scripts/verify.sh --fast   # skips cargo test and the web build
```

After a change to the API registry, make the committed copies again:

```sh
node packages/cli/scripts/generate-api-spec.mjs
node packages/mcp/scripts/generate-registry.mjs
node packages/sdk/scripts/generate.mjs
node packages/skill/scripts/build-reference.mjs
```

[CONTRIBUTING.md](CONTRIBUTING.md) lists the other generated files.

## Project layout

```
apps/server       looptake-server: serve (all in one process), api, worker, migrate
apps/api          REST v1, the session API, MCP, OAuth and the web app (axum)
apps/worker       Queue consumers: model calls, renders, posts, analytics, automations
apps/web          Astro and React: the site and the app
apps/cli          Native CLI (looptake)
crates/core       Domain types, plans, productions, prices, state machines. No I/O.
crates/db         Postgres (sqlx) with row-level security, and the migrations
crates/storage    S3-compatible storage
crates/providers  Model providers, routing, ViceVox, Stripe and webhooks
crates/render     Decks and production timelines to video (ffmpeg)
crates/agent      The Director, scripts and brand analysis
packages/sdk      TypeScript SDK (MIT)
packages/cli      npm CLI, no runtime dependencies (MIT)
packages/mcp      MCP server over stdio (MIT)
packages/skill    Agent skill (MIT)
workers/          Cloudflare Workers for Looptake Cloud: site, media, status
deploy/           Looptake Cloud deploy, see deploy/README.md
tests/e2e         End-to-end tests against Postgres
scripts/          Checks and generators
```

## Support and privacy

For help, write to support@looptake.com or open an [issue](https://github.com/looptake/looptake/issues).
The [privacy policy](https://looptake.com/privacy) says what Looptake Cloud keeps.

## Contributing

- Report bugs and ask for features in [issues](https://github.com/looptake/looptake/issues).
- Read [CONTRIBUTING.md](CONTRIBUTING.md) before you send code. Your first pull request asks you
  to accept the [Contributor License Agreement](CONTRIBUTOR_LICENSE_AGREEMENT.md).
- Follow the [Code of Conduct](CODE_OF_CONDUCT.md).
- Star the repository so more people find it.

## Security

Report a vulnerability privately through GitHub: Security tab, then Report a vulnerability. Do not
open a public issue. [SECURITY.md](SECURITY.md) says what to include.

## Star History

<a href="https://gitdebt.com/looptake/looptake?ref=readme">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.gitdebt.com/api/repos/looptake/looptake/chart.svg?theme=dark&animate=1" />
    <img alt="Cumulative GitHub stars for looptake/looptake over time" src="https://api.gitdebt.com/api/repos/looptake/looptake/chart.svg?theme=light&animate=1" />
  </picture>
</a>

## Contributors

<a href="https://gitdebt.com/looptake/looptake?ref=readme">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.gitdebt.com/api/repos/looptake/looptake/stats/contributors.svg?theme=dark&animate=1" />
    <img alt="Everyone who has landed commits in looptake/looptake, ranked by commit count" src="https://api.gitdebt.com/api/repos/looptake/looptake/stats/contributors.svg?theme=light&animate=1" />
  </picture>
</a>

## License

The server and the app are under the [GNU Affero General Public License v3.0](LICENSE). If you
change the code and let other people use your server, you must offer them your changed source.

The client packages [`packages/sdk`](packages/sdk), [`packages/cli`](packages/cli),
[`packages/mcp`](packages/mcp) and [`packages/skill`](packages/skill) are under the MIT License,
so other apps can include them.
