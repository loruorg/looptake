/**
 * Named events for the visit counter that Looptake Cloud's Worker adds to its pages. Another
 * server's copy has no counter, so nothing is sent there.
 */
declare global {
  interface Window {
    micaforge?: (command: 'event', name: string, props?: Readonly<Record<string, string>>) => void;
  }
}

/** Counts one event. `props` hold fixed words only: never a name, an address or a prompt. */
export function count(name: string, props?: Readonly<Record<string, string>>): void {
  globalThis.window?.micaforge?.('event', name, props);
}
