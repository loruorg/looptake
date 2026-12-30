#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["numpy==2.2.6", "onnxruntime==1.23.2", "opencv-python-headless==4.12.0.88", "pillow==12.0.0", "scipy==1.16.3"]
# ///
"""Make the portraits and the photos of the cast.

A MANUAL STEP, NOT PART OF THE BUILD. Output is committed: `public/media/cast/<name>/`. Rerun it when the
art changes. `scripts/build-takes.py` makes the characters that move.

    npm run cast -- --art /path/to/art --model /path/to/isnet-anime.onnx

`--art` holds `images/` with a model sheet and a scene photo of each character. `--model` is the public
anime segmentation network.
"""

import argparse
import tempfile
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from scipy import ndimage as nd

OUT = Path(__file__).resolve().parent.parent / "public/media/cast"
CAST = ["deepseek", "claude", "gpt", "gemini", "grok"]


def scaled(im: Image.Image, k: float) -> Image.Image:
    """Resizes with premultiplied alpha, so no background colour bleeds into the edge."""
    a = np.asarray(im).astype(np.float32) / 255
    a[..., :3] *= a[..., 3:]
    size = (max(1, round(im.width * k)), max(1, round(im.height * k)))
    a = np.clip(cv2.resize(a, size, interpolation=cv2.INTER_AREA if k < 1 else cv2.INTER_CUBIC), 0, 1)
    a[..., :3] /= np.maximum(a[..., 3:], 1e-4)
    return Image.fromarray((np.clip(a, 0, 1) * 255).round().astype("uint8"), "RGBA")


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


def avatar(face: Image.Image) -> Image.Image:
    """A head on a square with no ground, for a round or square portrait."""
    head = scaled(face, 184 / max(face.size))
    square = Image.new("RGBA", (192, 192), (0, 0, 0, 0))
    square.alpha_composite(head, ((192 - head.width) // 2, (192 - head.height) // 2))
    return square


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--art", type=Path, required=True)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--masks", type=Path, default=Path(tempfile.gettempdir()) / "cast-masks")
    args = parser.parse_args()
    segment = Segmenter(args.model, args.masks)
    for who in CAST:
        folder = OUT / who
        folder.mkdir(parents=True, exist_ok=True)
        sheet = Image.open(args.art / f"images/{who}-sheet.png").convert("RGB")
        _, faces = cut_sheet(sheet, segment(f"{who}-sheet", sheet))
        avatar(faces[0]).save(folder / "avatar.webp", "WEBP", quality=76, alpha_quality=85, method=5)
        scene = Image.open(args.art / f"images/{who}-scene.png").convert("RGB")
        wide = min(scene.width, scene.height * 3 / 4)
        left = (scene.width - wide) / 2
        photo = scene.crop((round(left), 0, round(left + wide), scene.height)).resize((540, 720), Image.LANCZOS)
        photo.save(folder / "scene.webp", "WEBP", quality=80, method=5)


if __name__ == "__main__":
    main()
