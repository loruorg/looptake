Looptake makes AI videos: one clip, or a whole production with a script, a cast, a storyboard, shots, sound, an edit and a render. You can use it with this CLI, with an MCP server or with a REST API. It runs on Looptake Cloud (https://looptake.com) or on the user's own server.

## What only a person does

- Confirms the email address of an account on Looptake Cloud, with the link that Looptake sends. Before that, the key works but no job that takes credits starts.
- Chooses a paid plan and pays for it. The Free plan has API keys and needs no card.
- Connects ViceVox, which does the posting, on the Accounts page.
- Agrees to each publish, and to the credits of a large job.

## Set up

### With no account yet

You can make the account and its key without a browser. Ask the user which email address to use, and tell them that an account accepts the terms at https://looptake.com/terms.

```sh
npx looptake signup --email you@example.com
npx looptake check
```

`signup` stores the key on this machine, and writes the password for the web app to a file. Tell the user where that file is, and ask them to open the link in the email from Looptake. `check` says if the address is confirmed.

### With an account

The user makes a key in Settings > Developers (https://looptake.com/app/settings/developers). It is shown once. To make and download videos it needs the scopes `generations:read`, `generations:write` and `content:write`. To post it also needs `accounts:read`, `posts:read` and `posts:write`. Put it in the environment, then check what is missing:

```sh
export LOOPTAKE_API_KEY=lt_live_...
npx looptake check
```

`check` names each thing that is missing and the command or page that fixes it. `npx looptake login` stores the key on this machine instead. It also reads the key from stdin. Never print a key. A key that starts with `lt_test_` runs everything and never posts, so use one while you build.

### On the user's own server

You can do all of this without a browser. Start the server with Docker, then make the first account and its key:

```sh
mkdir looptake && cd looptake
curl -O https://raw.githubusercontent.com/looptake/looptake/main/docker-compose.yml
docker compose up -d
export LOOPTAKE_API_BASE=http://localhost:8080/api/v1
npx looptake signup --email you@example.com
npx looptake check
```

Use the user's email address. `signup` stores the key, and writes the password for the web app to a file. Tell the user where that file is. A new server has no model yet: `check` says so. The user gives you a provider key, or runs local models. `npx looptake providers add --help` has the fields, and https://looptake.com/developers/docs/providers.md has the providers. Cloud models read pictures and clips by URL, so they also need a bucket that the internet can reach, in place of the MinIO of the compose file: https://looptake.com/developers/docs/self-host.md. `check` cannot see that.

## Make a video from one sentence

```sh
npx looptake create "Three mistakes new runners make, and the fix for each" --wait --json
```

The answer has `data.outputs[].contentId`. Download the file with it:

```sh
npx looptake content download CONTENT_ID --wait --json
```

## Make one clip or picture

Find a model, read the credits of the job, then run it:

```sh
npx looptake models list --kind video --available --json
npx looptake models quote --model MODEL_ID --seconds 5 --json
npx looptake lab run --kind video --models MODEL_ID --seconds 5 --aspect-ratio 9:16 --prompt "A raccoon wipes the steam wand of a café and sighs at the camera" --wait --json
```

The files are in `data.items[].outputs`. `npx looptake lab get RUN_ID --wait --json` goes on with a run that you started before.

## Make a video with many shots

A production goes through ten stages and stops where a person must approve. Most templates stop after the script and after the storyboard.

```sh
npx looptake productions templates --json
npx looptake productions create --title "The note in the dryer" --template micro-drama --idea "A nurse finds a note in a dryer at 3 a.m." --seconds 60 --wait --json
npx looptake productions get PRODUCTION_ID --json
npx looptake productions approve PRODUCTION_ID script --json
npx looptake productions export PRODUCTION_ID --json
```

`--wait` ends when the status is no longer `running`. Any template takes 5 to 600 seconds. The templates, with their usual lengths, are in https://looptake.com/developers/docs/productions.md. When the status is `approval`, show the stage to the user and approve it, or run it again with their notes: `npx looptake productions run PRODUCTION_ID script --notes "Make the owner kinder"`. `export` gives the MP4 and the captions after the render stage.

## Post it

```sh
npx looptake accounts list --json
npx looptake posts create --content-id CONTENT_ID --vicevox ACCOUNT_ID --schedule draft --json
npx looptake posts publish POST_ID --json
```

A draft stays in Looptake until `posts publish`. Run that only after the user agrees to this post, because a published post cannot be taken back.

## Rules for scripts

- `--json` prints only the API answer on stdout: `{"success":true,"data":...}` or `{"success":false,"error":{"type","message"}}`. Everything else goes to stderr.
- `--wait` polls until a job ends. Exit code 9 means that the wait ended and the job still runs: read it again, do not start it again.
- `--dry-run` prints the request and sends nothing.
- No command asks a question when `--key` or `LOOPTAKE_API_KEY` is set.
- Exit codes: 0 success, 2 wrong command or input, 3 key or scope, 4 not found, 5 wrong state, 6 out of credits, 7 monthly limit, 8 rate limit, 9 still running, 1 everything else.
- Every job shows its credits in `models quote` before it runs. A failed job costs nothing.
- `npx looptake --help` lists the commands. `npx looptake COMMAND --help` has the flags of one, its scope and its rate limit.

## MCP

The hosted server needs no key. The user signs in with a browser:

```sh
claude mcp add --transport http looptake https://looptake.com/mcp
```

For another client, add `https://looptake.com/mcp` as a Streamable HTTP server. The local server runs over stdio with a key: `npx -y @looptake/mcp`. Tools that publish, spend or delete need `confirm: true`. Set it after the user agrees to that call.

## Read more

- Pages as Markdown: add `.md` to the address of any page. The index is https://looptake.com/llms.txt.
- API reference: https://looptake.com/developers/reference.md, or OpenAPI at https://looptake.com/openapi/v1.json.
- Plans and credits: https://looptake.com/pricing.md
- Your own server: https://looptake.com/developers/docs/self-host.md

`npx looptake init` adds a short skill to `.claude/skills` and `.agents/skills`, so the next agent in this project finds this guide.
