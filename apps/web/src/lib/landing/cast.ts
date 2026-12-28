/**
 * Cut-out characters: a `[data-cast]` element shows a still, and this draws its loop over it with
 * real transparency in every browser. The file holds two pictures, one above the other: the colours
 * (multiplied by the matte) and the matte. A small WebGL program joins them per pixel.
 *
 * A loop loads when it nears the screen and runs only while it is on screen. Under reduced motion,
 * with Save-Data or with no WebGL, the still stays.
 */
import { prefersReducedMotion } from '../motion';

const VERTEX = `attribute vec2 p; varying vec2 uv;
void main() { uv = vec2(p.x, 1.0 - p.y); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }`;

/** The output is premultiplied, as the file is. The matte is stretched a little to drop video noise. */
const FRAGMENT = `precision mediump float; varying vec2 uv; uniform sampler2D frame;
void main() {
  vec3 colour = texture2D(frame, vec2(uv.x, uv.y * 0.5)).rgb;
  float alpha = clamp((texture2D(frame, vec2(uv.x, 0.5 + uv.y * 0.5)).r - 0.06) * 1.14, 0.0, 1.0);
  gl_FragColor = vec4(min(colour, vec3(alpha)), alpha);
}`;

function program(gl: WebGLRenderingContext): boolean {
  const made = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
    const shader = gl.createShader(type);
    if (!shader) return false;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(made, shader);
  }
  gl.linkProgram(made);
  if (!gl.getProgramParameter(made, gl.LINK_STATUS)) return false;
  gl.useProgram(made);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
  const position = gl.getAttribLocation(made, 'p');
  gl.enableVertexAttribArray(position);
  gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  for (const side of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, side, gl.CLAMP_TO_EDGE);
  for (const filter of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, filter, gl.LINEAR);
  return true;
}

/** Starts the loop of one host. Returns what to call when it enters or leaves the screen. */
function loop(host: HTMLElement): ((onScreen: boolean) => void) | null {
  const canvas = document.createElement('canvas');
  const gl = canvas.getContext('webgl', { premultipliedAlpha: true, antialias: false });
  if (!gl || !program(gl)) return null;

  const video = document.createElement('video');
  video.muted = true;
  video.loop = true;
  video.playsInline = true;
  video.src = host.dataset.cast ?? '';

  let frame = 0;
  const draw = () => {
    frame = requestAnimationFrame(draw);
    if (video.readyState < HTMLMediaElement.HAVE_CURRENT_DATA) return;
    if (canvas.width !== video.videoWidth) {
      canvas.width = video.videoWidth;
      canvas.height = video.videoHeight / 2;
      gl.viewport(0, 0, canvas.width, canvas.height);
    }
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, video);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    if (!host.contains(canvas)) {
      host.append(canvas);
      host.dataset.live = '';
    }
  };

  return (onScreen) => {
    cancelAnimationFrame(frame);
    if (!onScreen) return void video.pause();
    video.play().then(draw, () => {});
  };
}

export function startCast(): void {
  const connection = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection;
  if (prefersReducedMotion() || connection?.saveData) return;
  const loops = new Map<Element, ((onScreen: boolean) => void) | null>();
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!loops.has(target) && isIntersecting) loops.set(target, loop(target as HTMLElement));
      loops.get(target)?.(isIntersecting);
    }
  });
  const begin = () => document.querySelectorAll('[data-cast]').forEach((host) => seen.observe(host));
  if (document.readyState === 'complete') begin();
  else addEventListener('load', begin, { once: true });
}
