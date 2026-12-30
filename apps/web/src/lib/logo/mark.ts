/**
 * Draws the solid Loopy with WebGL. The body is the mesh of `shape.ts`; the face is drawn on its front
 * by the shader, from the same numbers as the flat mark, so it turns with the body. With no turn, no
 * light and no stretch the picture is the flat mark.
 */
import { EYE, FACE, FLOOR, HEIGHT, MID, MOUTH, TILT, solid } from './shape';

export interface Look {
  /** The middle of the floor, in CSS pixels of the canvas, and pixels per unit of the 32 unit drawing. */
  x: number;
  y: number;
  scale: number;
  /** Radians. */
  yaw: number;
  pitch: number;
  roll: number;
  wide: number;
  tall: number;
  /** Sideways lean of the top. */
  lean: number;
  /** The jelly: where it is in its loop (radians) and how much of it shows. */
  phase: number;
  live: number;
  /** 0 is the flat black of the logo. */
  light: number;
  /** Where the highlight is on its way across, -1 to 2. */
  sweep: number;
  /** 0 open, 1 shut. */
  blink: number;
  smile: number;
  gazeX: number;
  gazeY: number;
  /** Turns both eyes in. */
  cross: number;
  /** How far the crown sinks, in units, and where. */
  dent: number;
  dentX: number;
  /** A round opening in the picture: x, y and radius in CSS pixels. */
  hole: readonly [number, number, number];
  /** The colour that comes in from the side, 0 to 1. */
  glow: readonly [number, number, number];
}

export const FLAT: Look = {
  x: 0, y: 0, scale: 1, yaw: 0, pitch: 0, roll: 0, wide: 1, tall: 1, lean: 0, phase: 0, live: 0, light: 0, sweep: -1,
  blink: 0, smile: 0, gazeX: 0, gazeY: 0, cross: 0, dent: 0, dentX: 0, hole: [0, 0, 0], glow: [0.5, 0.5, 0.5],
};

const VERTEX = `attribute vec3 at; attribute vec3 away;
uniform vec3 place; uniform vec3 turn; uniform vec4 body; uniform vec3 crown; uniform vec2 room;
varying vec3 normal; varying vec2 rest; varying float front;
void main() {
  rest = at.xy; front = at.z;
  float up = clamp((${FLOOR.toFixed(2)} - at.y) / ${HEIGHT.toFixed(2)}, 0.0, 1.0);
  vec2 mid = vec2(${MID[0].toFixed(2)}, ${MID[1].toFixed(2)});
  float wave = sin(2.0 * atan(at.y - mid.y, at.x - mid.x) - body.z) * 0.035 * body.w * clamp((${FLOOR.toFixed(2)} - at.y) / 5.0, 0.0, 1.0);
  vec2 q = mid + (at.xy - mid) * (1.0 + wave);
  float breath = sin(2.0 * body.z) * 0.03 * body.w;
  vec3 p = vec3((q.x - mid.x) * (1.0 - 0.6 * breath), (q.y - ${FLOOR.toFixed(2)}) * (1.0 + breath), at.z);
  p.x += 1.1 * body.w * up * up * cos(body.z - 0.63 * up);
  float near = exp(-pow((p.x - crown.y) / 6.0, 2.0));
  p.y += crown.x * near * smoothstep(0.45, 1.0, up);
  p *= vec3(body.x, body.y, body.x);
  p.x += crown.z * -p.y;
  vec3 n = away;
  float c = cos(turn.x); float s = sin(turn.x);
  p.xz = vec2(p.x * c + p.z * s, p.z * c - p.x * s); n.xz = vec2(n.x * c + n.z * s, n.z * c - n.x * s);
  c = cos(turn.y); s = sin(turn.y); p.y += 12.0;
  p.yz = vec2(p.y * c - p.z * s, p.z * c + p.y * s); n.yz = vec2(n.y * c - n.z * s, n.z * c + n.y * s); p.y -= 12.0;
  c = cos(turn.z); s = sin(turn.z);
  p.xy = vec2(p.x * c - p.y * s, p.x * s + p.y * c); n.xy = vec2(n.x * c - n.y * s, n.x * s + n.y * c);
  normal = n;
  vec2 on = place.xy + p.xy * place.z;
  gl_Position = vec4(on.x / room.x * 2.0 - 1.0, 1.0 - on.y / room.y * 2.0, -p.z / 60.0, 1.0);
}`;

const n = (value: number) => value.toFixed(3);
const FRAGMENT = `precision highp float;
varying vec3 normal; varying vec2 rest; varying float front;
uniform vec3 ink; uniform vec3 paper; uniform vec4 eyes; uniform vec3 mood; uniform vec2 light; uniform vec3 glow; uniform vec3 hole; uniform float unit; uniform vec2 room; uniform float density;
float bend(vec2 p, vec2 a, vec2 b, vec2 c) {
  float best = 1e3; vec2 last = a;
  for (int i = 1; i <= 14; i++) {
    float t = float(i) / 14.0; vec2 next = mix(mix(a, b, t), mix(b, c, t), t);
    vec2 pa = p - last; vec2 ba = next - last;
    best = min(best, length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0))); last = next;
  }
  return best;
}
float cover(float d) { return clamp(0.5 - d / unit, 0.0, 1.0); }
void main() {
  if (hole.z > 0.0 && distance(vec2(gl_FragCoord.x, room.y * density - gl_FragCoord.y) / density, hole.xy) < hole.z) discard;
  vec3 up = normalize(normal);
  vec3 colour = ink;
  if (light.x > 0.0) {
    vec3 ray = reflect(vec3(0.0, 0.0, -1.0), up);
    float key = smoothstep(0.55, 0.95, dot(ray, normalize(vec3(-0.45, -0.75, 0.62))));
    float side = smoothstep(0.5, 1.05, dot(ray, normalize(vec3(0.85, 0.15, 0.3))));
    float edge = pow(1.0 - clamp(abs(up.z), 0.0, 1.0), 2.6);
    float soft = 0.5 + 0.5 * dot(up, normalize(vec3(-0.3, -0.8, 0.5)));
    colour += light.x * (vec3(0.07) * soft + vec3(0.62) * key * key + vec3(0.3) * side + glow * edge * 0.85);
  }
  float band = (rest.x * 0.8 + rest.y * 0.6) / 40.0;
  colour += vec3(0.34) * smoothstep(0.1, 0.0, abs(band - light.y)) * step(0.0, front);
  if (front > 0.0) {
    vec2 p = rest - vec2(${n(FACE[0])}, ${n(FACE[1])});
    float c = ${n(Math.cos((TILT * Math.PI) / 180))}; float s = ${n(Math.sin((TILT * Math.PI) / 180))};
    p = vec2(p.x * c + p.y * s, p.y * c - p.x * s);
    float face = 0.0;
    for (int side = -1; side <= 1; side += 2) {
      float w = float(side);
      vec2 e = p - vec2(w * ${n(EYE.x)}, ${n(EYE.y)}) - eyes.xy - vec2(-w * eyes.w, 0.0);
      vec2 r = vec2(${n(EYE.rx)}, ${n(EYE.ry)} * (1.0 - 0.9 * eyes.z)); e.y -= 0.4 * eyes.z;
      float d = length(e / r); float g = length(e / (r * r));
      face = max(face, cover(g > 0.0 ? d * (d - 1.0) / g : -1.0) * (1.0 - mood.x));
      vec2 h = p - eyes.xy;
      float arc = bend(h, vec2(w * 5.9, -2.4), vec2(w * 4.3, -5.4), vec2(w * 2.7, -2.4)) - 0.85;
      face = max(face, cover(arc) * mood.x);
    }
    vec2 m = p - eyes.xy * 0.35; m.y -= ${n(MOUTH.from[1])}; m.y /= 1.0 + mood.y; m.y += ${n(MOUTH.from[1])}; m.x /= 1.0 + mood.z;
    face = max(face, cover(bend(m, vec2(${MOUTH.from.map(n).join(', ')}), vec2(${MOUTH.by.map(n).join(', ')}), vec2(${MOUTH.to.map(n).join(', ')})) - ${n(MOUTH.width / 2)}));
    colour = mix(colour, paper, face);
  }
  gl_FragColor = vec4(min(colour, 1.0), 1.0);
}`;

const channel = (css: string): [number, number, number] => {
  const pen = document.createElement('canvas').getContext('2d')!;
  pen.fillStyle = css;
  pen.fillRect(0, 0, 1, 1);
  const [r, g, b] = pen.getImageData(0, 0, 1, 1).data;
  return [r / 255, g / 255, b / 255];
};

export class Mark {
  readonly canvas = document.createElement('canvas');
  private readonly gl: WebGLRenderingContext;
  private readonly spots = new Map<string, WebGLUniformLocation | null>();
  private readonly program: WebGLProgram;
  private readonly count: number;
  private readonly density: number;

  /** Null when the browser has no WebGL: the flat mark stays. */
  static make(width: number, height: number, ink: string, paper: string): Mark | null {
    try {
      return new Mark(width, height, ink, paper);
    } catch {
      return null;
    }
  }

  private constructor(private readonly width: number, private readonly height: number, ink: string, paper: string) {
    this.density = Math.min(3, Math.max(2, devicePixelRatio || 1));
    this.canvas.width = width * this.density;
    this.canvas.height = height * this.density;
    Object.assign(this.canvas.style, { width: `${width}px`, height: `${height}px`, maxWidth: 'none' });
    const gl = this.canvas.getContext('webgl', { antialias: true, premultipliedAlpha: true });
    if (!gl) throw new Error('logo: this browser has no WebGL');
    this.gl = gl;
    const program = gl.createProgram();
    for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
      const shader = gl.createShader(type)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(`logo: ${gl.getShaderInfoLog(shader)}`);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(`logo: ${gl.getProgramInfoLog(program)}`);
    this.program = program;
    gl.useProgram(program);
    const mesh = solid();
    this.count = mesh.triangles.length;
    for (const [name, data] of [['at', mesh.points], ['away', mesh.normals]] as const) {
      gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
      const spot = gl.getAttribLocation(program, name);
      gl.enableVertexAttribArray(spot);
      gl.vertexAttribPointer(spot, 3, gl.FLOAT, false, 0, 0);
    }
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, mesh.triangles, gl.STATIC_DRAW);
    gl.enable(gl.DEPTH_TEST);
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    this.set('ink', ...channel(ink));
    this.set('paper', ...channel(paper));
    this.set('room', width, height);
    this.set('density', this.density);
  }

  private set(name: string, ...values: number[]): void {
    const { gl, spots } = this;
    if (!spots.has(name)) spots.set(name, gl.getUniformLocation(this.program, name));
    const spot = spots.get(name) ?? null;
    if (values.length === 1) gl.uniform1f(spot, values[0]);
    else if (values.length === 2) gl.uniform2f(spot, values[0], values[1]);
    else if (values.length === 3) gl.uniform3f(spot, values[0], values[1], values[2]);
    else gl.uniform4f(spot, values[0], values[1], values[2], values[3]);
  }

  draw(look: Look): void {
    const { gl } = this;
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    this.set('place', look.x, look.y, look.scale);
    this.set('turn', look.yaw, look.pitch, look.roll);
    this.set('body', look.wide, look.tall, look.phase, look.live);
    this.set('crown', look.dent, look.dentX, look.lean);
    this.set('eyes', look.gazeX, look.gazeY, look.blink, look.cross);
    this.set('mood', look.smile, look.smile * 0.3, look.smile * 0.12);
    this.set('light', look.light, look.sweep);
    this.set('glow', ...look.glow);
    this.set('hole', ...look.hole);
    this.set('unit', 1 / (look.scale * this.density));
    gl.drawElements(gl.TRIANGLES, this.count, gl.UNSIGNED_SHORT, 0);
  }

  /** The canvas edges, for whoever places it. */
  get box(): { width: number; height: number } {
    return { width: this.width, height: this.height };
  }
}
