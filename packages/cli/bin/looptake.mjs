#!/usr/bin/env node
/**
 * The entry point for `looptake`. Sets `process.exitCode` instead of calling
 * `process.exit()`, so piped output drains fully.
 */
import { main } from '../src/run.mjs';

// `looptake --help | head` closes the pipe early. The reader has what it wants, so that is no error.
for (const stream of [process.stdout, process.stderr]) {
  stream.on('error', (error) => {
    if (error.code !== 'EPIPE') throw error;
    process.exit(process.exitCode ?? 0);
  });
}

process.exitCode = await main(process.argv.slice(2));
