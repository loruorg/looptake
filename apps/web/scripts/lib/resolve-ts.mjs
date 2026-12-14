/**
 * A loader hook that resolves extensionless relative imports to the `.ts` file on disk, so
 * `src/lib/*.ts` (written for a bundler) runs under `node --test` unchanged.
 *
 * Node's default resolution is tried first and never overridden; only a failed relative specifier
 * gets `.ts` (then `/index.ts`) appended. No path mapping, no `.tsx`, no bare specifiers. Type
 * stripping is Node's own.
 */
import { existsSync } from 'node:fs';
import { registerHooks } from 'node:module';

/** Only these. A bare specifier is a package and is left entirely alone. */
function isRelative(specifier) {
  return specifier.startsWith('./') || specifier.startsWith('../');
}

registerHooks({
  resolve(specifier, context, nextResolve) {
    try {
      return nextResolve(specifier, context);
    } catch (error) {
      if (!isRelative(specifier) || !context.parentURL) throw error;
      for (const candidate of [`${specifier}.ts`, `${specifier}/index.ts`]) {
        const url = new URL(candidate, context.parentURL);
        if (existsSync(url)) return { url: url.href, shortCircuit: true };
      }
      throw error;
    }
  },
});
