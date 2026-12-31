/**
 * Loopy in the logo: the one outline, for the flat mark (`Wordmark.astro`) and for the solid one
 * (`solid.ts`). Units are those of the 32 x 32 drawing, with y down.
 */
export type Pt = readonly [number, number];

/** The rest outline: a move, then four cubics as control, control, anchor. */
export const REST: readonly Pt[] = [
  [18.4, 3.8],
  [26.2, 3.8], [30.9, 9], [30.9, 17.2],
  [30.9, 25.4], [29.4, 28.1], [16, 28.1],
  [2.8, 28.1], [1.1, 25.9], [1.1, 20.4],
  [1.1, 13.4], [9.6, 3.8], [18.4, 3.8],
];
export const FLOOR = 28.1;
export const MID: Pt = [16, 16.6];
export const HEIGHT = FLOOR - 3.8;

/**
 * How much the resting body moves: the breath as a part of its height, the sway of the top in units, and
 * the wave round the outline as a part of the radius. Small enough that he never looks bigger than the logo.
 */
export const JELLY = { breath: 0.018, sway: 0.7, wave: 0.02 } as const;

const num = (n: number) => String(Math.round(n * 10) / 10).replace(/^(-?)0\./, '$1.');
export const pt = ([x, y]: Pt): string => `${num(x)} ${num(y)}`;

/** The path of an outline: a move, then cubics. */
export function outline(points: readonly Pt[]): string {
  let d = `M${pt(points[0])}`;
  for (let i = 1; i < points.length; i += 3) d += `C${pt(points[i])} ${pt(points[i + 1])} ${pt(points[i + 2])}`;
  return `${d}Z`;
}

/** The face: where it sits, its tilt in degrees, the eyes and the mouth in its own space. */
export const FACE: Pt = [19.4, 14.6];
export const TILT = -10;
export const EYE = { x: 4.3, y: -3.2, rx: 1.7, ry: 2.6 } as const;
/** A quadratic from corner to corner, and its line width. */
export const MOUTH = { from: [-4, 2.6], by: [0.6, 7.4], to: [5.2, 2.6], width: 2.2 } as const;

const cubic = (a: number, b: number, c: number, d: number, t: number): number => {
  const u = 1 - t;
  return u * u * u * a + 3 * u * u * t * b + 3 * u * t * t * c + t * t * t * d;
};

/** Points along the outline, `steps` to a curve, clockwise from the top. */
export function outlinePoints(steps: number): Pt[] {
  const points: Pt[] = [];
  for (let i = 0; i < 12; i += 3) {
    const [a, b, c, d] = [REST[i], REST[i + 1], REST[i + 2], REST[i + 3]];
    for (let step = 0; step < steps; step += 1) {
      const t = step / steps;
      points.push([cubic(a[0], b[0], c[0], d[0], t), cubic(a[1], b[1], c[1], d[1], t)]);
    }
  }
  return points;
}

/** How thick the solid is at its middle, from the outline to the front. */
export const DEPTH = 13;

export interface Mesh {
  /** x, y, z of each point, front half first. */
  readonly points: Float32Array;
  readonly normals: Float32Array;
  readonly triangles: Uint16Array;
}

/**
 * The solid. Every ring is the outline drawn smaller around the middle, and the rings rise like a
 * pillow, so the widest ring is the outline itself: from the front, the solid has the shape of the
 * flat mark to the pixel.
 */
export function solid(steps = 24, rings = 14): Mesh {
  const outline = outlinePoints(steps);
  const n = outline.length;
  const points: number[] = [];
  const triangles: number[] = [];
  for (const side of [1, -1]) {
    const base = points.length / 3;
    for (let ring = 0; ring <= rings; ring += 1) {
      // Rings lie closer together at the rim, where the surface turns.
      const angle = (ring / rings) * (Math.PI / 2);
      const r = Math.cos(angle) ** 0.72;
      const z = side * DEPTH * Math.sin(angle) ** 0.86;
      for (const [x, y] of outline) points.push(MID[0] + (x - MID[0]) * r, MID[1] + (y - MID[1]) * r, z);
    }
    for (let ring = 0; ring < rings; ring += 1) {
      for (let i = 0; i < n; i += 1) {
        const a = base + ring * n + i;
        const b = base + ring * n + ((i + 1) % n);
        const [c, d] = [a + n, b + n];
        if (side > 0) triangles.push(a, b, c, b, d, c);
        else triangles.push(a, c, b, b, c, d);
      }
    }
  }
  const normals = new Float32Array(points.length);
  for (let i = 0; i < triangles.length; i += 3) {
    const [a, b, c] = [triangles[i] * 3, triangles[i + 1] * 3, triangles[i + 2] * 3];
    const u = [points[b] - points[a], points[b + 1] - points[a + 1], points[b + 2] - points[a + 2]];
    const v = [points[c] - points[a], points[c + 1] - points[a + 1], points[c + 2] - points[a + 2]];
    const across = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    for (const corner of [a, b, c]) for (let axis = 0; axis < 3; axis += 1) normals[corner + axis] += across[axis];
  }
  // The two halves meet at the rim. Their normals there point straight out.
  const rim = (rings + 1) * n;
  for (let i = 0; i < n; i += 1) {
    for (let axis = 0; axis < 3; axis += 1) {
      const sum = normals[i * 3 + axis] + normals[(rim + i) * 3 + axis];
      normals[i * 3 + axis] = sum;
      normals[(rim + i) * 3 + axis] = sum;
    }
  }
  for (let i = 0; i < normals.length; i += 3) {
    // Out of the solid, whichever way the triangle was drawn.
    const out = (points[i] - MID[0]) * normals[i] + (points[i + 1] - MID[1]) * normals[i + 1] + points[i + 2] * normals[i + 2];
    const length = (Math.hypot(normals[i], normals[i + 1], normals[i + 2]) || 1) * (out < 0 ? -1 : 1);
    for (let axis = 0; axis < 3; axis += 1) normals[i + axis] /= length;
  }
  return { points: new Float32Array(points), normals, triangles: new Uint16Array(triangles) };
}
