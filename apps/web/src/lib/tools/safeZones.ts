/**
 * What each app draws over a 1080 by 1920 video, as rectangles, from the safe zone each platform
 * gives advertisers: TikTok's in-feed template, Meta's 14, 35 and 6 percent for Reels, and
 * Google's vertical video guide. None of them publishes one for unpaid posts, which show less.
 */

export const FRAME = { width: 1080, height: 1920 } as const;

export interface Rect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

interface Margins {
  readonly top: number;
  readonly bottom: number;
  readonly left: number;
  readonly right: number;
}

export interface SafeZone {
  readonly id: 'tiktok' | 'reels' | 'shorts';
  readonly name: string;
  readonly margins: Margins;
  /** The button column: extra width on the right, from a height down to the bottom margin. */
  readonly column?: { readonly width: number; readonly from: number };
}

export const SAFE_ZONES: readonly SafeZone[] = [
  { id: 'tiktok', name: 'TikTok', margins: { top: 240, bottom: 660, left: 120, right: 120 }, column: { width: 180, from: 840 } },
  { id: 'reels', name: 'Reels', margins: { top: 269, bottom: 672, left: 65, right: 65 } },
  { id: 'shorts', name: 'Shorts', margins: { top: 288, bottom: 672, left: 48, right: 192 } },
];

/** The covered areas. They do not overlap, so a see-through fill has one tone. */
export function coveredAreas({ margins, column }: SafeZone): readonly Rect[] {
  const { width, height } = FRAME;
  const middle = height - margins.top - margins.bottom;
  const areas: Rect[] = [
    { x: 0, y: 0, width, height: margins.top },
    { x: 0, y: height - margins.bottom, width, height: margins.bottom },
    { x: 0, y: margins.top, width: margins.left, height: middle },
    { x: width - margins.right, y: margins.top, width: margins.right, height: middle },
  ];
  if (column) {
    areas.push({
      x: width - margins.right - column.width,
      y: column.from,
      width: column.width,
      height: height - margins.bottom - column.from,
    });
  }
  return areas;
}

const overlap = (a: Rect, b: Rect) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

/** True when no part of `box` is under the app's own interface. */
export function isClear(box: Rect, zone: SafeZone): boolean {
  return !coveredAreas(zone).some((area) => overlap(box, area));
}

/** `box` moved so that it stays inside the frame. */
export function insideFrame(box: Rect): Rect {
  const clamp = (value: number, max: number) => Math.round(Math.min(Math.max(value, 0), Math.max(max, 0)));
  return { ...box, x: clamp(box.x, FRAME.width - box.width), y: clamp(box.y, FRAME.height - box.height) };
}
