/**
 * Draws one picture of a take. The file holds two pictures, one above the other: the colours
 * (multiplied by the matte) and the matte. A single WebGL canvas, off the page, joins them for every
 * character in turn, because a browser allows only a few WebGL canvases at a time.
 */

/** What an effect of the studio does to a character. `amount` runs from 0 to 1. */
export type Effect = 'none' | 'gold' | 'freeze' | 'fire' | 'clay' | 'disintegrate' | 'shatter' | 'explode';
const EFFECTS: readonly Effect[] = ['none', 'gold', 'freeze', 'fire', 'clay', 'disintegrate', 'shatter', 'explode'];

const VERTEX = `attribute vec2 at; attribute vec2 from; varying vec2 uv;
void main() { uv = from; gl_Position = vec4(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0); }`;

const FRAGMENT = `precision highp float; varying vec2 uv;
uniform sampler2D take; uniform float effect; uniform float amount; uniform float time;
float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
  vec2 i = floor(p); vec2 f = fract(p); f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
void main() {
  vec2 at = uv;
  if (effect == 3.0) at.x += (noise(vec2(uv.x * 9.0, uv.y * 9.0 + time * 5.0)) - 0.5) * 0.02 * amount;
  // The matte is stretched a little, so the noise of the video does not show.
  float a = clamp((texture2D(take, vec2(at.x, 0.5 + at.y * 0.5)).g - 0.05) * 1.12, 0.0, 1.0);
  vec4 c = vec4(min(texture2D(take, vec2(at.x, at.y * 0.5)).rgb, vec3(a)), a);
  float light = c.a > 0.0 ? dot(c.rgb, vec3(0.3, 0.59, 0.11)) / c.a : 0.0;
  if (effect == 1.0) {
    float edge = smoothstep(0.0, 0.08, amount * 1.2 - (1.0 - uv.y) - noise(uv * 14.0) * 0.08);
    float shine = smoothstep(0.08, 0.0, abs(fract(uv.x * 0.6 + uv.y * 0.5 - time * 0.45) - 0.5) - 0.02);
    vec3 gold = mix(vec3(0.36, 0.19, 0.02), vec3(1.0, 0.8, 0.26), smoothstep(0.05, 0.75, light)) + vec3(1.0, 0.95, 0.75) * (smoothstep(0.8, 1.0, light) * 0.35 + shine * 0.45);
    c.rgb = mix(c.rgb, min(gold, 1.0) * c.a, edge);
  } else if (effect == 2.0) {
    float edge = smoothstep(0.0, 0.1, amount * 1.2 - (1.0 - uv.y) - noise(uv * 9.0) * 0.12);
    float frost = smoothstep(0.62, 0.9, noise(uv * 26.0)) * 0.5;
    vec3 ice = mix(vec3(0.18, 0.42, 0.66), vec3(0.88, 0.97, 1.0), light * 0.85 + 0.12) + frost * 0.5;
    c.rgb = mix(c.rgb, min(ice, 1.0) * c.a, edge * 0.86);
  } else if (effect == 3.0) {
    float heat = amount * 1.3 - (1.0 - uv.y) + (noise(vec2(uv.x * 7.0, uv.y * 6.0 + time * 3.0)) - 0.5) * 0.5;
    vec3 flame = mix(vec3(0.75, 0.08, 0.0), vec3(1.0, 0.78, 0.2), smoothstep(0.0, 0.55, heat));
    c.rgb = mix(c.rgb, flame * c.a, smoothstep(0.0, 0.3, heat) * 0.8);
  } else if (effect == 4.0) {
    vec3 steps = c.a > 0.0 ? floor(c.rgb / c.a * 5.0 + 0.5) / 5.0 : vec3(0.0);
    c.rgb = mix(c.rgb, steps * (0.94 + 0.1 * noise(uv * 34.0)) * c.a, amount);
  } else if (effect == 5.0) {
    float left = amount * 1.35 - uv.x * 0.75 - noise(uv * 34.0) * 0.4;
    c.rgb = mix(c.rgb, vec3(0.12, 0.1, 0.1) * c.a, smoothstep(-0.1, 0.0, left));
    c *= 1.0 - step(0.0, left);
  } else if (effect >= 6.0) {
    c *= 1.0 - smoothstep(0.72, 1.0, amount);
  }
  gl_FragColor = c;
}`;

const COLUMNS = 14;
const ROWS = 14;
const COUNT = COLUMNS * ROWS * 6;
const CORNERS = [[0, 0], [1, 0], [0, 1], [1, 0], [1, 1], [0, 1]] as const;

interface Program {
  readonly gl: WebGLRenderingContext;
  readonly canvas: HTMLCanvasElement;
  readonly at: WebGLBuffer;
  readonly uniform: (name: string) => WebGLUniformLocation | null;
}
let shared: Program | null | undefined;

function compile(): Program | null {
  const canvas = document.createElement('canvas');
  const gl = canvas.getContext('webgl', { premultipliedAlpha: true, antialias: false, depth: false });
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
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  for (const side of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, side, gl.CLAMP_TO_EDGE);
  for (const filter of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, filter, gl.LINEAR);
  const at = gl.createBuffer();
  const from = gl.createBuffer();
  for (const [name, buffer] of [['at', at], ['from', from]] as const) {
    const place = gl.getAttribLocation(program, name);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    if (name === 'from') gl.bufferData(gl.ARRAY_BUFFER, whole, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(place);
    gl.vertexAttribPointer(place, 2, gl.FLOAT, false, 0, 0);
  }
  canvas.addEventListener('webglcontextlost', () => (shared = undefined));
  const spots = new Map<string, WebGLUniformLocation | null>();
  const uniform = (name: string) => {
    if (!spots.has(name)) spots.set(name, gl.getUniformLocation(program, name));
    return spots.get(name) ?? null;
  };
  return { gl, canvas, at, uniform };
}

/** Whether this browser can draw a take. If not, the still pictures stay. */
export function able(): boolean {
  if (shared === undefined) shared = compile();
  return shared !== null;
}

/** The picture in triangles, each corner from 0 to 1. */
const whole = (() => {
  const data = new Float32Array(COUNT * 2);
  let n = 0;
  for (let row = 0; row < ROWS; row += 1) {
    for (let column = 0; column < COLUMNS; column += 1) {
      for (const [dx, dy] of CORNERS) {
        data[n++] = (column + dx) / COLUMNS;
        data[n++] = (row + dy) / ROWS;
      }
    }
  }
  return data;
})();
const pieces = new Float32Array(COUNT * 2);
const chance = (n: number) => Math.abs(Math.sin(n * 91.7) * 4375.5) % 1;

/** The triangles when she breaks: each shard flies on its own. */
function broken(effect: 'shatter' | 'explode', amount: number): Float32Array {
  const t = amount * 1.4;
  for (let i = 0; i < COUNT; i += 3) {
    const cell = Math.floor(i / 6);
    const row = Math.floor(cell / COLUMNS);
    const column = cell % COLUMNS;
    // Two cells and more in one shard, of uneven size, so it breaks like glass and not like a grid.
    const shard = Math.floor(row / 2) * 31 + Math.floor((column + (row % 3)) / 2);
    const a = chance(shard + 1);
    const b = chance(shard + 57);
    const midX = (column + 0.5) / COLUMNS;
    const midY = (row + 0.5) / ROWS;
    const late = Math.max(0, t - a * 0.35);
    const x = effect === 'shatter' ? (a - 0.5) * 0.4 * late : (midX - 0.5) * 1.6 * t * (0.6 + a) + (b - 0.5) * 0.24 * t;
    const y = effect === 'shatter' ? 0.9 * late * late - 0.08 * late * b : (midY - 0.7) * 1.5 * t * (0.6 + b) + 0.4 * t * t;
    const c = Math.cos((a - 0.5) * 7 * t);
    const s = Math.sin((a - 0.5) * 7 * t);
    for (let k = i * 2; k < i * 2 + 6; k += 2) {
      const dx = whole[k] - midX;
      const dy = whole[k + 1] - midY;
      pieces[k] = midX + dx * c - dy * s + x;
      pieces[k + 1] = midY + dx * s + dy * c + y;
    }
  }
  return pieces;
}

/** Paints the present picture of `video` over the whole of `target`. */
export function paint(target: CanvasRenderingContext2D, video: HTMLVideoElement, effect: Effect, amount: number, time: number): void {
  if (!able() || !shared) return;
  const { gl, canvas, at, uniform } = shared;
  const { width, height } = target.canvas;
  if (canvas.width < width || canvas.height < height) {
    canvas.width = Math.max(canvas.width, width);
    canvas.height = Math.max(canvas.height, height);
  }
  gl.viewport(0, canvas.height - height, width, height);
  gl.clearColor(0, 0, 0, 0);
  gl.clear(gl.COLOR_BUFFER_BIT);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, video);
  gl.uniform1f(uniform('effect'), EFFECTS.indexOf(effect));
  gl.uniform1f(uniform('amount'), amount);
  gl.uniform1f(uniform('time'), time);
  gl.bindBuffer(gl.ARRAY_BUFFER, at);
  gl.bufferData(gl.ARRAY_BUFFER, effect === 'shatter' || effect === 'explode' ? broken(effect, amount) : whole, gl.DYNAMIC_DRAW);
  gl.drawArrays(gl.TRIANGLES, 0, COUNT);
  target.clearRect(0, 0, width, height);
  target.drawImage(canvas, 0, 0, width, height, 0, 0, width, height);
}
