/**
 * The ViceVox copy override on the browser's side of the wire.
 *
 * Mirrors `looptake_core::CopyOverride`: null inherits the post's words, an empty value is a value.
 * `perPlatform` takes one key, `vicevox`, so one block covers every account a post targets.
 * Kept in pure, tested functions so the browser resolves the rule exactly as the API does.
 * Caption length is `platformFit` in `caption.ts`; this module only picks the string.
 */
export type Visibility = 'public' | 'followers' | 'private' | 'unlisted';

/**
 * The block, exactly as `perPlatform.vicevox` carries it.
 * Absent or `null` inherits the post's; an empty string is a caption of nothing.
 */
export interface PlatformCopy {
  readonly visibility?: Visibility;
  readonly destination?: string;
  readonly caption?: string | null;
  readonly hashtags?: readonly string[] | null;
  readonly title?: string | null;
}

/** The whole set, as `POST /posts` and `PATCH /posts/{id}` take it. */
export interface PerPlatform {
  readonly vicevox?: PlatformCopy;
}

/**
 * The caption the accounts receive, given the post's own.
 *
 * `looptake_core::CopyOverride::caption`. Absent and `null` both inherit; `''` does not.
 */
export function effectiveCaption(copy: PlatformCopy | undefined, postCaption: string): string {
  const own = copy?.caption;
  return own === undefined || own === null ? postCaption : own;
}

/** The hashtags the accounts receive, on the same terms. */
export function effectiveHashtags(
  copy: PlatformCopy | undefined,
  postHashtags: readonly string[],
): readonly string[] {
  const own = copy?.hashtags;
  return own === undefined || own === null ? postHashtags : own;
}

/**
 * The written title, with blank treated as unwritten. Matches
 * `looptake_core::CopyOverride::written_title` (YouTube refuses a title of spaces).
 */
export function writtenTitle(copy: PlatformCopy | undefined): string | null {
  const title = copy?.title;
  if (title === undefined || title === null) return null;
  const trimmed = title.trim();
  return trimmed === '' ? null : trimmed;
}

/**
 * Whether this block says nothing at all, so the accounts publish the post's own words.
 * Not named `isSilent`, which `Declarations::is_silent` already means.
 */
export function inheritsEverything(copy: PlatformCopy | undefined): boolean {
  if (!copy) return true;
  const noCaption = copy.caption === undefined || copy.caption === null;
  const noTags = copy.hashtags === undefined || copy.hashtags === null;
  return noCaption && noTags && writtenTitle(copy) === null && !copy.visibility && !copy.destination;
}

/**
 * What a screen holds while somebody is typing.
 *
 * Fields are `string | null` because the wire is three-valued: `null` inherits, `''` is
 * deliberately empty. Storing `''` for both would clear fields on a round trip and re-open
 * approval. `enabled` means the post has its own words; an enabled draft is prefilled from the
 * post, so it is a complete statement.
 */
export interface CopyDraft {
  readonly visibility?: Visibility;
  readonly destination?: string;
  readonly enabled: boolean;
  readonly caption: string | null;
  readonly hashtags: string | null;
  readonly title: string | null;
}

/** An untouched draft. */
export const EMPTY_DRAFT: CopyDraft = {
  enabled: false,
  caption: null,
  hashtags: null,
  title: null,
};

/**
 * The `perPlatform` object to send, from the draft a screen holds.
 *
 * `normalise` is `normaliseHashtags` from `caption.ts`, injected to keep this module separate.
 * A draft that says nothing returns `undefined`, so the field is left off.
 */
export function perPlatformBody(
  draft: CopyDraft,
  normalise: (raw: string) => readonly string[],
): PerPlatform | undefined {
  if (!draft.enabled && !draft.visibility && !draft.destination?.trim()) return undefined;
  const block: {
    caption?: string;
    hashtags?: readonly string[];
    title?: string;
    visibility?: Visibility;
    destination?: string;
  } = {};
  // A field nobody wrote is left off the block entirely, which is how the API spells *inherit*.
  // Sending `''` for it instead would clear a column, and clearing a column is an edit.
  if (draft.visibility) block.visibility = draft.visibility;
  if (draft.destination?.trim()) block.destination = draft.destination.trim();
  if (draft.enabled) {
    if (draft.caption !== null) block.caption = draft.caption;
    if (draft.hashtags !== null) block.hashtags = normalise(draft.hashtags);
    const title = (draft.title ?? '').trim();
    if (title !== '') block.title = title;
  }
  return { vicevox: block };
}

/**
 * Read `perPlatform` off a response into the draft a screen edits.
 *
 * Defensive about shape. A present block is `enabled`, so an unchanged round trip changes
 * nothing. Other keys are ignored: the API takes only `vicevox`.
 */
export function readPerPlatform(value: unknown): CopyDraft {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return EMPTY_DRAFT;
  const raw = (value as Record<string, unknown>).vicevox;
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) return EMPTY_DRAFT;
  const block = raw as Record<string, unknown>;
  // `null` survives as `null` rather than becoming `''`, which is the whole point of the round
  // trip: a block carrying only a title has to submit back as a block carrying only a title.
  const caption = typeof block.caption === 'string' ? block.caption : null;
  const hashtags = Array.isArray(block.hashtags)
    ? block.hashtags.filter((tag): tag is string => typeof tag === 'string').join(' ')
    : null;
  const title = typeof block.title === 'string' ? block.title : null;
  const visibility = block.visibility;
  const destination = typeof block.destination === 'string' ? block.destination : undefined;
  return {
    enabled: true, caption, hashtags, title,
    ...(visibility === 'public' || visibility === 'followers' || visibility === 'private' || visibility === 'unlisted'
      ? { visibility } : {}),
    ...(destination === undefined ? {} : { destination }),
  };
}
