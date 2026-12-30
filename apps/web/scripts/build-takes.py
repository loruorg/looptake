#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Cut the animated takes of the cast out of their ground and write the web files.

A MANUAL STEP, NOT PART OF THE BUILD. Output is committed: `public/media/cast/takes/*` and
`src/lib/cast/takes.gen.ts`. Rerun it when a take changes:

    npm run takes -- --takes /path/to/takes.json --clips /path/to/clips --rife /path/to/rife-ncnn-vulkan [name...]

Each clip `t-<name>.mp4` shows one character on flat green. A magenta block is the part of the page
that she touches: it hides what is behind it, and it is cut out as well. `Cuts.json` beside `takes.json` names the
pictures to leave out. Frame interpolation brings the rate to 48 pictures a second. The web file holds two pictures, one above the other: her colours
multiplied by the matte, and the matte (`src/lib/cast/painter.ts` joins them).
"""

import argparse
import json
import shutil
import subprocess
import tempfile
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import cv2
import numpy as np

WEB = Path(__file__).resolve().parent.parent
OUT = WEB / "public/media/cast/takes"
GEN = WEB / "src/lib/cast/takes.gen.ts"
FPS = 48
PAD = 8
SCRUB = 0.6
# How tall each character stands at the scale of the take, in its pixels: it keeps her one size on the page.
UNIT = {
    "deepseek-sit": 364, "deepseek-miss": 364, "deepseek-stand": 487, "gpt-seat": 348, "gpt-climb": 348, "gpt-push": 470,
    "claude-stand": 499, "claude-push": 499, "gemini-run": 390, "gemini-stop": 390, "gemini-rest": 390, "gemini-lie": 860,
    "grok-ride": 470, "grok-jump": 470,
}


def drawings(clip: Path, folder: Path, cut: dict) -> list[int]:
    """Writes the pictures that differ from the one before, and gives the place of each in the clip.

    Many takes are drawn on twos: each drawing shows for two pictures. Such a repeat differs only by the noise
    of the video, far less than the pictures beside it."""
    reader = cv2.VideoCapture(str(clip))
    first, last = cut.get("in", 0), cut.get("out", 10**6)
    dropped = {i for a, b in cut.get("drop", []) for i in range(a, b + 1)}
    pictures, soft = [], []
    while True:
        ok, frame = reader.read()
        if not ok or len(pictures) > last:
            break
        pictures.append(frame)
        small = cv2.resize(frame, None, fx=0.5, fy=0.5, interpolation=cv2.INTER_AREA)
        soft.append(cv2.GaussianBlur(small, (0, 0), 1.5).astype(np.int16))
    change = [0] + [int(np.count_nonzero(np.abs(b - a).max(2) > 14)) for a, b in zip(soft, soft[1:])]
    kept = []
    for i in range(first, len(pictures)):
        beside = max(change[max(0, i - 1) : i + 2])
        if i in dropped or (kept and change[i] < max(120, 0.06 * beside)):
            continue
        kept.append(i)
        cv2.imwrite(str(folder / f"{len(kept):05d}.png"), pictures[i])
    return kept


def frames_of(clip: Path, rife: Path, work: Path, loop: bool, cut: dict) -> list[Path]:
    """The pictures of a take at 48 a second. Each drawing keeps its time in the clip, and a hold becomes short.

    The clips have 24 pictures a second. The network makes three pictures between two drawings: all of them show
    when a drawing lasts for two pictures of the clip, and the middle one when it lasts for one."""
    source, smooth = work / "in", work / "out"
    if not (work / "done").exists():
        for folder in (source, smooth):
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir(parents=True)
        kept = drawings(clip, source, cut)
        subprocess.run([rife, "-i", source, "-o", smooth, "-n", str(4 * len(kept)), "-m", rife.parent / "rife-v4.6", "-f", "%05d.png"], check=True, capture_output=True)
        (work / "done").write_text(json.dumps(kept))
    kept = json.loads((work / "done").read_text())
    order = []
    for i, (at, then) in enumerate(zip(kept, kept[1:])):
        order += [4 * i + part for part in ((0, 2) if then - at == 1 else (0, 1, 2, 3))]
    # The last drawing of a loop is its first one again.
    if not loop:
        order.append(4 * (len(kept) - 1))
    return [smooth / f"{n + 1:05d}.png" for n in order]


def matte(bgr: np.ndarray, pink: float) -> np.ndarray:
    """BGRA with straight colour. `pink` is how much magenta her own colours have."""
    b, g, r = (bgr[..., i].astype(np.float32) / 255 for i in range(3))
    green = np.clip((g - np.maximum(r, b)) / 0.92, 0, 1)
    magenta = np.clip((np.minimum(r, b) - g) / 0.92, 0, 1)
    ground_g, ground_m = green > 0.8, magenta > 0.8

    def around(mask: np.ndarray, size: int) -> np.ndarray:
        return cv2.dilate(mask.astype(np.uint8), np.ones((size, size), np.uint8)) > 0

    # Where the block meets the green, the video mixes both grounds to a grey line.
    grey = (np.abs(r - b) < 0.22) & (np.abs(g - (r + b) / 2) < 0.4) & (g > 0.18) & (g < 0.84)
    ground = ground_g | ground_m | (around(ground_g, 9) & around(ground_m, 9) & grey)
    # No character has green, so a green pixel is ground also between two strands of hair.
    clear = np.where(green > 0.06, green, 0)
    clear = np.where(around(ground_m, 9), np.maximum(clear, np.clip((magenta - pink) / (1 - pink), 0, 1)), clear)
    alpha = np.where(ground, 0, 1 - clear)
    # What is left of that line is thin, and only where both grounds are near.
    solid = cv2.morphologyEx((alpha > 0.3).astype(np.uint8), cv2.MORPH_OPEN, np.ones((6, 6), np.uint8)) > 0
    alpha[around(ground_g, 15) & around(ground_m, 15) & ~around(solid, 3)] = 0
    # Specks of compression noise are not part of her.
    count, labels, stats, _ = cv2.connectedComponentsWithStats((alpha > 0.3).astype(np.uint8))
    if count > 1:
        big = stats[1:, cv2.CC_STAT_AREA].max()
        small = [i for i in range(1, count) if stats[i, cv2.CC_STAT_AREA] < max(90, big * 0.004) or min(stats[i, 2:4]) < 4]
        alpha[np.isin(labels, small)] = 0
        alpha[~around(alpha > 0.3, 5)] = 0
    # Take the ground's part out of the colour of the edge.
    key = np.where((green >= magenta)[..., None], np.array([0.04, 0.98, 0.02]), np.array([0.98, 0.02, 0.98]))
    a = alpha[..., None]
    colour = np.where(a > 0.05, (bgr.astype(np.float32) / 255 - (1 - a) * key) / np.maximum(a, 0.05), 0)
    # The green light of the ground on her edge: green goes no higher than the mean of red and blue there.
    lit = around(ground_g | (green > 0.3), 17)
    mean = (colour[..., 0] + colour[..., 2]) / 2
    colour[..., 1] = np.where(lit, np.minimum(colour[..., 1], mean + 0.2 * np.abs(colour[..., 0] - colour[..., 2])), colour[..., 1])
    if pink < 0.1:
        # The same for the magenta of the block, on a character who has none.
        near = around(ground_m, 11)
        for c in (0, 2):
            other = colour[..., 1] + 0.12 if c == 0 else np.inf
            colour[..., c] = np.where(near & (magenta > 0.05), np.minimum(colour[..., c], other), colour[..., c])
    return np.dstack([np.clip(colour, 0, 1), alpha])


def edge(bgr: np.ndarray, row: int, side: str) -> float:
    """Where the upright edge of the block is on a row, in pixels."""
    line = bgr[row - 3 : row + 3].astype(np.float32).mean(0) / 255
    magenta = np.minimum(line[:, 0], line[:, 2]) - line[:, 1]
    # Lilac hair has some magenta too, so this asks for a lot of it.
    hits = np.flatnonzero(magenta > 0.6)
    return float(hits[-1] + 1 if side == "right" else hits[0]) if len(hits) else 0.0


def build(name: str, take: dict, clips: Path, rife: Path, cut_at: dict) -> dict:
    # The interpolated pictures stay in the temp folder, so a second run with another matte is quick.
    work = Path(tempfile.gettempdir()) / "takes" / name
    frames = [cv2.imread(str(f)) for f in frames_of(clips / f"t-{name}.mp4", rife, work, take["loop"], cut_at)]
    cut = [matte(f, 0.28 if name.startswith("gemini") else 0.06) for f in frames]
    seen = np.max([c[..., 3] for c in cut], axis=0) > 0.1
    ys, xs = np.flatnonzero(seen.any(1)).tolist(), np.flatnonzero(seen.any(0)).tolist()
    h0, w0 = seen.shape
    x0, x1 = max(0, xs[0] - PAD), min(w0, xs[-1] + PAD)
    y0, y1 = max(0, ys[0] - PAD), min(h0, ys[-1] + PAD)
    w, h = (x1 - x0) // 2 * 2, (y1 - y0) // 2 * 2
    size = f"{w}x{2 * h}"
    # A take that a visitor turns by hand has only full pictures, so it is smaller. Its reference is 720 wide.
    dense = take.get("scrub", False)
    k = SCRUB if dense else 1
    ratio = w0 / 720 if dense else 1
    wide, tall = round(w * k / 2) * 2, round(h * k / 2) * 2
    OUT.mkdir(parents=True, exist_ok=True)
    still = cv2.resize(cut[0][y0 : y0 + h, x0 : x0 + w], (wide, tall), interpolation=cv2.INTER_AREA)
    cv2.imwrite(str(OUT / f"{name}.webp"), (still * 255).round().astype(np.uint8), [cv2.IMWRITE_WEBP_QUALITY, 86])
    command = ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgr24", "-s", size, "-r", str(FPS), "-i", "-"]
    command += ["-vf", f"scale={wide}:{2 * tall}:flags=lanczos"]
    command += ["-c:v", "libx264", "-preset", "medium", "-crf", "28" if dense else "26", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-g", "1" if dense else "48", str(OUT / f"{name}.mp4")]
    pipe = subprocess.Popen(command, stdin=subprocess.PIPE)
    for c in cut:
        c = c[y0 : y0 + h, x0 : x0 + w]
        colour = c[..., :3] * c[..., 3:]
        pipe.stdin.write((np.vstack([colour, np.repeat(c[..., 3:], 3, 2)]) * 255).round().astype(np.uint8).tobytes())
    pipe.stdin.close()
    if pipe.wait():
        raise SystemExit(f"{name}: ffmpeg failed")
    anchor = take["first"]["anchor"]
    made = {
        "width": wide,
        "height": tall,
        "frames": len(cut),
        "loop": take["loop"],
        "unit": round(UNIT.get(name, 600 * ratio) * k),
        "anchor": [round((anchor[0] * ratio - x0) * k), round((anchor[1] * ratio - y0) * k)],
    }
    if name in ("claude-push", "gpt-push"):
        row = take["first"]["block"][1] + 12
        path = [edge(f, row, "right" if name == "claude-push" else "left") for f in frames]
        made["edge"] = [round(x - path[0], 1) for x in path[::2]]
    return made


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--takes", type=Path, required=True)
    parser.add_argument("--clips", type=Path, required=True)
    parser.add_argument("--rife", type=Path, required=True)
    parser.add_argument("names", nargs="*")
    args = parser.parse_args()
    if not shutil.which("ffmpeg"):
        raise SystemExit("ffmpeg is not installed")
    takes = json.loads(args.takes.read_text())["takes"]
    for name in [clip.stem[2:] for clip in args.clips.glob("t-*-turn.mp4")]:
        takes[name] = {"loop": True, "scrub": True, "first": {"anchor": [360, 659]}}
    takes["gemini-rest"] = {"loop": True, "first": {"anchor": takes["gemini-stop"]["last"]["anchor"]}}
    cuts = args.takes.parent / "Cuts.json"
    cut_at = json.loads(cuts.read_text()) if cuts.exists() else {}
    names = args.names or [n for n in takes if (args.clips / f"t-{n}.mp4").exists()]
    known = OUT / "takes.json"
    made = json.loads(known.read_text()) if known.exists() else {}
    count = len(names)
    with ProcessPoolExecutor(5) as pool:
        work = pool.map(build, names, [takes[n] for n in names], [args.clips] * count, [args.rife] * count, [cut_at.get(n, {}) for n in names])
        for name, result in zip(names, work):
            made[name] = result
            print(name, {k: v for k, v in result.items() if k != "edge"}, (OUT / f"{name}.mp4").stat().st_size // 1024, "KB")
    known.write_text(json.dumps(made, indent=1, sort_keys=True) + "\n")
    rows = "\n".join(f"  '{n}': {json.dumps(made[n])}," for n in sorted(made))
    GEN.write_text(
        "/** Generated by `scripts/build-takes.py`. The takes under `/media/cast/takes`, at 48 pictures a second. */\n"
        "export const FPS = 48;\n\n"
        "/**\n * `anchor` is the point of the take that stands on the page: the middle of the edge that she touches.\n"
        " * `unit` is how tall she stands at the scale of the take. `edge` is how far the pushed block has moved,\n"
        " * in pixels of the take, at every second picture.\n */\n"
        f"export const TAKES = {{\n{rows}\n}} as const;\n\nexport type TakeId = keyof typeof TAKES;\n"
    )


if __name__ == "__main__":
    main()
