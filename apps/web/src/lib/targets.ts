/**
 * Whether any target of a post has started publishing (`NO_TARGET_HAS_STARTED` in
 * `crates/db/src/posts.rs`). The post status lags while the publisher works through targets, so
 * cancel, move, edit and approval checks ask the target rows. Shared by `posts.ts` and
 * `approvals.ts`.
 *
 * Fails closed: it lists the not-started statuses, so an unknown status counts as started.
 * A payload with no target rows answers true, as `not exists` does in SQL.
 */

/** As much of a target as this question needs, whatever else the row carries. */
export interface TargetStatusRow {
  readonly status: string;
}

/** The three statuses the API's `not exists` lets through. Anything else has started. */
const NOT_STARTED: ReadonlySet<string> = new Set(['draft', 'queued', 'scheduled']);

/** True while no target row has been handed to a platform. */
export function noneStarted(targets: readonly TargetStatusRow[]): boolean {
  return targets.every((target) => NOT_STARTED.has(target.status));
}
