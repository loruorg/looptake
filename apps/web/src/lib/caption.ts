/**
 * Whether a caption fits, measured the way the platforms measure it.
 *
 * Kept apart from `lib/posts.ts` (which re-exports it) so the public `/caption-length-checker`
 * page does not bundle the API client. Lengths are UTF-16 code units, as the platforms count.
 */
import type { PlatformInfo } from '../data/platforms';

/**
 * Hashtags, from whatever the visitor typed: split on whitespace and commas, strip leading
 * hashes, drop empties, keep order, dedupe. Stored with exactly one `#`.
 */
export function normaliseHashtags(raw: string): readonly string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const piece of raw.split(/[\s,]+/)) {
    const tag = piece.replace(/^#+/, '').trim();
    if (!tag) continue;
    const key = `#${tag}`.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(`#${tag}`);
  }
  return out;
}

/**
 * The caption and its tags as one string, for counting and display.
 *
 * Not the wire body: `PublishRequest::body_text` joins with one space, this with a blank line, so
 * this count is one unit conservative. The composer preview uses `bodyText` from
 * `POST /posts/preview` instead.
 */
export function composedCaption(caption: string, hashtags: readonly string[]): string {
  const body = caption.trim();
  const tags = hashtags.join(' ');
  if (!body) return tags;
  if (!tags) return body;
  return `${body}\n\n${tags}`;
}

export interface PlatformFit {
  readonly platform: PlatformInfo;
  /** UTF-16 code units, which is what all three platforms count. */
  readonly units: number;
  readonly maxUnits: number;
  readonly overUnits: number;
  readonly hashtags: number;
  readonly maxHashtags: number;
  readonly overHashtags: number;
  readonly fits: boolean;
}

/**
 * Whether a caption fits one platform. Limits come from `src/data/platforms.ts`, which mirrors
 * `crates/core/src/platform.rs`. Measured in UTF-16 code units.
 */
export function platformFit(
  info: PlatformInfo,
  caption: string,
  hashtags: readonly string[],
): PlatformFit {
  const units = composedCaption(caption, hashtags).length;
  const maxUnits = info.constraints.maxCaptionUnits;
  const maxHashtags = info.constraints.maxHashtags;
  const overUnits = Math.max(0, units - maxUnits);
  const overHashtags = Math.max(0, hashtags.length - maxHashtags);
  return {
    platform: info,
    units,
    maxUnits,
    overUnits,
    hashtags: hashtags.length,
    maxHashtags,
    overHashtags,
    fits: overUnits === 0 && overHashtags === 0,
  };
}
