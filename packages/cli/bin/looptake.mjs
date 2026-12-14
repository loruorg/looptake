#!/usr/bin/env node
/**
 * The entry point for both `looptake` and `ob`. Sets `process.exitCode` instead of calling
 * `process.exit()`, so piped output drains fully.
 */
import { main } from '../src/run.mjs';

process.exitCode = await main(process.argv.slice(2));
