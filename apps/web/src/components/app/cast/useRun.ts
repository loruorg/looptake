/**
 * Follow one Lab run until every item is done: the sheet a cast member is rendering, or the line a
 * voice preview speaks. Polls every few seconds and stops when nothing is queued or running.
 */
import { useEffect, useState } from 'react';
import { getRun, isActive } from '../../../lib/lab';
import type { LabRun } from '../../../lib/lab';

const POLL_MS = 4000;

export function useRun(start: LabRun | null): LabRun | null {
  const [run, setRun] = useState<LabRun | null>(start);

  useEffect(() => {
    setRun(start);
    if (start === null) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = async (current: LabRun) => {
      if (!current.items.some((item) => isActive(item.status)) && current.items.length > 0) return;
      timer = setTimeout(async () => {
        try {
          const fresh = await getRun(current.id);
          if (!live) return;
          setRun(fresh);
          void tick(fresh);
        } catch {
          if (live) void tick(current);
        }
      }, POLL_MS);
    };
    void tick(start);
    return () => {
      live = false;
      if (timer) clearTimeout(timer);
    };
  }, [start]);

  return run;
}

/** Whether a run has finished, one way or the other. */
export function settled(run: LabRun | null): boolean {
  return run !== null && run.items.length > 0 && !run.items.some((item) => isActive(item.status));
}
