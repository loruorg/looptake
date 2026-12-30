/**
 * Draws one bent drawing. A single WebGL canvas, off the page, paints every character in turn and
 * each stage copies its picture, because a browser allows only a few WebGL canvases at a time.
 *
 * With no WebGL the drawing is copied as it is: it still moves, it does not bend.
 */
import { ART } from './art.gen';
import { swing, weigh, type Push, type Spring } from './physics';
import { RIGS, type Bone, type PoseId } from './rigs';

/** What an effect of the studio does to a character. `amount` runs from 0 to 1. */
export type Effect = 'none' | 'gold' | 'freeze' | 'fire' | 'clay' | 'disintegrate' | 'shatter' | 'explode';
const EFFECTS: readonly Effect[] = ['none', 'gold', 'freeze', 'fire', 'clay', 'disintegrate', 'shatter', 'explode'];

const COLUMNS = 14;
const ROWS = 14;
/** Room around a drawing for hair that swings out of it, as a part of its longer side. */
export const MARGIN = 0.18;

const VERTEX = `attribute vec2 at; attribute vec2 from; varying vec2 uv; varying vec2 spot;
uniform vec2 room;
void main() { uv = from; spot = at; vec2 p = at / room * 2.0 - 1.0; gl_Position = vec4(p.x, -p.y, 0.0, 1.0); }`;

const FRAGMENT = `precision mediump float;
varying vec2 uv; varying vec2 spot;
uniform sampler2D art; uniform float effect; uniform float amount; uniform float time;
float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
  vec2 i = floor(p); vec2 f = fract(p); f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
void main() {
  vec2 at = uv;
  if (effect == 3.0) at.x += (noise(vec2(uv.x * 9.0, uv.y * 9.0 + time * 5.0)) - 0.5) * 0.02 * amount;
  vec4 c = texture2D(art, at, -0.6);
  float light = c.a > 0.0 ? dot(c.rgb, vec3(0.3, 0.59, 0.11)) / c.a : 0.0;
  if (effect == 1.0) {
    float edge = smoothstep(0.0, 0.08, amount * 1.2 - (1.0 - uv.y) - noise(uv * 14.0) * 0.08);
    float shine = smoothstep(0.08, 0.0, abs(fract(uv.x * 0.6 + uv.y * 0.5 - time * 0.45) - 0.5) - 0.02);
    vec3 gold = mix(vec3(0.36, 0.19, 0.02), vec3(1.0, 0.8, 0.26), smoothstep(0.05, 0.75, light)) + vec3(1.0, 0.95, 0.75) * (smoothstep(0.8, 1.0, light) * 0.35 + shine * 0.45);
    c.rgb = mix(c.rgb, min(gold, 1.0) * c.a, edge);
  } else if (effect == 2.0) {
    float edge = smoothstep(0.0, 0.1, amount * 1.2 - (1.0 - uv.y) - noise(uv * 9.0) * 0.12);
    float frost = smoothstep(0.62, 0.9, noise(uv * 26.0)) * 0.5 + smoothstep(0.49, 0.5, noise(uv * 7.0)) * smoothstep(0.52, 0.5, noise(uv * 7.0)) * 0.6;
    vec3 ice = mix(vec3(0.18, 0.42, 0.66), vec3(0.88, 0.97, 1.0), light * 0.85 + 0.12) + frost * 0.5;
    c.rgb = mix(c.rgb, min(ice, 1.0) * c.a, edge * 0.86);
  } else if (effect == 3.0) {
    float heat = amount * 1.3 - (1.0 - uv.y) + (noise(vec2(uv.x * 7.0, uv.y * 6.0 + time * 3.0)) - 0.5) * 0.5;
    vec3 flame = mix(vec3(0.75, 0.08, 0.0), vec3(1.0, 0.78, 0.2), smoothstep(0.0, 0.55, heat));
    c.rgb = mix(c.rgb, flame * c.a, smoothstep(0.0, 0.3, heat) * 0.8);
  } else if (effect == 4.0) {
    vec3 flat_ = c.a > 0.0 ? floor(c.rgb / c.a * 5.0 + 0.5) / 5.0 : vec3(0.0);
    float thumb = 0.94 + 0.1 * noise(uv * 34.0 + floor(time * 6.0) * 3.7);
    c.rgb = mix(c.rgb, flat_ * thumb * c.a, amount);
  } else if (effect == 5.0) {
    float left = amount * 1.35 - uv.x * 0.75 - noise(uv * 34.0) * 0.4;
    float gone = step(0.0, left);
    vec3 ember = vec3(0.12, 0.1, 0.1);
    c.rgb = mix(c.rgb, ember * c.a, smoothstep(-0.1, 0.0, left));
    c *= 1.0 - gone;
  } else if (effect >= 6.0) {
    c *= 1.0 - smoothstep(0.72, 1.0, amount);
  }
  gl_FragColor = c;
}`;

interface Program {
  readonly gl: WebGLRenderingContext;
  readonly canvas: HTMLCanvasElement;
  readonly at: WebGLBuffer;
  readonly from: WebGLBuffer;
  readonly uniform: (name: string) => WebGLUniformLocation | null;
  readonly attribute: { at: number; from: number };
}

let shared: Program | null | undefined;
const textures = new Map<PoseId, WebGLTexture>();
const images = new Map<PoseId, Promise<HTMLImageElement>>();

function compile(): Program | null {
  const canvas = document.createElement('canvas');
  const options = { premultipliedAlpha: true, antialias: true, depth: false };
  // The second version can shrink a picture of any size cleanly.
  const gl = (canvas.getContext('webgl2', options) ?? canvas.getContext('webgl', options)) as WebGLRenderingContext | null;
  if (!gl) return null;
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return null;
  gl.useProgram(program);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  canvas.addEventListener('webglcontextlost', () => {
    shared = null;
    textures.clear();
  });
  return {
    gl,
    canvas,
    at: gl.createBuffer(),
    from: gl.createBuffer(),
    uniform: (name) => gl.getUniformLocation(program, name),
    attribute: { at: gl.getAttribLocation(program, 'at'), from: gl.getAttribLocation(program, 'from') },
  };
}

/** The file of a drawing. */
export const artUrl = (id: string): string => `/media/cast/${id}.webp`;

/** A drawing that takes longer comes too late for its gag. */
const LOAD_MS = 4000;

/** Loads a drawing once. */
export function load(pose: PoseId): Promise<HTMLImageElement> {
  const known = images.get(pose);
  if (known) return known;
  const image = new Image();
  image.decoding = 'async';
  // The clips fill the connection. A drawing that waits behind them misses its moment.
  image.fetchPriority = 'high';
  image.src = artUrl(pose);
  const ready = Promise.race([
    image.decode().then(() => image),
    new Promise<never>((_, reject) => setTimeout(() => reject(new Error(`cast: ${pose} did not load in ${LOAD_MS} ms`)), LOAD_MS)),
  ]);
  images.set(pose, ready);
  ready.catch(() => images.delete(pose));
  return ready;
}

function texture(program: Program, pose: PoseId, image: HTMLImageElement): void {
  const { gl } = program;
  const made = textures.get(pose);
  if (made) return void gl.bindTexture(gl.TEXTURE_2D, made);
  const fresh = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, fresh);
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
  for (const side of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, side, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  const small = typeof WebGL2RenderingContext !== 'undefined' && gl instanceof WebGL2RenderingContext;
  if (small) gl.generateMipmap(gl.TEXTURE_2D);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, small ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR);
  textures.set(pose, fresh);
}

/** The still grid of a pose, and how much each point follows each bone. The same for every actor. */
interface Grid {
  readonly points: Float32Array;
  readonly weights: readonly Float32Array[];
}
const grids = new Map<PoseId, Grid>();

function gridOf(pose: PoseId): Grid {
  const known = grids.get(pose);
  if (known) return known;
  const [w, h] = ART[pose];
  const bones: readonly Bone[] = RIGS[pose].bones;
  const points = new Float32Array((COLUMNS + 1) * (ROWS + 1) * 2);
  const weights = bones.map(() => new Float32Array((COLUMNS + 1) * (ROWS + 1)));
  for (let row = 0, i = 0; row <= ROWS; row += 1) {
    for (let column = 0; column <= COLUMNS; column += 1, i += 1) {
      const x = (column / COLUMNS) * w;
      const y = (row / ROWS) * h;
      points.set([x, y], i * 2);
      bones.forEach((bone, b) => (weights[b][i] = weigh(bone, x, y, w / 10, h / 10)));
    }
  }
  const grid = { points, weights };
  grids.set(pose, grid);
  return grid;
}

/** The moving state of one drawing: a spring for each of its bones. */
export class Figure {
  readonly springs: Spring[];
  private readonly along: number[];
  private readonly bent: Float32Array;

  constructor(readonly pose: PoseId, readonly image: HTMLImageElement) {
    const [w, h] = ART[pose];
    const bones: readonly Bone[] = RIGS[pose].bones;
    this.springs = bones.map(() => ({ angle: 0, speed: 0 }));
    this.along = bones.map((bone) => Math.atan2((bone.to[1] - bone.from[1]) * h, (bone.to[0] - bone.from[0]) * w));
    this.bent = new Float32Array(gridOf(pose).points.length);
  }

  /** Throws every bone, for a landing or a knock. */
  kick(speed: number): void {
    this.springs.forEach((spring, i) => (spring.speed += speed * (i % 2 ? -1 : 1)));
  }

  step(push: Push, seconds: number): void {
    const bones: readonly Bone[] = RIGS[this.pose].bones;
    bones.forEach((bone, i) => swing(this.springs[i], bone.kind, this.along[i], { ...push, time: push.time + i * 0.7 }, seconds));
  }

  /** The grid after every bone has turned the points that follow it. */
  private bend(): Float32Array {
    const [w, h] = ART[this.pose];
    const { points, weights } = gridOf(this.pose);
    const bones: readonly Bone[] = RIGS[this.pose].bones;
    this.bent.set(points);
    bones.forEach((bone, b) => {
      const { angle } = this.springs[b];
      const px = (bone.from[0] / 10) * w;
      const py = (bone.from[1] / 10) * h;
      const mine = weights[b];
      for (let i = 0; i < mine.length; i += 1) {
        if (mine[i] < 0.001) continue;
        const turn = angle * mine[i];
        const c = Math.cos(turn);
        const s = Math.sin(turn);
        const x = this.bent[i * 2] - px;
        const y = this.bent[i * 2 + 1] - py;
        this.bent[i * 2] = px + x * c - y * s;
        this.bent[i * 2 + 1] = py + x * s + y * c;
      }
    });
    return this.bent;
  }

  /** Paints the drawing on `target`, which has `MARGIN` of room on each side. `scale` is canvas pixels per art pixel. */
  paint(target: CanvasRenderingContext2D, scale: number, effect: Effect, amount: number, time: number): void {
    const { canvas } = target;
    const [w, h] = ART[this.pose];
    const room = MARGIN * Math.max(w, h);
    target.clearRect(0, 0, canvas.width, canvas.height);
    if (shared === undefined) shared = compile();
    if (!shared) {
      target.drawImage(this.image, room * scale, room * scale, w * scale, h * scale);
      return;
    }
    const { gl, uniform, attribute } = shared;
    if (shared.canvas.width < canvas.width || shared.canvas.height < canvas.height) {
      shared.canvas.width = Math.max(shared.canvas.width, canvas.width);
      shared.canvas.height = Math.max(shared.canvas.height, canvas.height);
    }
    gl.viewport(0, shared.canvas.height - canvas.height, canvas.width, canvas.height);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    texture(shared, this.pose, this.image);

    const broken = effect === 'shatter' || effect === 'explode';
    const { at, from } = pieces(this.bend(), w, h, room, broken ? effect : null, amount);
    gl.uniform2f(uniform('room'), w + room * 2, h + room * 2);
    gl.uniform1f(uniform('effect'), EFFECTS.indexOf(effect));
    gl.uniform1f(uniform('amount'), amount);
    gl.uniform1f(uniform('time'), time);
    for (const [buffer, place, data] of [[shared.at, attribute.at, at], [shared.from, attribute.from, from]] as const) {
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
      gl.enableVertexAttribArray(place);
      gl.vertexAttribPointer(place, 2, gl.FLOAT, false, 0, 0);
    }
    gl.drawArrays(gl.TRIANGLES, 0, at.length / 2);
    target.drawImage(shared.canvas, 0, 0, canvas.width, canvas.height, 0, 0, canvas.width, canvas.height);
  }
}

const CORNERS = [[0, 0], [1, 0], [0, 1], [1, 0], [1, 1], [0, 1]] as const;
const COUNT = COLUMNS * ROWS * 6;
const atData = new Float32Array(COUNT * 2);
const fromData = new Float32Array(COUNT * 2);
const chance = (n: number) => Math.abs(Math.sin(n * 91.7) * 4375.5) % 1;

/** The triangles of the grid. When she breaks, each piece flies on its own. */
function pieces(points: Float32Array, w: number, h: number, room: number, broken: 'shatter' | 'explode' | null, amount: number) {
  let n = 0;
  for (let row = 0; row < ROWS; row += 1) {
    for (let column = 0; column < COLUMNS; column += 1) {
      for (let half = 0; half < 2; half += 1) {
        const corners = CORNERS.slice(half * 3, half * 3 + 3);
        const spots = corners.map(([dx, dy]) => {
          const i = ((row + dy) * (COLUMNS + 1) + column + dx) * 2;
          return [points[i] + room, points[i + 1] + room] as const;
        });
        let shiftX = 0;
        let shiftY = 0;
        let turn = 0;
        const midX = (spots[0][0] + spots[1][0] + spots[2][0]) / 3;
        const midY = (spots[0][1] + spots[1][1] + spots[2][1]) / 3;
        if (broken) {
          // Two triangles in one shard, and shards of uneven size, so it breaks like glass and not like a grid.
          const shard = Math.floor(row / 2) * 31 + Math.floor((column + (row % 3)) / 2);
          const a = chance(shard + 1);
          const b = chance(shard + 57);
          const t = amount * 1.4;
          if (broken === 'shatter') {
            const late = Math.max(0, t - a * 0.35);
            shiftX = (a - 0.5) * w * 0.5 * late;
            shiftY = h * 1.1 * late * late - h * 0.1 * late * b;
          } else {
            shiftX = (midX - room - w / 2) * 2.1 * t * (0.6 + a) + (b - 0.5) * w * 0.3 * t;
            shiftY = (midY - room - h * 0.7) * 1.9 * t * (0.6 + b) + h * 0.5 * t * t;
          }
          turn = (a - 0.5) * 7 * t;
        }
        const c = Math.cos(turn);
        const s = Math.sin(turn);
        corners.forEach(([dx, dy], i) => {
          const x = spots[i][0] - midX;
          const y = spots[i][1] - midY;
          atData[n] = midX + x * c - y * s + shiftX;
          atData[n + 1] = midY + x * s + y * c + shiftY;
          fromData[n] = (column + dx) / COLUMNS;
          fromData[n + 1] = (row + dy) / ROWS;
          n += 2;
        });
      }
    }
  }
  return { at: atData, from: fromData };
}
