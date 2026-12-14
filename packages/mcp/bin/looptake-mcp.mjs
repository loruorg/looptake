#!/usr/bin/env node
/**
 * The executable for `npx @looptake/mcp`; the logic is in `src/server.mjs`. Prints nothing:
 * stdout is the JSON-RPC channel.
 */
import { main } from '../src/server.mjs';

main();
