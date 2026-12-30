# Contributing

Bug reports, fixes and features are welcome. For a large change, open an issue first so we can
agree on the approach. Report a vulnerability as [SECURITY.md](SECURITY.md) says, not in an issue.

## Contributor License Agreement

Before we can merge your first pull request, you must accept the
[Contributor License Agreement](CONTRIBUTOR_LICENSE_AGREEMENT.md). Check its box in the pull
request template. You keep the copyright of your work. The agreement lets the project release it
under AGPL-3.0, under MIT for the client packages, and under commercial terms. A company that lets
its employees contribute accepts Part B of the agreement.

## Build and run

Needs Rust 1.100+, Node 22.23.4+, PostgreSQL and an S3-compatible bucket (the compose file's MinIO
works). `ffmpeg` is optional. Start the server (`cargo run -p looptake-server -- serve`) and the web
app as [Development](README.md#development) in the README says.

## Checks

Run all checks before you open a pull request:

```sh
scripts/verify.sh          # all gates
scripts/verify.sh --fast   # skips cargo test and the web build
```

The Postgres tests run only when `LOOPTAKE_TEST_DATABASE_URL` is a superuser URL to a database
they may own. The tests migrate it and make their own application role. The `ffmpeg` tests skip
when `ffmpeg` and `ffprobe` are not on the path.

## API registry

`apps/web/src/data/api-spec.ts` is the source of the API reference, the OpenAPI document,
`llms.txt`, the CLI commands, the MCP tools, the SDK and the skill reference. Add or change an
endpoint there, then regenerate the committed copies:

```sh
node packages/cli/scripts/generate-api-spec.mjs
node packages/mcp/scripts/generate-registry.mjs
node packages/sdk/scripts/generate.mjs
node packages/skill/scripts/build-reference.mjs
```

Other generated files:

- `node scripts/check-plans.mjs --write` after a change to `crates/core/src/plan.rs`.
- `node scripts/sync-templates.mjs` after a change to `crates/core/src/production/templates.json`.
- `node scripts/sync-key-facts.mjs` after a change to `apps/web/src/data/keyFacts.ts` or a plan price.
- `node packages/cli/scripts/copy-instructions.mjs` after a change to the guide for coding agents,
  `apps/web/src/content/agents/instructions.md`.
- `node scripts/sync-lab-library.mjs` after a change to `apps/web/src/data/director.ts` or
  `recipes.ts`.
- `node scripts/sync-catalog.mjs` to refresh the model catalog.
- `npm run fonts` in `apps/web` (needs uv) after a web font update or a new OpenType feature in
  the site CSS. After new copy, `npm run build && npm run fonts:check` names the characters that a
  source font has and the shipped fonts lack.
- `npm run cast` in `apps/web` (needs uv) after a change to the art of the characters. The script
  names the folders that it reads. Then check the points in `src/lib/cast/rigs.ts`.
- To see a story with no footage in the episode section, run the web app and open
  `/preview/drop-it` or `/preview/one-more-try`. `apps/web/src/data/episodes.ts` picks the live one.

## Environment variables

Add a variable only for a secret or a value that changes between deployments. Put each new one in
`.env.example` with a short note. `node scripts/check-env-docs.mjs` checks the list. Settings that
an admin changes go in the database and the app.

## Commits and pull requests

- One commit message line: `<type>: <summary>`, for example `fix: retry failed renders`. Types:
  feat, fix, refactor, perf, test, docs, chore, ci, build, style, revert.
- Keep a pull request to one change. Describe it in one or two sentences.
- Write UI text and docs in short, plain English.

## Licence

The server and the web app are licensed under the GNU Affero General Public License v3.0 only
([LICENSE](LICENSE)). The client packages `packages/sdk`, `packages/cli`, `packages/mcp` and
`packages/skill` are licensed under MIT (the `LICENSE` file in each).
