/**
 * The statements a platform holds the account holder to, as the two composing screens send them.
 *
 * # Why this module is worth executing rather than reading
 *
 * `src/lib/declarations.ts` decides four things nothing else can see:
 *
 *  - **Which questions a selection is asked.** A question drawn for a network that is not
 *    selected, or that takes no answer, is a field the customer fills that goes nowhere. `docs/FAILURE-MODES.md` §1 is a page about that shape and its instances all reached
 *    production.
 *  - **What reaches the wire.** A stated `false` is a statement and an unstated field is an absent
 *    key, and the two are one `!== null` apart. Collapse them and a customer who said nothing is
 *    recorded as having denied.
 *  - **Which answers a form will not submit without.** These forms demand the two synthetic-media
 *    answers that no platform demands, deliberately, and a screen whose submit guard disagreed
 *    with its own error messages would refuse a customer with nothing shown to fix.
 *  - **What the customer is told about WHO is asking.** The audience question is YouTube's and
 *    the AI questions are ours, and a sentence that swapped those attributions would be a false
 *    statement in the one place a person has to act on it.
 *
 * Every one of those is a pure function of a selection and a state, and none of them is visible to
 * any other gate: the build reads `dist/`, which is HTML, and no gate here executes a component.
 *
 * # What these tests do NOT cover
 *
 * That either screen calls any of this. `check-platform-mirror.mjs` phase two anchors the call and
 * the control in `Composer.tsx` and `Automations.tsx`; nothing executes them.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import type { NetworkId } from '../../src/data/platforms';
import {
  NOTHING_STATED,
  aiLabelNetworks,
  applicableFields,
  audienceAnswerDemanded,
  declarationsBody,
  declarationsReplacement,
  demandedFields,
  declarationProblems,
  missingDeclaration,
  missingDisclosure,
  parseDeclarations,
  statedWord,
  syntheticMediaQuestionApplies,
  tiktokDisclosuresApply,
} from '../../src/lib/declarations';
import type { DeclarationState } from '../../src/lib/declarations';
import { assertSentence, keys } from '../helpers';

/** Every field stated, so a test about narrowing is never satisfied by a field nobody set. */
const ALL_STATED: DeclarationState = {
  madeForKids: true,
  brandedContent: true,
  brandOrganic: true,
  aiGenerated: true,
  containsSyntheticMedia: true,
};

const EVERY: readonly NetworkId[] = ['tiktok', 'instagram', 'youtube'];

test('the empty state names every field the state has, all unstated', () => {
  assert.deepEqual(keys(NOTHING_STATED), keys(ALL_STATED));
  // Five, and asserted as a floor so a reader that stopped seeing fields cannot report a clean
  // sweep of nothing.
  assert.ok(keys(NOTHING_STATED).length >= 5, keys(NOTHING_STATED).join(','));
  for (const [field, value] of Object.entries(NOTHING_STATED)) {
    assert.equal(value, null, `${field} starts stated, which answers it for the customer`);
  }
});

test('only YouTube demands an audience answer', () => {
  assert.equal(audienceAnswerDemanded(['instagram', 'tiktok']), false);
  assert.equal(audienceAnswerDemanded(['youtube']), true);
});

test('each question is asked only of the networks that take it', () => {
  // ViceVox passes the AI label to TikTok and Instagram, YouTube's synthetic-media label to
  // YouTube, and the two brand disclosures to TikTok only.
  assert.deepEqual([...aiLabelNetworks(EVERY)], ['tiktok', 'instagram']);
  assert.deepEqual([...aiLabelNetworks(['youtube'])], []);
  assert.equal(tiktokDisclosuresApply(['tiktok']), true);
  assert.equal(tiktokDisclosuresApply(['instagram', 'youtube']), false);
  assert.equal(syntheticMediaQuestionApplies(['youtube']), true);
  assert.equal(syntheticMediaQuestionApplies(['tiktok', 'instagram']), false);
});

test('the demanded answers follow the selection', () => {
  assert.deepEqual([...demandedFields([])], []);
  assert.deepEqual([...demandedFields(['instagram'])], ['aiGenerated']);
  assert.deepEqual([...demandedFields(['tiktok'])], ['aiGenerated']);
  assert.deepEqual([...demandedFields(['youtube'])], ['madeForKids', 'containsSyntheticMedia']);
  assert.deepEqual([...demandedFields(EVERY)], ['madeForKids', 'aiGenerated', 'containsSyntheticMedia']);
  // The two brand toggles are never demanded. Unstated is where TikTok's own composer starts and
  // it is a finished answer there. Compared through a widened list because `DemandedField`
  // deliberately cannot spell them.
  const demanded: readonly string[] = demandedFields(EVERY);
  assert.ok(!demanded.includes('brandedContent'), demanded.join(','));
  assert.ok(!demanded.includes('brandOrganic'), demanded.join(','));
});

test('every demanded answer that is missing produces exactly one refusal a form can show', () => {
  // The property that keeps a form from refusing with nothing to fix: a field added to
  // `demandedFields` and to no message is a question a form enforces and never explains.
  assert.deepEqual(declarationProblems(NOTHING_STATED, []), {});
  assert.deepEqual(declarationProblems(ALL_STATED, EVERY), {});

  const selections: readonly (readonly NetworkId[])[] = [['tiktok'], ['instagram'], ['youtube'], EVERY];
  for (const chosen of selections) {
    for (const field of demandedFields(chosen)) {
      const short = { ...ALL_STATED, [field]: null };
      const problems = declarationProblems(short, chosen);
      // `madeForKids` errors under the key `declarations`, which both screens look up; the other
      // two error under their own names.
      const key = field === 'madeForKids' ? 'declarations' : field;
      assert.deepEqual(
        keys(problems),
        [key],
        `${field} unanswered for ${chosen.join('+')} produced ${JSON.stringify(problems)}`,
      );
      assertSentence(problems[key], `${field} message`);
    }
  }
  // And every one of the three at once, so a map that only ever reported the first is caught.
  assert.deepEqual(keys(declarationProblems(NOTHING_STATED, EVERY)), [
    'aiGenerated',
    'containsSyntheticMedia',
    'declarations',
  ]);
});

test('the AI questions are attributed to Looptake and not to the network', () => {
  // No network demands the label and the API accepts a post without it, so a message saying the
  // network requires this would be false in the one place a customer has to act on it.
  for (const field of ['aiGenerated', 'containsSyntheticMedia'] as const) {
    const message = missingDisclosure(NOTHING_STATED, field, EVERY) ?? '';
    assert.ok(message.includes('our rule rather than theirs'), `${field}: ${JSON.stringify(message)}`);
    assert.ok(
      !/requires|refused|rejected/i.test(message),
      `${field} claims a refusal that does not exist: ${JSON.stringify(message)}`,
    );
  }
  assert.ok(
    (missingDisclosure(NOTHING_STATED, 'aiGenerated', EVERY) ?? '').includes('TikTok and Instagram accept'),
  );
  assert.ok(
    (missingDisclosure(NOTHING_STATED, 'aiGenerated', ['instagram']) ?? '').includes('Instagram accepts'),
  );
  const audience = missingDeclaration(NOTHING_STATED, ['youtube']) ?? '';
  assert.ok(audience.includes('asks this on every upload'), JSON.stringify(audience));
  assert.ok(audience.startsWith('YouTube asks'), JSON.stringify(audience));
  // And no message at all where the question is not asked.
  assert.equal(missingDisclosure(NOTHING_STATED, 'aiGenerated', ['youtube']), null);
  assert.equal(missingDisclosure(NOTHING_STATED, 'containsSyntheticMedia', ['tiktok']), null);
  assert.equal(missingDeclaration(NOTHING_STATED, ['tiktok']), null);
});

test('the body carries only the declarations the selected networks take', () => {
  assert.deepEqual(declarationsBody(ALL_STATED, ['tiktok']), {
    brandedContent: true,
    brandOrganic: true,
    aiGenerated: true,
  });
  assert.deepEqual(declarationsBody(ALL_STATED, ['instagram']), { aiGenerated: true });
  assert.deepEqual(declarationsBody(ALL_STATED, ['youtube']), {
    madeForKids: true,
    containsSyntheticMedia: true,
  });
  // The pair that is easiest to cross and worst to cross: the AI label and YouTube's
  // synthetic-media label are two questions, and neither network is ever sent the other's.
  assert.ok(!('containsSyntheticMedia' in (declarationsBody(ALL_STATED, ['tiktok']) ?? {})));
  assert.ok(!('aiGenerated' in (declarationsBody(ALL_STATED, ['youtube']) ?? {})));
  // A selection with none of the three sends no object at all.
  assert.equal(declarationsBody(ALL_STATED, []), null);
  // Nothing stated is no key, which is what makes this invisible to a body that says nothing.
  assert.equal(declarationsBody(NOTHING_STATED, EVERY), null);
});

test('every key on the body is read from its own field and no other', () => {
  // A fixture whose fields all hold one value cannot see a field read from the wrong place. So:
  // one field `true` at a time against a background of `false`, and the body must carry the
  // `true` under exactly one key.
  const fields = keys(NOTHING_STATED) as readonly (keyof DeclarationState)[];
  const allFalse: DeclarationState = {
    madeForKids: false,
    brandedContent: false,
    brandOrganic: false,
    aiGenerated: false,
    containsSyntheticMedia: false,
  };
  const expectedKey: Record<string, string> = {
    madeForKids: 'madeForKids',
    brandedContent: 'brandedContent',
    brandOrganic: 'brandOrganic',
    aiGenerated: 'aiGenerated',
    containsSyntheticMedia: 'containsSyntheticMedia',
  };
  assert.equal(fields.length, keys(expectedKey).length, 'a field with no row in this table');
  for (const field of fields) {
    const state = { ...allFalse, [field]: true };
    const body = declarationsBody(state, EVERY) ?? {};
    const carrying = Object.entries(body)
      .filter(([, value]) => value === true)
      .map(([key]) => key);
    assert.deepEqual(
      carrying,
      [expectedKey[field]],
      `${field} stated true and the body carried it under ${JSON.stringify(carrying)}`,
    );
  }
  // The same property on the whole-object replacement, which is what a PATCH sends.
  for (const field of fields) {
    const state = { ...allFalse, [field]: true };
    const replacement = declarationsReplacement(state, EVERY);
    const carrying = Object.entries(replacement)
      .filter(([, value]) => value === true)
      .map(([key]) => key);
    assert.deepEqual([...carrying], [expectedKey[field]], `${field} in the replacement`);
  }
});

test('a stated false is sent and an unstated field is left out', () => {
  const denied: DeclarationState = {
    madeForKids: false,
    brandedContent: null,
    brandOrganic: null,
    aiGenerated: false,
    containsSyntheticMedia: false,
  };
  assert.deepEqual(declarationsBody(denied, EVERY), {
    madeForKids: false,
    aiGenerated: false,
    containsSyntheticMedia: false,
  });
  // A customer publishing their own filmed footage says no, and no is a statement.
  const body = declarationsBody(denied, EVERY) ?? {};
  assert.ok('aiGenerated' in body);
  assert.ok(!('brandedContent' in body));
});

test('the replacement names every field so a cleared answer clears', () => {
  // `PATCH /automations/{id}` replaces the object as a whole and an omitted key leaves the stored
  // answer standing, so a sparse body could not take an answer back.
  const replacement = declarationsReplacement(ALL_STATED, EVERY);
  assert.deepEqual(keys(replacement), keys(ALL_STATED));
  assert.deepEqual(replacement, ALL_STATED);
  // Narrowed the same way the body is, and still naming every key, because a field narrowed out
  // has to be CLEARED on the run rather than left standing from a previous save.
  assert.deepEqual(declarationsReplacement(ALL_STATED, ['youtube']), {
    madeForKids: true,
    brandedContent: null,
    brandOrganic: null,
    aiGenerated: null,
    containsSyntheticMedia: true,
  });
  assert.deepEqual(declarationsReplacement(ALL_STATED, []), {
    madeForKids: null,
    brandedContent: null,
    brandOrganic: null,
    aiGenerated: null,
    containsSyntheticMedia: null,
  });
});

test('reading the API object keeps the three states apart', () => {
  assert.deepEqual(
    parseDeclarations({
      madeForKids: false,
      brandedContent: true,
      brandOrganic: null,
      aiGenerated: true,
      containsSyntheticMedia: false,
    }),
    {
      madeForKids: false,
      brandedContent: true,
      brandOrganic: null,
      aiGenerated: true,
      containsSyntheticMedia: false,
    },
  );
  // Anything that is not a boolean is not a statement, whatever it is.
  assert.deepEqual(parseDeclarations({ aiGenerated: 'true', containsSyntheticMedia: 1 }), NOTHING_STATED);
  assert.deepEqual(parseDeclarations(null), NOTHING_STATED);
  assert.deepEqual(parseDeclarations(undefined), NOTHING_STATED);
  // And a round trip through the shape a whole-object PATCH sends.
  assert.deepEqual(parseDeclarations(declarationsReplacement(ALL_STATED, EVERY)), ALL_STATED);
});

test('the three states each read back as their own word', () => {
  assert.equal(statedWord(true), 'Yes');
  assert.equal(statedWord(false), 'No');
  assert.equal(statedWord(null), 'Not stated');
});

test('the questions a selection is asked are exactly the ones its networks take', () => {
  // The post detail shows a RECORD of what has been declared, and a record listing a question this
  // post's networks do not take tells a customer they disclosed something nobody was told.
  // Asserted exactly and in reading order.
  assert.deepEqual(applicableFields(['youtube']), ['madeForKids', 'containsSyntheticMedia']);
  assert.deepEqual(applicableFields(['tiktok']), ['aiGenerated', 'brandedContent', 'brandOrganic']);
  assert.deepEqual(applicableFields(['instagram']), ['aiGenerated']);
  assert.deepEqual(applicableFields([]), []);
  assert.deepEqual(applicableFields(EVERY), [
    'madeForKids',
    'containsSyntheticMedia',
    'aiGenerated',
    'brandedContent',
    'brandOrganic',
  ]);
});

test('what is applicable is what the whole-object replacement carries, and nothing else', () => {
  // A record that showed a question the wire narrows away, or a wire that carried an answer the
  // record hid, is a customer reading one thing and a network being told another.
  const selections: readonly (readonly NetworkId[])[] = [
    [], ['tiktok'], ['instagram'], ['youtube'], ['instagram', 'youtube'], EVERY,
  ];
  for (const chosen of selections) {
    const applicable = applicableFields(chosen);
    const replacement = declarationsReplacement(ALL_STATED, chosen);
    const carried = keys(replacement).filter((key) => replacement[key] !== null);
    assert.deepEqual(
      [...carried].sort(),
      [...applicable].sort(),
      `${JSON.stringify(chosen)} draws ${JSON.stringify(applicable)} and sends ${JSON.stringify(carried)}`,
    );
  }
});
