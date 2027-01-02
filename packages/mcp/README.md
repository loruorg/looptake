# @looptake/mcp

MCP server for [Looptake](https://looptake.com), the open-source AI video studio. An agent can
write, cast, generate, edit and post videos, on Looptake Cloud or on your own server.

## Hosted

`https://looptake.com/mcp` signs in with OAuth and works on every account. Nothing to install.

```sh
claude mcp add --transport http looptake https://looptake.com/mcp
```

On your own server the address is `https://studio.example.com/mcp`.

## Local, over stdio

Needs Node.js 22.12 or later and an [API key](https://looptake.com/developers/docs/authentication).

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

| Variable | Purpose |
| --- | --- |
| `LOOPTAKE_API_KEY` | Required. An `lt_test_` key never posts to a real account. |
| `LOOPTAKE_API_BASE` | Your own server, for example `https://studio.example.com/api/v1`. |
| `LOOPTAKE_WORKSPACE` | Pins every call to one workspace. |
| `LOOPTAKE_READ_ONLY` | `1` registers the read tools only. |

## What it does

- Makes images, videos, speech and music on any model in the catalog, with the price first.
- Makes videos with more than one shot: script, cast, storyboard, shots, sound, edit and render.
- Schedules posts to TikTok, Instagram, YouTube and other networks through ViceVox, and reads
  their analytics.

A tool that uses the plan, publishes or deletes refuses to run without `confirm: true`.

[Tools and scopes](https://looptake.com/developers/docs/mcp) · [Source](https://github.com/looptake/looptake)
