/**
 * The network declarations (audience, brand disclosures, synthetic media) as the composer and
 * the automation planner read and send them. ViceVox passes each one to the networks that take it.
 *
 * Each field is `boolean | null`: `null` is "not stated", never `false`, so the form never answers
 * for the customer (`madeForKids` is COPPA-facing). The audience and synthetic-media answers are
 * demanded here although the API accepts them blank; there is no default, because a post may be
 * the customer's own footage.
 *
 * `chosen` is always the networks of the ViceVox accounts a post targets.
 */
import { PLATFORM_INFO } from '../data/platforms';
import type { NetworkId } from '../data/platforms';

/** One answer: stated either way, or not stated. `null` is not `false`. */
export type Stated = boolean | null;

/** The five fields, as the request body spells them. */
export interface DeclarationState {
  /** YouTube's COPPA-facing audience declaration. Demanded by these forms, never defaulted. */
  readonly madeForKids: Stated;
  /** TikTok: a paid partnership with a third party. Optional; unstated sends nothing. */
  readonly brandedContent: Stated;
  /** TikTok: the creator promoting their own business. Optional; unstated sends nothing. */
  readonly brandOrganic: Stated;
  /** The AI label on TikTok and Instagram. Optional at the API; these forms demand it. */
  readonly aiGenerated: Stated;
  /** YouTube's `status.containsSyntheticMedia`. Optional at the API; these forms demand it. */
  readonly containsSyntheticMedia: Stated;
}

/** Nothing stated. The state every fresh form starts in, and the only honest one. */
export const NOTHING_STATED: DeclarationState = {
  madeForKids: null,
  brandedContent: null,
  brandOrganic: null,
  aiGenerated: null,
  containsSyntheticMedia: null,
};

/** Whether the selection includes YouTube, which asks `madeForKids` on every upload. */
export function audienceAnswerDemanded(chosen: readonly NetworkId[]): boolean {
  return chosen.includes('youtube');
}

/** Whether TikTok's brand disclosures are worth showing: only for a TikTok account. */
export function tiktokDisclosuresApply(chosen: readonly NetworkId[]): boolean {
  return chosen.includes('tiktok');
}

/** The networks in the selection that take the `aiGenerated` label: TikTok and Instagram. */
export function aiLabelNetworks(chosen: readonly NetworkId[]): readonly NetworkId[] {
  return chosen.filter((id) => id === 'tiktok' || id === 'instagram');
}

/** Whether YouTube's synthetic-media question applies to this selection. */
export function syntheticMediaQuestionApplies(chosen: readonly NetworkId[]): boolean {
  return chosen.includes('youtube');
}

/**
 * A declaration these forms will not submit without. A separate union so the `switch` in
 * [`declarationProblems`] stays exhaustive.
 */
export type DemandedField = 'madeForKids' | 'aiGenerated' | 'containsSyntheticMedia';

/**
 * The declaration fields these forms will not submit without, given a selection.
 * May be empty (no TikTok, Instagram or YouTube account).
 */
export function demandedFields(chosen: readonly NetworkId[]): readonly DemandedField[] {
  const demanded: DemandedField[] = [];
  if (audienceAnswerDemanded(chosen)) demanded.push('madeForKids');
  if (aiLabelNetworks(chosen).length > 0) demanded.push('aiGenerated');
  if (syntheticMediaQuestionApplies(chosen)) demanded.push('containsSyntheticMedia');
  return demanded;
}

/**
 * The `declarations` object to send, or `null` when the customer has stated nothing.
 *
 * Unstated fields are left out. Narrowed by `chosen`, so a stale answer for a network no longer
 * selected is not sent.
 */
export function declarationsBody(
  state: DeclarationState,
  chosen: readonly NetworkId[],
): Record<string, boolean> | null {
  const body: Record<string, boolean> = {};
  if (audienceAnswerDemanded(chosen) && state.madeForKids !== null) {
    body.madeForKids = state.madeForKids;
  }
  if (tiktokDisclosuresApply(chosen)) {
    if (state.brandedContent !== null) body.brandedContent = state.brandedContent;
    if (state.brandOrganic !== null) body.brandOrganic = state.brandOrganic;
  }
  if (aiLabelNetworks(chosen).length > 0 && state.aiGenerated !== null) {
    body.aiGenerated = state.aiGenerated;
  }
  if (syntheticMediaQuestionApplies(chosen) && state.containsSyntheticMedia !== null) {
    body.containsSyntheticMedia = state.containsSyntheticMedia;
  }
  return Object.keys(body).length > 0 ? body : null;
}

/** What is missing for the audience declaration, or `null`. */
export function missingDeclaration(
  state: DeclarationState,
  chosen: readonly NetworkId[],
): string | null {
  if (!audienceAnswerDemanded(chosen) || state.madeForKids !== null) return null;
  return `YouTube asks this on every upload and the answer is yours to give. Looptake will not answer it for you, so this form does not send a post to these accounts without it.`;
}

/**
 * What is missing from the two synthetic-media answers, or `null`.
 * Worded as our rule, because neither platform nor the API demands it.
 */
export function missingDisclosure(
  state: DeclarationState,
  field: 'aiGenerated' | 'containsSyntheticMedia',
  chosen: readonly NetworkId[],
): string | null {
  if (!demandedFields(chosen).includes(field)) return null;
  if (state[field] !== null) return null;
  const names = field === 'aiGenerated'
    ? PLATFORM_INFO.filter((info) => aiLabelNetworks(chosen).includes(info.id)).map((info) => info.short)
    : ['YouTube'];
  const accepts = names.length === 1 ? 'accepts' : 'accept';
  return `Looptake will not send this one for you and will not leave it blank either. ${names.join(' and ')} ${accepts} the post without it, so this is our rule rather than theirs: almost everything published from here is generated, and a disclosure nobody is asked for is a disclosure nobody makes.`;
}

/**
 * Every declaration refusal a form has to show, keyed by the field name the form errors on.
 *
 * Loops over [`demandedFields`], so a new demanded answer is enforced on both forms at once.
 * `madeForKids` uses the key `declarations`, which is what the API names in its refusal.
 */
export function declarationProblems(
  state: DeclarationState,
  chosen: readonly NetworkId[],
): Record<string, string> {
  const problems: Record<string, string> = {};
  for (const field of demandedFields(chosen)) {
    switch (field) {
      case 'madeForKids': {
        const message = missingDeclaration(state, chosen);
        if (message) problems.declarations = message;
        break;
      }
      case 'aiGenerated':
      case 'containsSyntheticMedia': {
        const message = missingDisclosure(state, field, chosen);
        if (message) problems[field] = message;
        break;
      }
      default: {
        // `demandedFields` returned a field this function has no sentence for. Unreachable while
        // the two agree, and a compile error the moment they stop: the alternative is a question a
        // form demands and never explains, which is a customer refused with nothing to fix.
        const unreachable: never = field;
        throw new Error(`no refusal message for the demanded declaration ${String(unreachable)}`);
      }
    }
  }
  return problems;
}

/** One of the five, by the name the request body spells it with. */
export type DeclarationField = keyof DeclarationState;

/**
 * The questions this selection can state at all, in drawing order (up to all five).
 *
 * Shared by [`declarationsReplacement`], `DeclarationFields` and the post detail so they agree.
 * Not [`demandedFields`], which lists only what the form refuses without.
 */
export function applicableFields(chosen: readonly NetworkId[]): readonly DeclarationField[] {
  const fields: DeclarationField[] = [];
  if (audienceAnswerDemanded(chosen)) fields.push('madeForKids');
  if (syntheticMediaQuestionApplies(chosen)) fields.push('containsSyntheticMedia');
  if (aiLabelNetworks(chosen).length > 0) fields.push('aiGenerated');
  if (tiktokDisclosuresApply(chosen)) fields.push('brandedContent', 'brandOrganic');
  return fields;
}

/**
 * The whole object, every field present (`null` for unstated), for calls that replace it.
 *
 * `PATCH /automations/{id}` replaces `declarations` wholesale and treats an omitted key as "leave
 * alone", so a cleared answer must be sent as `null`. Narrowed like [`declarationsBody`].
 */
export function declarationsReplacement(
  state: DeclarationState,
  chosen: readonly NetworkId[],
): Record<string, boolean | null> {
  // Through [`applicableFields`] rather than through three predicates read again here, so the
  // object that is SENT and the record a screen SHOWS cannot narrow differently. Each field is
  // still written by name from its own key: a loop that copied `state[field]` would be one
  // rename away from the crossed read `declarations.test.ts` exists to catch.
  const applicable = applicableFields(chosen);
  return {
    madeForKids: applicable.includes('madeForKids') ? state.madeForKids : null,
    brandedContent: applicable.includes('brandedContent') ? state.brandedContent : null,
    brandOrganic: applicable.includes('brandOrganic') ? state.brandOrganic : null,
    aiGenerated: applicable.includes('aiGenerated') ? state.aiGenerated : null,
    containsSyntheticMedia: applicable.includes('containsSyntheticMedia')
      ? state.containsSyntheticMedia
      : null,
  };
}

/** Reads the object `GET /posts/{id}` and `GET /automations/{id}` return. */
export function parseDeclarations(value: unknown): DeclarationState {
  const source = value === null || typeof value !== 'object' ? {} : (value as Record<string, unknown>);
  const read = (key: string): Stated => (typeof source[key] === 'boolean' ? (source[key] as boolean) : null);
  return {
    madeForKids: read('madeForKids'),
    brandedContent: read('brandedContent'),
    brandOrganic: read('brandOrganic'),
    aiGenerated: read('aiGenerated'),
    containsSyntheticMedia: read('containsSyntheticMedia'),
  };
}

/** `Yes`, `No` or the words for not having said. Used in review panels and summaries. */
export function statedWord(value: Stated): string {
  if (value === true) return 'Yes';
  if (value === false) return 'No';
  return 'Not stated';
}
