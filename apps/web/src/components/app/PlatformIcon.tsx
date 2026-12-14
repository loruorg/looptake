/**
 * The three network marks, as inline paths in `currentColor`. All `aria-hidden`: the network
 * name is always present as text (visible or `.lt-sr-only`). Any other network draws nothing.
 */
import type { ReactNode } from 'react';
import { isNetwork, socialPlatformName } from '../../data/platforms';
import type { NetworkId } from '../../data/platforms';

interface Props {
  /** A ViceVox network name, such as `tiktok` or `linkedin`. */
  readonly platform: string;
  /** Size in `em`, so an icon scales with the text it sits beside. */
  readonly size?: number;
}

const PATHS: Readonly<Record<NetworkId, ReactNode>> = {
  // A music note: the shape TikTok's own mark is built from.
  tiktok: (
    <path
      d="M12.4 2.2h2.5c.2 1.9 1.7 3.4 3.6 3.6v2.5a6 6 0 0 1-3.6-1.3v5.7a5.2 5.2 0 1 1-4.4-5.1v2.6a2.6 2.6 0 1 0 1.9 2.5z"
      fill="currentColor"
      stroke="none"
    />
  ),
  // The rounded square, the lens and the corner dot.
  instagram: (
    <>
      <rect x="2.8" y="2.8" width="14.4" height="14.4" rx="4.2" />
      <circle cx="10" cy="10" r="3.4" />
      <circle cx="14.3" cy="5.7" r="1" fill="currentColor" stroke="none" />
    </>
  ),
  // The player and its play head.
  youtube: (
    <>
      <rect x="1.8" y="4.4" width="16.4" height="11.2" rx="3.4" />
      <path d="M8.4 7.6 13 10l-4.6 2.4z" fill="currentColor" stroke="none" />
    </>
  ),
};

export default function PlatformIcon({ platform, size = 1 }: Props) {
  if (!isNetwork(platform)) return null;
  return (
    <svg
      viewBox="0 0 20 20"
      width={`${size}em`}
      height={`${size}em`}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className="lt-plat-icon"
    >
      {PATHS[platform]}
    </svg>
  );
}

/** A network as a badge: the mark with its name for screen readers, or the name where it has no mark. */
export function NetworkMark({ network }: { readonly network: string }) {
  return (
    <span className="lt-plat">
      <PlatformIcon platform={network} />
      {isNetwork(network)
        ? <span className="lt-sr-only">{socialPlatformName(network)}</span>
        : socialPlatformName(network)}
    </span>
  );
}
