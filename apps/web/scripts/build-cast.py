#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["numpy==2.2.6", "onnxruntime==1.23.2", "opencv-python-headless==4.12.0.88", "pillow==12.0.0", "scipy==1.16.3"]
# ///
"""Cut the cast out of its art and write the web files.

A MANUAL STEP, NOT PART OF THE BUILD. Output is committed: `public/media/cast/**` and
`src/lib/cast/art.gen.ts`. Rerun it when the art changes:

    npm run cast -- --art /path/to/art --model /path/to/isnet-anime.onnx

`--art` holds `images/` (five full figures with alpha, five model sheets, five scenes), and `motion/`
and `site-motion/` (sheets of four poses with alpha, and `bounds.json`). `--model` is the public anime
segmentation network; the scenes need it. `--only grok claude` rebuilds some of them.

Every pose is scaled to one body size: a standing character is `STAND` pixels tall, so one drawing
can take the place of another without a jump.
"""

import argparse
import json
import tempfile
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFilter
from scipy import ndimage as nd

WEB = Path(__file__).resolve().parent.parent
OUT = WEB / "public/media/cast"
GEN = WEB / "src/lib/cast/art.gen.ts"
STAND = 600
FACE = 240
CAST = ["deepseek", "claude", "gpt", "gemini", "grok"]
QUALITY = 76

# name: (sheet cell, scale to one body size)
ACTIONS = {
    "deepseek": {"crouch": (0, 1.0), "dive": (1, 1.22), "slide": (2, 1.15), "sulk": (3, 1.06)},
    "claude": {"calm": (0, 0.97), "gasp": (1, 0.97), "push": (2, 0.96), "crossed": (3, 0.97)},
    "gpt": {"point": (0, 1.0), "push": (1, 1.0), "hang": (2, 1.0), "seat": (3, 1.0)},
    "gemini": {"run0": (0, 1.03), "run1": (1, 1.03), "run2": (2, 1.03), "run3": (3, 1.03)},
    "grok": {"lost": (2, 1.08), "squint": (3, 1.08)},
}
# The sheets with empty hands. The others are in `motion`.
SITE = ("claude", "gpt")
FIGURES = {"deepseek": ("stand", 0.49), "gemini": ("cheer", 0.48)}
# The poses that a scene photo has and no other drawing does.
SCENES = {"gpt": ("sit", 0.79), "gemini": ("pin", 0.73)}

def trim(im: Image.Image) -> Image.Image:
    return im.crop(im.getchannel("A").point(lambda v: 255 if v > 16 else 0).getbbox())


def scaled(im: Image.Image, k: float) -> Image.Image:
    """Resizes with premultiplied alpha, so no background colour bleeds into the edge."""
    a = np.asarray(im).astype(np.float32) / 255
    a[..., :3] *= a[..., 3:]
    size = (max(1, round(im.width * k)), max(1, round(im.height * k)))
    a = np.clip(cv2.resize(a, size, interpolation=cv2.INTER_AREA if k < 1 else cv2.INTER_CUBIC), 0, 1)
    a[..., :3] /= np.maximum(a[..., 3:], 1e-4)
    return Image.fromarray((np.clip(a, 0, 1) * 255).round().astype("uint8"), "RGBA")


def polygon(size, points, soft=0.8):
    mask = Image.new("L", size, 0)
    ImageDraw.Draw(mask).polygon(points, fill=255)
    return np.asarray(mask.filter(ImageFilter.GaussianBlur(soft))).astype(np.float32) / 255


def part(im: Image.Image, tenths) -> Image.Image:
    """The part of a drawing inside an outline, in tenths of the drawing."""
    rgba = np.asarray(im).copy()
    rgba[..., 3] = (rgba[..., 3] * polygon(im.size, [(x * im.width / 10, y * im.height / 10) for x, y in tenths])).astype("uint8")
    return Image.fromarray(rgba, "RGBA")


class Segmenter:
    """Finds the drawn figure in a picture. A mask is kept in `masks`, so a second run is quick."""

    def __init__(self, model: Path, masks: Path):
        self.model, self.masks, self.session = model, masks, None

    def __call__(self, name: str, im: Image.Image) -> np.ndarray:
        kept = self.masks / f"{name}-m.png"
        if kept.exists():
            return np.asarray(Image.open(kept)).astype(np.float32) / 255
        mask = self.run(im)
        self.masks.mkdir(parents=True, exist_ok=True)
        Image.fromarray((np.clip(mask, 0, 1) * 255).astype("uint8")).save(kept)
        return mask

    def run(self, im: Image.Image) -> np.ndarray:
        if self.session is None:
            import onnxruntime

            options = onnxruntime.SessionOptions()
            options.intra_op_num_threads = 3
            self.session = onnxruntime.InferenceSession(str(self.model), options, providers=["CPUExecutionProvider"])
        name = self.session.get_inputs()[0].name
        k = 1024 / max(im.size)
        small = im.resize((round(im.width * k), round(im.height * k)), Image.LANCZOS)
        y, x = (1024 - small.height) // 2, (1024 - small.width) // 2
        frame = np.zeros((1024, 1024, 3), np.float32)
        frame[y : y + small.height, x : x + small.width] = np.asarray(small, np.float32) / 255
        out = self.session.run(None, {name: frame.transpose(2, 0, 1)[None]})[0][0, 0]
        out = np.clip(out[y : y + small.height, x : x + small.width], 0, 1)
        return cv2.resize(out, im.size, interpolation=cv2.INTER_LANCZOS4)


def cut_sheet(im: Image.Image, guess: np.ndarray) -> tuple[list[Image.Image], list[Image.Image]]:
    """The three views and the four faces of a model sheet on its flat ground."""
    rgb = np.asarray(im.convert("RGB")).astype(np.float32)
    ground = np.concatenate([rgb[:6].reshape(-1, 3), rgb[-6:].reshape(-1, 3)]).mean(0)
    near = np.abs(rgb - ground).max(2) < 8
    parts, count = nd.label(near)
    border = set(np.unique(np.concatenate([parts[0], parts[-1], parts[:, 0], parts[:, -1]]))) - {0}
    sizes = nd.sum(near, parts, range(1, count + 1))
    means = nd.mean(guess, parts, range(1, count + 1))
    holes = [i + 1 for i in range(count) if i + 1 not in border and sizes[i] > 5 and means[i] < 0.5]
    out = np.isin(parts, [*border, *holes])

    # The edge pixels mix the outline with the ground. Unmix them with the nearest solid colour.
    solid = nd.binary_erosion(~out, iterations=2)
    index = nd.distance_transform_edt(~solid, return_distances=False, return_indices=True)
    ink = rgb[index[0], index[1]]
    band = nd.binary_dilation(out, iterations=2) & ~out
    span = ink - ground
    alpha = np.where(band, ((rgb - ground) * span).sum(2) / np.maximum((span * span).sum(2), 1), 1.0)
    alpha = np.clip(alpha, 0, 1)
    alpha[out] = 0
    colour = np.where((band | out)[..., None], ink, rgb)

    figures, n = nd.label(alpha > 0.05)
    found = []
    for k, (y, x) in enumerate(nd.find_objects(figures), 1):
        mine = figures[y, x] == k
        if mine.sum() < 3000:
            continue
        rgba = np.dstack([colour[y, x], np.where(mine, alpha[y, x], 0) * 255]).clip(0, 255).astype("uint8")
        found.append((y.start, x.start, Image.fromarray(rgba, "RGBA")))
    by_x = lambda row: [im for _, _, im in sorted(row, key=lambda f: f[1])]
    return by_x([f for f in found if f[0] < 500]), by_x([f for f in found if f[0] >= 500])


def largest(alpha: np.ndarray) -> np.ndarray:
    parts, n = nd.label(alpha > 0.1)
    return np.where(parts == 1 + int(np.argmax(nd.sum(alpha > 0.1, parts, range(1, n + 1)))), alpha, 0)


def relight(rgb: np.ndarray, gain: tuple[float, float, float]) -> np.ndarray:
    return np.clip(rgb * np.array(gain, np.float32), 0, 255)


def cut_scene(who: str, im: Image.Image, guess: np.ndarray) -> Image.Image:
    """One character out of a scene photo, without the things around her. The polygons are in photo pixels."""
    rgb = np.asarray(im.convert("RGB")).astype(np.float32)
    alpha = np.clip((guess - 0.45) / 0.4, 0, 1)
    size = im.size
    if who == "gpt":
        # She sits on a robot in the photo. This is the lower outline of her hair, dress and shoes.
        seat = [(365, 874), (374, 895), (390, 908), (404, 913), (415, 920), (433, 923), (447, 928), (472, 932), (494, 930),
                (510, 922), (506, 916), (535, 917), (549, 925), (576, 928), (608, 925), (612, 939), (617, 949), (631, 952),
                (654, 949), (664, 941), (672, 949), (694, 948), (722, 942), (740, 940), (754, 937), (758, 929), (785, 932),
                (801, 931), (808, 917), (831, 919), (858, 917), (876, 911), (899, 916), (926, 916), (954, 913), (976, 906),
                (990, 895), (990, 884), (1013, 870), (1025, 850)]
        alpha *= polygon(size, [(0, 0), (1086, 0), (1086, 850), *reversed(seat), (290, 874), (0, 874)], 0.5)
        edge = [(520, 398), (478, 424), (450, 462), (438, 505), (444, 545), (462, 574)]
        alpha *= 1 - polygon(size, [(200, 200), (455, 372), (462, 398), (500, 392), *edge, (380, 600), (200, 560)])
        for gap in (
            [(842, 446), (864, 474), (871, 506), (858, 506), (848, 474)],
            [(870, 528), (881, 560), (893, 602), (887, 614), (873, 574), (863, 542)],
            [(377, 868), (398, 874), (400, 888), (384, 886)],
        ):
            alpha *= 1 - polygon(size, gap)
        line = Image.fromarray(rgb.astype("uint8"))
        ImageDraw.Draw(line).line(edge, fill=(70, 62, 92), width=4, joint="curve")
        rgb = np.asarray(line).astype(np.float32)
    if who == "gemini":
        flat = (rgb.max(2) - rgb.min(2)) / np.maximum(rgb.max(2), 1) < 0.24
        corner = polygon(size, [(200, 250), (640, 250), (640, 470), (560, 500), (470, 800), (200, 800)]) > 0.5
        alpha[flat & corner] = 0
        alpha = nd.median_filter(alpha, 3)
        rgb = relight(rgb, (1.1, 1.1, 1.08))
    alpha = largest(alpha)
    cutout = Image.fromarray(np.dstack([rgb, alpha * 255]).clip(0, 255).astype("uint8"), "RGBA")
    return trim(cutout)


def avatar(face: Image.Image) -> Image.Image:
    """A head on a square with no ground, for a round or square portrait."""
    head = scaled(face, 184 / max(face.size))
    square = Image.new("RGBA", (192, 192), (0, 0, 0, 0))
    square.alpha_composite(head, ((192 - head.width) // 2, (192 - head.height) // 2))
    return square


def build(who: str, art: Path, model: Path, masks: Path) -> dict[str, tuple[int, int]]:
    """Every file of one character."""
    segment = Segmenter(model, masks)
    sheets = art / ("site-motion" if who in SITE else "motion")
    bounds = json.loads((sheets / "bounds.json").read_text())
    files: dict[str, tuple[int, int]] = {}

    def save(name: str, im: Image.Image, quality: int = QUALITY) -> None:
        path = OUT / f"{name}.webp"
        path.parent.mkdir(parents=True, exist_ok=True)
        im.save(path, "WEBP", quality=quality, alpha_quality=85, method=5)
        files[name] = im.size

    figure = trim(Image.open(art / f"images/{who}.png").convert("RGBA"))
    action = Image.open(sheets / f"{who}.png").convert("RGBA")
    for name, (cell, k) in ACTIONS[who].items():
        x, y, w, h = bounds[who][cell]
        save(f"{who}/{name}", trim(scaled(action.crop((x, y, x + w, y + h)), k)))
    if who in FIGURES:
        name, k = FIGURES[who]
        save(f"{who}/{name}", scaled(figure, k))

    sheet = Image.open(art / f"images/{who}-sheet.png").convert("RGB")
    views, faces = cut_sheet(sheet, segment(f"{who}-sheet", sheet))
    assert len(views) == 3 and len(faces) == 4, f"{who}: {len(views)} views, {len(faces)} faces"
    for name, im in zip(("front", "side", "back"), views):
        save(f"{who}/{name}", im)
    for i, im in enumerate(faces):
        save(f"{who}/face{i}", scaled(im, FACE / im.height))
    save(f"{who}/avatar", avatar(faces[0]))

    scene = Image.open(art / f"images/{who}-scene.png").convert("RGB")
    if who in SCENES:
        name, k = SCENES[who]
        save(f"{who}/{name}", trim(scaled(cut_scene(who, scene, segment(f"{who}-scene", scene)), k)))
    wide = min(scene.width, scene.height * 9 / 16 * 1.34)
    left = (scene.width - wide) / 2
    photo = scene.crop((round(left), 0, round(left + wide), scene.height))
    save(f"{who}/scene", photo.resize((540, round(540 * photo.height / photo.width)), Image.LANCZOS), 80)

    if who == "deepseek":
        slide = Image.open(OUT / "deepseek/slide.webp").convert("RGBA")
        fluke = [(6.5, 0), (9.4, 0), (9.4, 1.8), (8.6, 2.6), (8.4, 4.3), (7.72, 4.3), (7.68, 3.5), (7.5, 2.9), (7.6, 2.3), (6.6, 1.9)]
        save("deepseek/tail", trim(part(slide, fluke)))
    return files


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--art", type=Path, required=True)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--masks", type=Path, default=Path(tempfile.gettempdir()) / "cast-masks")
    parser.add_argument("--only", nargs="*", default=CAST)
    args = parser.parse_args()
    files: dict[str, tuple[int, int]] = {}
    n = len(args.only)
    with ProcessPoolExecutor(n) as pool:
        for made in pool.map(build, args.only, [args.art] * n, [args.model] * n, [args.masks] * n):
            files |= made
    for path in OUT.glob("*/*.webp"):
        name = f"{path.parent.name}/{path.stem}"
        if name not in files:
            files[name] = Image.open(path).size

    rows = "\n".join(f"  '{name}': [{w}, {h}]," for name, (w, h) in sorted(files.items()))
    GEN.parent.mkdir(parents=True, exist_ok=True)
    GEN.write_text(
        "/** Generated by `scripts/build-cast.py`. The pixel size of each file under `/media/cast`. */\n"
        f"/** The height of a standing character in these pixels. */\nexport const STAND = {STAND};\n\n"
        f"export const ART = {{\n{rows}\n}} as const satisfies Record<string, readonly [number, number]>;\n\nexport type ArtId = keyof typeof ART;\n"
    )


if __name__ == "__main__":
    main()
