/** The engagement rate calculator: a post's actions as a share of its views and of the followers. */

export const ACTIONS = ['likes', 'comments', 'shares', 'saves'] as const;
export type Action = (typeof ACTIONS)[number];

export interface PostNumbers extends Readonly<Record<Action, number>> {
  readonly views: number;
  readonly followers: number;
}

export interface Engagement {
  readonly total: number;
  /** Percent of the views. `null` with no views. */
  readonly byViews: number | null;
  /** Percent of the followers. `null` with no followers. */
  readonly byFollowers: number | null;
  /** Views for each follower. `null` with no followers or no views. */
  readonly reach: number | null;
  /** The action with the largest count, first in {@link ACTIONS} order on a tie. `null` with none. */
  readonly top: { readonly action: Action; readonly share: number } | null;
}

const share = (part: number, whole: number) => (whole > 0 ? (part / whole) * 100 : null);

export function engagement(post: PostNumbers): Engagement {
  const total = ACTIONS.reduce((sum, action) => sum + post[action], 0);
  const best = ACTIONS.reduce((top, action) => (post[action] > post[top] ? action : top));
  return {
    total,
    byViews: share(total, post.views),
    byFollowers: share(total, post.followers),
    reach: post.followers > 0 && post.views > 0 ? post.views / post.followers : null,
    top: total > 0 ? { action: best, share: (post[best] / total) * 100 } : null,
  };
}

/** "4.2%", with two decimals below one percent. */
export function percentLabel(value: number): string {
  return `${value.toFixed(value > 0 && value < 1 ? 2 : 1).replace(/\.0$/, '')}%`;
}
