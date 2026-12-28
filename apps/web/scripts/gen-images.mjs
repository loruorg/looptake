// Renders favicon.ico (from favicon.svg), apple-touch-icon.png, icon-512.png, the 400 px logo and
// the social cards, from the pictures in scripts/og/.
// Run: npm run images
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { Resvg } from '@resvg/resvg-js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const pub = join(web, 'public');
const font = join(web, '..', '..', 'crates', 'render', 'fonts', 'display.ttf');

const BG = '#ffffff';
const INK = '#09090b';

/** Loopy's resting outline and idle face from src/lib/blob.ts: 119.8 wide, floor at y = 0. */
const BODY =
  'M0,-95.8C4.5,-96.5 9.2,-97.1 14,-96.9C18.8,-96.7 24.3,-96.4 29,-94.7C33.7,-93 38.4,-90.2 42.4,-86.9C46.4,-83.6 50.2,-79.5 52.8,-75C55.4,-70.5 56.8,-65.1 58,-60C59.2,-54.9 59.5,-49.7 59.8,-44.5C60.1,-39.2 60.5,-33.8 59.9,-28.5C59.3,-23.2 59.4,-16.6 56.3,-12.8C53.2,-9 46.3,-7.5 41.4,-5.7C36.5,-3.9 31.6,-2.7 26.8,-1.8C22.1,-0.9 17.4,-0.6 12.9,-0.3C8.4,0 4.3,0 0,0C-4.3,0 -8.2,-0.3 -12.7,-0.6C-17.1,-0.9 -21.9,-0.9 -26.7,-1.8C-31.5,-2.7 -36.5,-3.9 -41.4,-5.7C-46.3,-7.5 -53.2,-9.1 -56.1,-12.9C-59,-16.7 -59.1,-23.4 -58.9,-28.7C-58.7,-34 -56.5,-39.7 -54.8,-44.5C-53.1,-49.3 -50.9,-53.5 -48.8,-57.6C-46.7,-61.7 -44.6,-65.3 -42.2,-68.9C-39.8,-72.5 -37.4,-76 -34.5,-79C-31.5,-82 -28.1,-84.6 -24.5,-86.9C-20.9,-89.2 -17,-91.3 -12.9,-92.8C-8.8,-94.3 -4.5,-95.1 0,-95.8Z';
const FACE = `<g transform="translate(18 -58) rotate(-10)" fill="#fff" stroke="#fff" stroke-linecap="round" stroke-linejoin="round">
    <path d="M-22.8,-9C-22.8,-17 -15.2,-17 -15.2,-9C-15.2,-1 -22.8,-1 -22.8,-9Z" stroke-width="2.6"/>
    <path d="M15.2,-9C15.2,-17 22.8,-17 22.8,-9C22.8,-1 15.2,-1 15.2,-9Z" stroke-width="2.6"/>
    <path d="M-17,8C-8,14.7 14,14.7 23,8C14,14.7 -8,14.7 -17,8Z" stroke-width="4.6"/>
  </g>`;

/** Loopy centred on (cx, cy) with width w, optionally with a soft floor shadow. */
function blob(cx, cy, w, { shadow = false } = {}) {
  const s = w / 119.8;
  return `<g transform="translate(${cx} ${cy + 48.45 * s}) scale(${s})">
    ${shadow ? `<ellipse cx="0" cy="6" rx="50" ry="4.5" fill="${INK}" opacity="0.1"/>` : ''}
    <path d="${BODY}" fill="${INK}"/>
    ${FACE}
  </g>`;
}

function png(svg, width) {
  return new Resvg(svg, {
    fitTo: { mode: 'width', value: width },
    font: { fontFiles: [font], loadSystemFonts: false, defaultFontFamily: 'Bricolage Grotesque' },
  })
    .render()
    .asPng();
}

function icon(size, { rounded = true, pad = 0.14 } = {}) {
  const w = size * (1 - pad * 2);
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">
    <rect width="${size}" height="${size}" rx="${rounded ? size * 0.22 : 0}" fill="${BG}"/>
    ${blob(size / 2, size / 2, w)}
  </svg>`;
}

/** ICO container holding PNG images. */
function ico(images) {
  const header = Buffer.alloc(6 + 16 * images.length);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(images.length, 4);
  let offset = header.length;
  images.forEach(({ size, data }, i) => {
    const at = 6 + i * 16;
    header.writeUInt8(size % 256, at);
    header.writeUInt8(size % 256, at + 1);
    header.writeUInt16LE(1, at + 4);
    header.writeUInt16LE(32, at + 6);
    header.writeUInt32LE(data.length, at + 8);
    header.writeUInt32LE(offset, at + 12);
    offset += data.length;
  });
  return Buffer.concat([header, ...images.map((i) => i.data)]);
}

function escape(text) {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

/** A picture from `scripts/og/` as a data URI, which resvg can draw. */
const picture = async (name) =>
  `data:image/${name.endsWith('.png') ? 'png' : 'jpeg'};base64,${(await readFile(join(web, 'scripts/og', name))).toString('base64')}`;

/** A 9:16 clip with round corners, turned round its middle. */
async function clip(name, x, y, w, turn, id) {
  const h = (w * 16) / 9;
  return `<g transform="rotate(${turn} ${x + w / 2} ${y + h / 2})">
    <clipPath id="${id}"><rect x="${x}" y="${y}" width="${w}" height="${h}" rx="22"/></clipPath>
    <image href="${await picture(`${name}.jpg`)}" x="${x}" y="${y}" width="${w}" height="${h}" preserveAspectRatio="xMidYMid slice" clip-path="url(#${id})"/>
  </g>`;
}

/** The title in lines of about `room` characters. */
function lines(title, room) {
  const out = [];
  for (const word of title.split(' ')) {
    const last = out[out.length - 1];
    if (last && `${last} ${word}`.length <= room) out[out.length - 1] = `${last} ${word}`;
    else out.push(word);
  }
  return out;
}

/** A card: the title and the name on the left, three clips on the right, a character in front. */
async function og({ title, clips, cast, room = 17 }) {
  const text = lines(title, room);
  const size = text.length > 4 ? 62 : 70;
  const top = 315 - ((text.length - 1) * size * 1.1) / 2 - 30;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
    <rect width="1200" height="630" fill="${BG}"/>
    ${await clip(clips[0], 640, 70, 230, -7, 'a')}
    ${await clip(clips[2], 948, 70, 230, 7, 'c')}
    ${await clip(clips[1], 782, 60, 268, 0, 'b')}
    <text font-family="Bricolage Grotesque" font-size="${size}" font-weight="600" fill="${INK}">${text
      .map((line, i) => `<tspan x="64" y="${top + i * size * 1.1}">${escape(line)}</tspan>`)
      .join('')}</text>
    ${blob(92, 560, 56)}
    <text x="134" y="571" font-family="Bricolage Grotesque" font-size="34" font-weight="600" fill="${INK}">Looptake</text>
    <image href="${await picture(`${cast.name}.png`)}" x="${cast.x}" y="${630 - cast.height + (cast.drop ?? 0)}" height="${cast.height}" width="${cast.width}"/>
  </svg>`;
}

await mkdir(join(pub, 'og'), { recursive: true });
const favicon = await readFile(join(pub, 'favicon.svg'), 'utf8');
await writeFile(join(pub, 'favicon.ico'), ico([16, 32, 48].map((size) => ({ size, data: png(favicon, size) }))));
await writeFile(join(pub, 'apple-touch-icon.png'), png(icon(180, { rounded: false }), 180));
await writeFile(join(pub, 'icon-512.png'), png(icon(512), 512));
// The square logo that MCP directories ask for.
await writeFile(join(web, '../../assets/logo-400.png'), png(icon(400, { rounded: false }), 400));

const DEEPSEEK = { name: 'deepseek-sit', x: 470, width: 187, height: 260 };
const GPT = { name: 'gpt-type', x: 470, width: 214, height: 234 };
const CLAUDE = { name: 'claude-tea', x: 520, width: 145, height: 270 };
const GROK = { name: 'grok-lean', x: 520, width: 126, height: 280 };
const cards = {
  home: { title: 'Open-source AI video studio with every Higgsfield feature', clips: ['gym', 'kaiju', 'fry'], cast: DEEPSEEK },
  productions: { title: 'One idea, a finished episode', clips: ['agents', 'rice', 'tub'], cast: DEEPSEEK },
  pricing: { title: 'Monthly credits on every model', clips: ['can', 'granny', 'drums'], cast: CLAUDE },
  developers: { title: 'Make whole videos from code', room: 12, clips: ['tub', 'agents', 'gym'], cast: GPT },
  blog: { title: 'Guides to AI video that people watch', clips: ['bear', 'drums', 'granny'], cast: GROK },
};
for (const [name, card] of Object.entries(cards)) {
  await writeFile(join(pub, 'og', `${name}.png`), png(await og(card), 1200));
}
process.stdout.write('wrote favicon.ico, apple-touch-icon.png, icon-512.png, assets/logo-400.png, og/*.png\n');
