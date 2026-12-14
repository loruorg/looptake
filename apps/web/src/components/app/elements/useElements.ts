/**
 * The workspace's elements, loaded once per workspace, for the mention input and the picker.
 * `reload` after a change made elsewhere on the screen.
 */
import { listElements } from '../../../lib/elements';
import type { Element } from '../../../lib/elements';
import { useLoad } from '../useLoad';

export function useElements(workspaceId: string | null): {
  readonly elements: readonly Element[];
  readonly pending: boolean;
  readonly error: unknown;
  readonly reload: () => void;
} {
  const loaded = useLoad((signal) => listElements(workspaceId, {}, signal), [workspaceId]);
  return { elements: loaded.data ?? [], pending: loaded.pending, error: loaded.error, reload: loaded.reload };
}
