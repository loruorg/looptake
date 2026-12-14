/**
 * The elements of the share shells (`pages/s`, `pages/embed`) that the API fills with a share, by
 * data attribute. A contract with the slots in `apps/api/src/web/share.rs`, which renders the
 * pages: change both together.
 */
export const SHARE_SLOTS = {
  media: 'data-share-media',
  title: 'data-share-title',
  model: 'data-share-model',
  prompt: 'data-share-prompt',
} as const;
