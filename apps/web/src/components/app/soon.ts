/**
 * Tools whose cards link ahead of the Lab: `?mode=` names a tool the Lab cannot run yet. The Lab
 * screen shows that tool's guide and a note instead of a form. A mode leaves this list on its own
 * once `LAB_TOOLS` takes it.
 */
import { LAB_TOOLS } from '../../lib/director';
import { TOOLS, type Tool, type ToolId } from '../../data/appTools';

/** Where each tool's job can be done today, and the tools to try instead. */
export const SOON_PATHS: Partial<Record<ToolId, { readonly label: string; readonly href: string; readonly instead: readonly ToolId[] }>> = {
  caption: { label: 'Make a short with captions', href: '/app/create', instead: ['video', 'dub', 'lipsync'] },
  remix: { label: 'Restyle a clip in the Lab', href: '/app/lab?mode=edit', instead: ['video', 'upscale', 'lipsync'] },
  faceswap: { label: 'Swap a character in Studio', href: '/app/studio', instead: ['video', 'lipsync', 'image'] },
  influencer: { label: 'Make a presenter', href: '/app/influencers', instead: ['lipsync', 'speech', 'image'] },
};

/** The tool `?mode=` names when the Lab cannot run it yet, else null. */
export function comingSoon(mode: string | null): Tool | null {
  if (mode === null || mode === '' || (LAB_TOOLS as readonly string[]).includes(mode)) return null;
  return TOOLS.find((tool) => tool.mode === mode) ?? null;
}
