// @ts-check
/**
 * Post-build check: the influencer screens send `subject` and can withdraw consent.
 *
 * `POST /influencers` reads a missing `subject` as `real_person` and then requires a consent
 * block, so the create call must name it. The check finds the create call first (and fails if it
 * cannot), then inspects its body. It also asserts an app screen calls the consent withdrawal
 * endpoint.
 *
 *   node scripts/check-consent.mjs
 */
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..');

const SCREEN = 'src/components/app/Influencers.tsx';

const problems = [];

const source = await readFile(join(root, SCREEN), 'utf8').catch(() => null);
if (source === null) {
  problems.push(
    `${SCREEN} is missing. This check is about what that screen sends; if it moved, move this ` +
      `with it rather than deleting the question.`,
  );
} else {
  // The create call, matched on the exact collection path. `/influencers/${id}/…` must not match:
  // those are reads and renders, and one of them passing would make this check vacuous.
  const create = /apiRequest<[^>]*>\(\s*'POST',\s*`\$\{API_V1\}\/influencers`/.exec(source);
  if (!create) {
    problems.push(
      `${SCREEN} no longer contains a POST to \`\${API_V1}/influencers\`. Either influencer ` +
        `creation moved to another file — in which case point SCREEN at it — or it was removed. ` +
        `A silent pass here is how the original defect survived.`,
    );
  } else {
    // The body literal built immediately before that call. Bounded to the enclosing function by
    // searching backwards from the call for the nearest `const body`, which is the shape every
    // create path in this app uses.
    const before = source.slice(0, create.index);
    const bodyAt = before.lastIndexOf('const body');
    const body = bodyAt === -1 ? '' : before.slice(bodyAt);
    if (!/\bsubject\b/.test(body)) {
      problems.push(
        `${SCREEN} builds the POST /influencers body without naming \`subject\`.\n` +
          `  \`subject\` is optional in the schema and decisive in effect: absence is read as ` +
          `\`real_person\`, which demands a consent block, so this body is refused with 400 ` +
          `before anything is charged. The screen fails 100% of the time and blames the fields ` +
          `above it.`,
      );
    }
  }

  // The withdrawal. `POST /influencers/{id}/consent` needs no artefact and no upload, so unlike
  // the attestation half there is nothing stopping this app from offering it.
  if (!/\$\{API_V1\}\/influencers\/\$\{encodeURIComponent\([^)]*\)\}\/consent`/.test(source)) {
    problems.push(
      `${SCREEN} has no caller for POST /influencers/{id}/consent.\n` +
        `  Withdrawing consent for a likeness is the one direction routes/v1/consent.rs says ` +
        `must stay the easiest to take, and it requires no upload — so there is no reason for ` +
        `this app not to offer it.`,
    );
  }
}

if (problems.length > 0) {
  console.error('consent surface:\n');
  for (const problem of problems) console.error(`  ${problem}\n`);
  process.exit(1);
}

console.log('consent surface: the create screen states its subject, and consent can be withdrawn');
