#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11,<3.14"
# dependencies = ["numpy==2.2.6", "opencv-python-headless==4.12.0.88"]
# ///
"""Cut the animated takes of the cast out of their ground and write the web files.

A MANUAL STEP, NOT PART OF THE BUILD. Output is committed: `public/media/cast/takes/*` and
`src/lib/cast/takes.gen.ts`. Rerun it when a take changes:

    npm run takes -- --takes /path/to/takes.json --rife /path/to/rife-ncnn-vulkan [name...]

`takes.json` names each clip (`file`), its `kind`, what to leave out or to speed up (`cut`), where the character stands in it (`anchor`), how tall she
is (`tall`) and how large the web file is (`scale`). Each clip shows her on flat green. Magenta is the part of
the page that she touches: it hides what is behind it, and it is cut out as well.

    loop    ends where it starts
    action  plays once
    scrub   the page sets the time, so every picture is a full one
    phrase  goes from the neutral drawing into a loop and back to it. The script finds the loop, and writes
            three files: <name>-in, <name> and <name>-out.

With `travel` she moves over the picture: the file follows her, and `path` says where she is. With `card` a
magenta block moves with her hands, and `card` has its place. With `air` she jumps: the script finds when her
feet leave the edge, and takes the height of the jump out of the file.

Frame interpolation brings the rate to 60 pictures a second. The web file holds two pictures, one above the
other: her colours multiplied by the matte, and the matte (`src/lib/cast/painter.ts` joins them).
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
FPS = 60
PAD = 8
# Pictures that the network draws between two drawings, and the steps between two pictures of the web file: the
# clips have 24 pictures a second, so one of them lasts for two and a half pictures here.
GRID = 5
STEP = 24 / FPS


def drawings(clip: Path, folder: Path, cut: dict) -> list[int]:
    """Writes the pictures that differ from the one before, and gives the place of each in the clip.

    Many takes are drawn on twos: each drawing shows for two pictures. Such a repeat differs only by the noise
    of the video, far less than the pictures beside it. In a `calm` take a small change is no repeat."""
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
        if i in dropped or (kept and not cut.get("calm") and change[i] < max(120, 0.06 * beside)):
            continue
        kept.append(i)
        cv2.imwrite(str(folder / f"{len(kept):05d}.png"), pictures[i])
    return kept


def frames_of(clip: Path, rife: Path, work: Path, loop: bool, cut: dict) -> tuple[list[Path], list[float]]:
    """The pictures of a take at 60 a second, and the second of the clip that each one shows. Each drawing keeps its time in the clip, and a hold becomes short."""
    source, smooth = work / "in", work / "out"
    if not (work / "done").exists():
        for folder in (source, smooth):
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir(parents=True)
        kept = drawings(clip, source, cut)
        subprocess.run([rife, "-i", source, "-o", smooth, "-n", str(GRID * len(kept)), "-m", rife.parent / "rife-v4.6", "-f", "%05d.png"], check=True, capture_output=True)
        (work / "done").write_text(json.dumps(kept))
    kept = json.loads((work / "done").read_text())
    at = [0.0]
    for a, b in zip(kept, kept[1:]):
        at.append(at[-1] + min(b - a, 2))
    order, shows, time, i = [], [], 0.0, 0
    while time < at[-1] - 1e-6:
        while at[i + 1] <= time + 1e-6:
            i += 1
        part = (time - at[i]) / (at[i + 1] - at[i])
        order.append(GRID * i + round(part * GRID))
        # Where the clip is slower than the movement should be, the web file goes through it faster.
        here = (kept[i] + part * (kept[i + 1] - kept[i])) / 24
        shows.append(here)
        time += STEP * next((speed for a, b, speed in cut.get("pace", []) if a <= here < b), 1)
    # The last drawing of a loop is its first one again.
    if not loop:
        order.append(GRID * (len(kept) - 1))
        shows.append(kept[-1] / 24)
    return [smooth / f"{n + 1:05d}.png" for n in order], shows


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
    # The green light of the ground on her edge. Green stays below the middle of red and blue there, or the ink
    # of red hair turns olive. The yellow of a star or a flower has more of it by nature.
    lit = around(ground_g | (green > 0.3), 15)
    low, high = np.minimum(colour[..., 0], colour[..., 2]), np.maximum(colour[..., 0], colour[..., 2])
    yellow = (colour[..., 2] > 0.72) & (colour[..., 1] > 0.55) & (colour[..., 0] < 0.6)
    most = np.where(yellow, colour[..., 1], low + 0.47 * (high - low) + 0.01)
    colour[..., 1] = np.where(lit, np.minimum(colour[..., 1], most), colour[..., 1])
    if pink < 0.1:
        # The same for the magenta of the block, on a character who has none.
        near = around(ground_m, 11)
        for c in (0, 2):
            other = colour[..., 1] + 0.12 if c == 0 else np.inf
            colour[..., c] = np.where(near & (magenta > 0.05), np.minimum(colour[..., c], other), colour[..., c])
    return np.dstack([np.clip(colour, 0, 1), alpha])


def cut_out(bgr: np.ndarray, pink: float) -> np.ndarray:
    """The matte of the part of the picture where she is. The rest is ground."""
    small = cv2.resize(bgr, None, fx=0.25, fy=0.25, interpolation=cv2.INTER_AREA).astype(np.int16)
    b, g, r = small[..., 0], small[..., 1], small[..., 2]
    hers = ((g - np.maximum(r, b) < 170) & (np.minimum(r, b) - g < 170)).astype(np.uint8)
    hers = cv2.morphologyEx(hers, cv2.MORPH_OPEN, np.ones((2, 2), np.uint8))
    ys, xs = np.flatnonzero(hers.any(1)), np.flatnonzero(hers.any(0))
    y0, y1 = max(0, int(ys[0]) * 4 - 32), min(bgr.shape[0], int(ys[-1]) * 4 + 36)
    x0, x1 = max(0, int(xs[0]) * 4 - 32), min(bgr.shape[1], int(xs[-1]) * 4 + 36)
    whole = np.zeros((*bgr.shape[:2], 4), np.float32)
    whole[y0:y1, x0:x1] = matte(bgr[y0:y1, x0:x1], pink)
    return whole


def block_edge(bgr: np.ndarray, row: int, side: str) -> float:
    """Where the upright edge of the block is on a row, in pixels."""
    line = bgr[row - 3 : row + 3].astype(np.float32).mean(0) / 255
    magenta = np.minimum(line[:, 0], line[:, 2]) - line[:, 1]
    # Lilac hair has some magenta too, so this asks for a lot of it.
    hits = np.flatnonzero(magenta > 0.6)
    return float(hits[-1] + 1 if side == "right" else hits[0]) if len(hits) else 0.0


def card_box(bgr: np.ndarray, floor: int) -> list[float]:
    """Left, top, right and bottom of the magenta card above the ledge. Hands cover some of its edge, so each
    side is where most of the rows or columns of the card end."""
    f = bgr.astype(np.float32) / 255
    pink = (np.minimum(f[..., 0], f[..., 2]) - f[..., 1] > 0.6)[: floor - 5]
    pink = cv2.morphologyEx(pink.astype(np.uint8), cv2.MORPH_OPEN, np.ones((7, 7), np.uint8))
    count, labels, stats, _ = cv2.connectedComponentsWithStats(pink)
    if count < 2:
        return [0, 0, 0, 0]
    mine = labels == 1 + int(np.argmax(stats[1:, cv2.CC_STAT_AREA]))
    rows, columns = np.flatnonzero(mine.sum(1) > 4), np.flatnonzero(mine.sum(0) > 4)
    left = np.percentile([np.flatnonzero(mine[y])[0] for y in rows], 12)
    right = np.percentile([np.flatnonzero(mine[y])[-1] + 1 for y in rows], 88)
    top = np.percentile([np.flatnonzero(mine[:, x])[0] for x in columns], 12)
    low = np.percentile([np.flatnonzero(mine[:, x])[-1] + 1 for x in columns], 88)
    return [float(left), float(top), float(right), float(floor if low >= floor - 7 else low)]


def smooth(values: list[float], width: float) -> np.ndarray:
    """The values with their noise taken out, both ends kept."""
    v = np.asarray(values, np.float64)
    r = int(width * 3)
    weights = np.exp(-0.5 * (np.arange(-r, r + 1) / width) ** 2)
    padded = np.concatenate([2 * v[0] - v[r:0:-1], v, 2 * v[-1] - v[-2 : -r - 2 : -1]])
    return np.convolve(padded, weights / weights.sum(), "valid")


def middle(cut: np.ndarray) -> float:
    """The middle of her head and body. The ends of the hair count little."""
    a = cut[..., 3]
    across = np.arange(a.shape[1])
    first = (a.sum(0) * across).sum() / max(1e-6, a.sum())
    near = np.exp(-(((across - first) / (0.12 * a.shape[1])) ** 2))
    weight = a.sum(0) * near
    return float((weight * across).sum() / max(1e-6, weight.sum()))


def thumb(cut: np.ndarray, x: float) -> np.ndarray:
    """A small picture around her, to compare two phases."""
    h, w = cut.shape[:2]
    m = np.float32([[1, 0, w / 2 - x], [0, 1, 0]])
    flat = np.dstack([cut[..., :3] * cut[..., 3:], cut[..., 3]])
    return cv2.resize(cv2.warpAffine(flat, m, (w, h)), None, fx=0.2, fy=0.2, interpolation=cv2.INTER_AREA)


def find_loop(cuts: list[np.ndarray], path: np.ndarray, take: dict, lo: int, hi: int) -> tuple[int, int, float]:
    """The two pictures of a phrase that look the same, with the same movement around them, and how far she
    travels from one to the other."""
    least, most = (round(s * FPS) for s in take["cycle"])
    small = {i: thumb(cuts[i], path[i]) for i in range(lo - 3, min(hi + 4, len(cuts)))}

    def far(a: int, b: int) -> float:
        return float(np.mean([np.sqrt(((small[a + k] - small[b + k]) ** 2).mean()) for k in (-3, 0, 3)]))

    pairs = [(far(a, b), a, b) for a in range(lo, hi) for b in range(a + least, min(a + most, hi) + 1)]
    _, a, b = min(pairs)
    if not take.get("travel"):
        return a, b, 0.0
    # Pixel by pixel: where the second picture lies on the first.
    def at(dx: int) -> float:
        m = np.float32([[1, 0, -dx], [0, 1, 0]])
        moved = cv2.warpAffine(cuts[b][..., 3], m, cuts[b].shape[1::-1])
        return float(np.abs(moved - cuts[a][..., 3]).mean())

    guess = round(path[b] - path[a])
    return a, b, float(min(range(guess - 12, guess + 13), key=at))


def write(name: str, cuts: list[np.ndarray], left: list[int], box: tuple[int, int, int], scale: float, scrub: bool, out: Path, still: bool = False) -> dict:
    """One web file. `left` is the first column of each picture, `box` the first row, the width and the height."""
    y0, w, h = box
    wide, tall = round(w * scale / 2) * 2, round(h * scale / 2) * 2

    def part(i: int) -> np.ndarray:
        x = left[i]
        padded = cv2.copyMakeBorder(cuts[i][y0 : y0 + h], 0, max(0, y0 + h - cuts[i].shape[0]), max(0, -x), max(0, x + w - cuts[i].shape[1]), cv2.BORDER_CONSTANT)
        return padded[:, max(0, x) : max(0, x) + w]

    if still:
        first = part(0)
        flat = cv2.resize(np.dstack([first[..., :3] * first[..., 3:], first[..., 3]]), (wide, tall), interpolation=cv2.INTER_AREA)
        flat[..., :3] = np.where(flat[..., 3:] > 0.004, flat[..., :3] / np.maximum(flat[..., 3:], 0.004), 0)
        cv2.imwrite(str(out / f"{name}.webp"), (np.clip(flat, 0, 1) * 255).round().astype(np.uint8), [cv2.IMWRITE_WEBP_QUALITY, 86])
    command = ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgr24", "-s", f"{wide}x{2 * tall}", "-r", str(FPS), "-i", "-"]
    command += ["-c:v", "libx264", "-preset", "slow", "-crf", "28" if scrub else "25", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-g", "1" if scrub else "60", "-bf", "0" if scrub else "3", str(out / f"{name}.mp4")]
    pipe = subprocess.Popen(command, stdin=subprocess.PIPE)
    for i in range(len(cuts)):
        c = part(i)
        colour, alpha = (cv2.resize(p, (wide, tall), interpolation=cv2.INTER_AREA) for p in (c[..., :3] * c[..., 3:], c[..., 3]))
        pipe.stdin.write((np.vstack([colour, np.repeat(alpha[..., None], 3, 2)]) * 255).round().astype(np.uint8).tobytes())
    pipe.stdin.close()
    if pipe.wait():
        raise SystemExit(f"{name}: ffmpeg failed")
    return {"width": wide, "height": tall, "frames": len(cuts)}


def build(name: str, take: dict, root: Path, rife: Path, out: Path) -> dict[str, dict]:
    kind = take["kind"]
    # The interpolated pictures stay in the temp folder, so a second run with another matte is quick.
    work = Path(tempfile.gettempdir()) / "takes" / name
    files, shows = frames_of(root / take["file"], rife, work, kind == "loop" or (kind == "scrub" and take.get("round", False)), take.get("cut", {}))
    sweep = [next(i for i, at in enumerate(shows) if at >= t - 1e-6) for t in take.get("sweep", [])]
    if sweep:
        # Only the turn of the head is of use: the way to it and back would make the file twice as large.
        files, sweep = files[sweep[0] : sweep[2] + 1], [i - sweep[0] for i in sweep]
    frames = [cv2.imread(str(f)) for f in files]
    cv2.setNumThreads(2)
    cuts = [cut_out(f, 0.28 if "gemini" in name else 0.06) for f in frames]
    height, width = cuts[0].shape[:2]
    k = take.get("scale", 1)
    anchor = take["anchor"]
    air = None
    if take.get("air"):
        # The page moves her through the air, so the file has her soles on the edge in every picture.
        near = slice(max(0, int(anchor[0]) - 90), int(anchor[0]) + 90)
        up = [max(0, anchor[1] - 1 - int(np.flatnonzero((c[:, near, 3] > 0.5).any(1))[-1])) for c in cuts]
        off = [i for i, y in enumerate(up) if y > 7]
        air = [round(off[0] / FPS, 3), round((off[-1] + 1) / FPS, 3)]
        cuts = [cv2.warpAffine(c, np.float32([[1, 0, 0], [0, 1, y]]), (width, height)) if y > 1 else c for c, y in zip(cuts, up)]
    travel = bool(take.get("travel"))
    path = smooth([middle(c) for c in cuts], 4) if travel else np.full(len(cuts), float(anchor[0]))
    # The file follows her in whole pixels, and `path` has the same numbers, so her feet stay where they are.
    shift = [round(x - path[0]) for x in path]
    seen = np.zeros((height, width * 3), bool)
    for c, s in zip(cuts, shift):
        seen[:, width - s : 2 * width - s] |= c[..., 3] > 0.1
    ys, xs = np.flatnonzero(seen.any(1)), np.flatnonzero(seen.any(0)) - width
    x0, x1, y0, y1 = int(xs[0]) - PAD, int(xs[-1]) + PAD, max(0, int(ys[0]) - PAD), min(height, int(ys[-1]) + PAD)
    box = (y0, (x1 - x0) // 2 * 2, (y1 - y0) // 2 * 2)
    left = [x0 + s for s in shift]
    base = {"unit": round(take["tall"] * k, 1), "anchor": [round((anchor[0] - x0) * k, 1), round((anchor[1] - y0) * k, 1)]}
    scrub = kind == "scrub"

    def rounded(values) -> list[float]:
        return [round(float(v) * k, 1) for v in values]

    if kind == "phrase":
        lo, hi = (next((i for i, at in enumerate(shows) if at >= t), len(cuts) - 1) for t in take["window"])
        a, b, cycle = find_loop(cuts, path, take, lo, hi)
        print(f"  {name}: the loop is {shows[a]:.2f} s to {shows[b]:.2f} s of the clip")
        # The seam of the loop is soft: its last pictures go over into those before its first one.
        soft = 6
        ring = [c for c in cuts[a:b]]
        ring_left = left[a:b]
        for m in range(soft):
            j, i = b - soft + m, a - soft + m
            t = (m + 1) / (soft + 1)
            move = np.float32([[1, 0, cycle], [0, 1, 0]])
            other = cv2.warpAffine(np.dstack([cuts[i][..., :3] * cuts[i][..., 3:], cuts[i][..., 3]]), move, (width, height))
            mine = np.dstack([cuts[j][..., :3] * cuts[j][..., 3:], cuts[j][..., 3]])
            both = mine * (1 - t) + other * t
            both[..., :3] = np.where(both[..., 3:] > 0.004, both[..., :3] / np.maximum(both[..., 3:], 0.004), 0)
            ring[b - a - soft + m] = both
        # A short cycle comes several times in its file, so the player goes back to the start less often.
        times = max(1, round(1.6 * FPS / (b - a)))
        parts = {
            f"{name}-in": write(f"{name}-in", cuts[:a], left[:a], box, k, False, out),
            name: write(name, ring * times, ring_left * times, box, k, False, out),
            f"{name}-out": write(f"{name}-out", cuts[b:], left[b:], box, k, False, out),
        }
        for part, made in parts.items():
            made |= {"loop": part == name, **base}
        if travel:
            here = [s for s in shift]
            parts[f"{name}-in"]["path"] = rounded(here[: a + 1])
            parts[name]["path"] = rounded([x - here[a] + n * cycle for n in range(times) for x in here[a:b]] + [times * cycle])
            parts[f"{name}-out"]["path"] = rounded([x - here[b] for x in here[b:]])
        # The loop can be left after each cycle.
        parts[name]["cycle"] = b - a
        if "row" in take:
            at = smooth([block_edge(f, take["row"], take.get("side", "left")) - p - anchor[0] for f, p in zip(frames, shift)], 2)
            for part, span in ((f"{name}-in", at[:a]), (name, np.tile(at[a:b], times)), (f"{name}-out", at[b:])):
                parts[part]["bar"] = rounded(span[::2])
        return parts

    made = write(name, cuts, left, box, k, scrub, out, take.get("still", False)) | {"loop": kind == "loop", **base}
    if travel:
        made["path"] = rounded(shift)
    if "row" in take:
        edges = [block_edge(f, take["row"], take.get("side", "right")) for f in frames]
        made["edge"] = rounded([x - edges[0] for x in edges[::2]])
    if air:
        made["air"] = air
    if sweep:
        made["sweep"] = [round(i / FPS, 3) for i in sweep]
    if take.get("card"):
        boxes = np.array([card_box(f, anchor[1]) for f in frames])
        flat = np.stack([smooth(boxes[:, i], 1.6) for i in range(4)], 1)
        made["card"] = [rounded([l - anchor[0], t - anchor[1], r - anchor[0], b - anchor[1]]) for l, t, r, b in flat[::2]]
    if "cast" in take:
        made["cast"] = {who: round((x - anchor[0]) * k, 1) for who, x in take["cast"].items()}
    if "ends" in take:
        made["ends"] = {who: round((x - anchor[0]) * k, 1) for who, x in take["ends"].items()}
    return {name: made}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--takes", type=Path, required=True)
    parser.add_argument("--rife", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=WEB / "public/media/cast/takes")
    parser.add_argument("--gen", type=Path, default=WEB / "src/lib/cast/takes.gen.ts")
    parser.add_argument("names", nargs="*")
    args = parser.parse_args()
    if not shutil.which("ffmpeg"):
        raise SystemExit("ffmpeg is not installed")
    root = args.takes.parent
    takes = json.loads(args.takes.read_text())
    names = args.names or [n for n in takes if (root / takes[n]["file"]).exists()]
    args.out.mkdir(parents=True, exist_ok=True)
    known = args.out / "takes.json"
    made = json.loads(known.read_text()) if known.exists() else {}
    count = len(names)
    with ProcessPoolExecutor(10) as pool:
        for result in pool.map(build, names, [takes[n] for n in names], [root] * count, [args.rife] * count, [args.out] * count):
            for name, take in result.items():
                made[name] = take
                print(name, {k: v for k, v in take.items() if k not in ("edge", "path", "card")}, (args.out / f"{name}.mp4").stat().st_size // 1024, "KB", flush=True)
    # A take that is no longer in the list goes, with its files.
    parts = {part for n in takes for part in (n, f"{n}-in", f"{n}-out")}
    for name in [n for n in made if n not in parts]:
        del made[name]
        for file in args.out.glob(f"{name}.*"):
            file.unlink()
    known.write_text(json.dumps(made, sort_keys=True) + "\n")
    rows = "\n".join(f"  '{n}': {json.dumps(made[n])}," for n in sorted(made))
    args.gen.write_text(
        "/** Generated by `scripts/build-takes.py`. The takes under `/media/cast/takes`. All sizes are pixels of the take. */\n"
        f"export const FPS = {FPS};\n\n"
        "/**\n * `anchor` is the point of the take that stands on the page: the middle of the edge that she touches.\n"
        " * `unit` is how tall she stands. `path` is how far she has moved from her start, for each picture. `cycle` is\n"
        " * the length in pictures of one round of a loop. `air` is when her feet leave the edge and when they are back,\n"
        " * in seconds. `edge` is how far a pushed block has moved, `bar` how far a bar that she pushes is from her, and `card` the left, top, right and bottom of a\n"
        " * carried one from the anchor, for every second picture. `sweep` is when a head looks to the left, to the front\n * and to the right, in seconds. `cast` and `ends` are where the characters of a shared\n"
        " * take stand at its start and at its end.\n */\n"
        f"export const TAKES = {{\n{rows}\n}} as const;\n\nexport type TakeId = keyof typeof TAKES;\n"
    )


if __name__ == "__main__":
    main()
