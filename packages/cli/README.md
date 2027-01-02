# looptake

Command line interface for [Looptake](https://looptake.com), the open-source AI video studio. Each
command is one call to the public API, on Looptake Cloud or on your own server.

```sh
npx looptake login      # asks for an API key and stores it on this machine
npx looptake whoami     # team, credits and scopes
npx looptake generate --count 5 --prompt "September launch"
npx looptake --help     # every command
```

For a coding agent:

```sh
npx looptake instructions   # the guide: setup, one example for each job, MCP
npx looptake check          # what the setup still needs, with the fix for each
npx looptake signup         # an account and its key, with no browser
npx looptake init           # adds a short skill to .claude/skills and .agents/skills
```

Needs Node.js 22 or later and an [API key](https://looptake.com/developers/docs/authentication). Every
plan has keys, also Free. `npx looptake signup --email you@example.com` makes the account and the key,
and you confirm the address with the link in your mail. In CI, set `LOOPTAKE_API_KEY` instead of
`login`. For your own server, set `LOOPTAKE_API_BASE`, for example `https://studio.example.com/api/v1`.

Add `--json` for output that a script can read.

[Commands and exit codes](https://looptake.com/developers/docs/cli) · [Source](https://github.com/looptake/looptake)
