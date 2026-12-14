#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools[woff]==4.60.2"]
# ///
"""Cut the site's web fonts and write `src/styles/fonts.css`.

A MANUAL STEP, NOT PART OF THE BUILD. Output is committed: `public/fonts/*.woff2`, `fonts.css`
and the preload links that name the files (`src/layouts/*.astro`, `src/pages/*/index.astro`).

    npm run fonts                         # cut the fonts
    npm run build && npm run fonts:check  # verify only; writes nothing

RERUN IT when CSS turns on an OpenType feature, when a source font changes, or when `--check`
fails. `--check` fails when a shipped file lacks a character its base file has, or when
`fonts.css` or a preload link no longer matches the shipped files. It also names each character
the built site uses that a TTF has and its base file lacks: those render in the fallback face
today, and drawing them in the web font means a new base file (a visible change).

Sources, in `scripts/fonts/` (all OFL-1.1, no Reserved Font Name; licences beside them):
- `font-*.ttf`: the full upstream variable fonts. The metric overrides of the fallback faces
  are read from them.
- `*-base.woff2`: the files the site rendered with before this script cut them (Bricolage with
  `wdth` pinned at 92 and `wght` limited to 400-800, the others with `wght` limited to 400-700,
  by harfbuzz). They are the source of every glyph: harfbuzz's instancer rounds deltas and
  kerning differently between versions, so a new cut from the TTFs would move pixels.

Each output keeps every character of its base file: the app shows user-typed text in all three
faces (Turbo previews let a deck pick any of them), so coverage cannot follow the copy. Only
the OpenType features browsers apply by default and `tnum` (`tabular-nums`) stay, with the
glyphs they reach. Axes, hinting (`prep`, `gasp`), glyph names, metrics and font bounds stay as
in the base files. Each family stays one file: Chrome does not kern across two files, so a
core/extended split would change text that mixes ASCII and accented letters. File names carry
a content hash, because `/fonts/*` is cached as immutable.
"""

import argparse
import hashlib
import html
import io
import re
import sys
import unicodedata
from dataclasses import dataclass
from decimal import ROUND_HALF_UP, Decimal
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

WEB = Path(__file__).resolve().parent.parent
SRC = WEB / "scripts/fonts"
OUT = WEB / "public/fonts"
CSS = WEB / "src/styles/fonts.css"

# What Chrome applies by default for Latin, plus `tnum`, which `font-variant-numeric:
# tabular-nums` turns on (`.lt-num`, `.lt-mono`, the trends table). Nothing turns on another.
FEATURES = ["ccmp", "locl", "mark", "mkmk", "kern", "liga", "clig", "calt", "rlig", "rclt", "rvrn", "curs", "tnum"]  # fmt: skip

# Files that preload a font. The script rewrites the file name in each `/fonts/<stem>...woff2`.
PRELOADERS = ["src/layouts/Base.astro", "src/layouts/App.astro", "src/pages/review/index.astro", "src/pages/report/index.astro"]  # fmt: skip


class Fail(Exception):
    pass


@dataclass(frozen=True)
class Face:
    family: str
    fallback_family: str
    ttf: str
    stem: str  # base file `<stem>-base.woff2`, output `<stem>.<hash>.woff2`
    weight: str
    stretch: str
    locals: tuple[str, ...]
    size_adjust: float
    note: str


# How each `size_adjust` was measured (out of band; no rasteriser here).
#
# `size-adjust` keeps line breaks the same before and after the webfont loads; the ascent and
# descent overrides already fix line height. The substituted faces are Arial-metric.
#
#   corpus     the built site's 241 `<h1>` strings (display) and 6,392 paragraphs (body)
#   reference  Liberation Sans Regular / Bold
#   tool       FreeType via Pillow, advances summed at 1000 upem
#
#   Bricolage @ opsz 48 / wdth 92 / wght 700 vs Arial Bold      ratio 0.9061
#   Schibsted @ wght 400                     vs Arial Regular   ratio 1.0442
#   JetBrains @ wght 400                     vs Liberation Mono ratio 0.9998
#
# Bricolage's advance varies with optical size (0.9489 at opsz 12 to 0.8410 at opsz 88), so its
# value (90.55%) is the one that minimised reflow over all `<h1>` and `<h2>` strings at 390px and
# 1440px. Mobile h1 reflow fell from 29.0% to 1.7%; body paragraphs from 10.8% to 0.9%.
#
# Re-derive if a source font changes (see the sha256s in the generated CSS).
FACES = [
    Face(
        family="Bricolage Grotesque",
        fallback_family="Bricolage Fallback",
        ttf="font-BricolageGrotesque.ttf",
        stem="bricolage",
        weight="400 800",
        stretch="100%",
        # The local faces a browser is most likely to actually have, ordered so the closest
        # grotesque wins. These are substituted for the ~200ms before the woff2 lands.
        locals=("Helvetica Neue", "Arial", "Liberation Sans", "Roboto"),
        size_adjust=0.9055,
        # Optical size is kept in full: the face serves 13px labels and 88px heroes, and the axis
        # has one master at each end. Width is pinned at 92 (`--lt-wdth-tight`, the only width the
        # site sets; the TTF's axis range is 75-100).
        note="Display. Optical size is kept in full; weight is clamped and width is pinned to the "
        "single value theme.css sets (wdth 92).",
    ),
    Face(
        family="Schibsted Grotesk",
        fallback_family="Schibsted Fallback",
        ttf="font-SchibstedGrotesk.ttf",
        stem="schibsted",
        weight="400 700",
        stretch="100%",
        locals=("Helvetica Neue", "Arial", "Liberation Sans", "Roboto"),
        size_adjust=1.0442,
        # Commissioned for a newspaper, so it is built for long text at small sizes and has the
        # tall x-height the 13px label step needs. It replaced Instrument Sans, which the
        # Impeccable detector flags as a saturated face: the point of not shipping Inter is lost
        # if the replacement is the next face every generated interface reaches for.
        note="Body. Newspaper-commissioned grotesk, built for long text at small sizes.",
    ),
    Face(
        family="JetBrains Mono",
        fallback_family="JetBrains Fallback",
        ttf="font-JetBrainsMono.ttf",
        stem="jetbrains",
        weight="400 700",
        stretch="100%",
        locals=("SF Mono", "Menlo", "Consolas", "Liberation Mono", "DejaVu Sans Mono"),
        # A monospace face's advance is one number by construction, and JetBrains Mono's is 600
        # units against Liberation Mono's 600.1 and SF Mono's 600, the two most likely
        # substitutes. There is nothing to correct, and 1 is stated rather than the field
        # omitted so every face has made the decision.
        size_adjust=1,
        note='Data only: API keys, credit counts, durations, JSON, curl. Never a costume for "technical".',
    ),
]


# ------------------------------------------------------------------ helpers


def cmap(font: TTFont) -> set[int]:
    return set(font.getBestCmap())


def char_list(cps) -> str:
    return " ".join(f"U+{cp:04X} {chr(cp)}" for cp in sorted(cps))


def css_range(codepoints: set[int]) -> str:
    parts, cps = [], sorted(codepoints)
    i = 0
    while i < len(cps):
        j = i
        while j + 1 < len(cps) and cps[j + 1] == cps[j] + 1:
            j += 1
        parts.append(f"U+{cps[i]:04X}" if i == j else f"U+{cps[i]:04X}-{cps[j]:04X}")
        i = j + 1
    return ", ".join(parts)


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def used_chars(dist: Path) -> set[int]:
    """Every character above ASCII in the built pages, scripts and styles.

    Attributes and scripts count too: React islands carry their text in props, the app renders
    from the bundles, and CSS `content:` draws characters. Format characters (BOM, joiners) draw
    nothing.
    """
    files = [p for ext in ("html", "js", "css") for p in dist.rglob(f"*.{ext}")]
    if not any(p.suffix == ".html" for p in files):
        raise Fail(f"no built pages under {dist}: run `npm run build` first")
    found: set[int] = set()
    for path in files:
        text = path.read_text(encoding="utf-8", errors="ignore")
        if path.suffix == ".html":
            text = html.unescape(text)
        found.update(ord(ch) for ch in text if ord(ch) > 0x7E and unicodedata.category(ch) != "Cf")
    return found


def to_fixed(value: float, digits: int) -> str:
    """JavaScript's `Number.prototype.toFixed`, which the old Node script used."""
    return str(Decimal(value).quantize(Decimal(1).scaleb(-digits), rounding=ROUND_HALF_UP))


def overrides(face: Face) -> dict[str, str]:
    """The fallback percentages, from `hhea` over the font's unitsPerEm and over `size-adjust`
    (the descriptor scales the em the overrides resolve against)."""
    font = TTFont(SRC / face.ttf, lazy=True)
    upem, hhea = font["head"].unitsPerEm, font["hhea"]

    def pct(v: int) -> str:
        return to_fixed(abs(v) / upem / face.size_adjust * 100, 2) + "%"

    return {
        "upem": str(upem),
        "hhea": f"asc {hhea.ascent}, desc {hhea.descent}, gap {hhea.lineGap}",
        "size": to_fixed(face.size_adjust * 100, 2) + "%",
        "ascent": pct(hhea.ascent),
        "descent": pct(hhea.descent),
        "gap": pct(hhea.lineGap),
    }


# ---------------------------------------------------------------------- cut


def base(face: Face) -> Path:
    return SRC / f"{face.stem}-base.woff2"


def coverage(face: Face) -> set[int]:
    return cmap(TTFont(base(face), lazy=True))


def zero_dangling_advances(font: TTFont) -> None:
    """Point each HVAR entry that names a missing item at an all-zero item.

    harfbuzz wrote the Schibsted base with 90 HVAR items and an advance map that names one item
    per glyph, so 228 glyphs name items that do not exist. A renderer reads those as no
    variation (their advances stay at the default weight's); fontTools cannot subset them. An
    explicit zero item means the same and subsets.
    """
    if "HVAR" not in font:
        return
    hvar = font["HVAR"].table
    counts = [data.ItemCount for data in hvar.VarStore.VarData]
    mapping = hvar.AdvWidthMap.mapping
    dangling = [g for g, i in mapping.items() if i >> 16 >= len(counts) or i & 0xFFFF >= counts[i >> 16]]
    if not dangling:
        return
    data = hvar.VarStore.VarData[0]
    data.Item.append([0] * len(data.VarRegionIndex))
    data.ItemCount = len(data.Item)
    for g in dangling:
        mapping[g] = data.ItemCount - 1


def cut(face: Face, codepoints: set[int]) -> bytes:
    # recalcBBoxes=False: Chrome on macOS draws a glyph with other pixels when the font's
    # bounding box shrinks to the subset's glyphs. recalcTimestamp=False: same input, same bytes.
    font = TTFont(base(face), recalcBBoxes=False, recalcTimestamp=False)
    zero_dangling_advances(font)
    # The subsetter would also keep the bidi mirror of a character (› brings ‹).
    for table in font["cmap"].tables:
        if table.format != 14:
            table.cmap = {u: g for u, g in table.cmap.items() if u in codepoints}
    options = subset.Options()
    options.layout_features = FEATURES
    options.hinting = True
    options.notdef_outline = True
    # The base files have no glyph names (post format 3); Chrome on macOS draws TrueType glyphs
    # with other pixels with and without them, so each output keeps what its base has.
    options.glyph_names = font["post"].formatType == 2
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.name_legacy = True
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=codepoints)
    subsetter.subset(font)
    font.flavor = "woff2"
    buf = io.BytesIO()
    font.save(buf)
    return buf.getvalue()


def verify(face: Face, codepoints: set[int], data: bytes) -> None:
    """Check the bytes that ship against the base file: font tools drop things."""
    old, new = TTFont(base(face)), TTFont(io.BytesIO(data))
    errors = []
    if (got := cmap(new)) != codepoints:
        errors.append(f"cmap lacks {char_list(codepoints - got)}, has extra {char_list(got - codepoints)}")
    for tag in ("prep", "gasp", "fvar", "avar", "STAT", "name", "head", "hhea"):
        if (tag in old) != (tag in new):
            errors.append(f"{tag} table {'dropped' if tag in old else 'added'}")
    axes = [(a.axisTag, a.minValue, a.defaultValue, a.maxValue) for a in old["fvar"].axes]
    if axes != [(a.axisTag, a.minValue, a.defaultValue, a.maxValue) for a in new["fvar"].axes]:
        errors.append("fvar axes changed")
    if old["prep"].compile(old) != new["prep"].compile(new):
        errors.append("prep changed")
    if old["post"].formatType != new["post"].formatType:
        errors.append(f"post format {new['post'].formatType}, base has {old['post'].formatType}")
    if old["OS/2"].usWeightClass != new["OS/2"].usWeightClass:
        errors.append("OS/2 weight class changed")
    for t, keys in (("head", ("xMin", "yMin", "xMax", "yMax", "unitsPerEm")), ("hhea", ("ascent", "descent", "lineGap"))):
        if any(getattr(old[t], k) != getattr(new[t], k) for k in keys):
            errors.append(f"{t} metrics or bounds changed")
    if {(n.nameID, n.toUnicode()) for n in old["name"].names} != {(n.nameID, n.toUnicode()) for n in new["name"].names}:
        errors.append("name records changed")
    for tag in ("GSUB", "GPOS"):
        if tag in new and new[tag].table.FeatureList:
            if extra := {r.FeatureTag for r in new[tag].table.FeatureList.FeatureRecord} - set(FEATURES):
                errors.append(f"{tag} keeps {sorted(extra)}")
    if errors:
        raise Fail(f"{face.stem}: " + "; ".join(errors))


# ---------------------------------------------------------------------- CSS


def stylesheet(shipped: dict[str, tuple[str, set[int]]]) -> str:
    provenance = "\n".join(
        f"    {p.name:<30} {p.stat().st_size:>8} bytes  sha256 {sha256(p)}"
        for face in FACES
        for p in (SRC / face.ttf, base(face))
    )
    measured = {face.stem: overrides(face) for face in FACES}
    metrics = "\n".join(
        f"    {face.family:<21} unitsPerEm {measured[face.stem]['upem']:>4}, hhea {measured[face.stem]['hhea']}"
        for face in FACES
    )
    real = "\n\n".join(
        f"""/* {face.note} */
@font-face {{
  font-family: '{face.family}';
  src: url('/fonts/{shipped[face.stem][0]}') format('woff2-variations'),
       url('/fonts/{shipped[face.stem][0]}') format('woff2');
  font-weight: {face.weight};
  font-stretch: {face.stretch};
  font-style: normal;
  font-display: swap;
  unicode-range: {css_range(shipped[face.stem][1])};
}}"""
        for face in FACES
    )
    fallbacks = "\n\n".join(
        f"""@font-face {{
  font-family: '{face.fallback_family}';
  src: {", ".join(f"local('{name}')" for name in face.locals)};
  size-adjust: {measured[face.stem]["size"]};
  ascent-override: {measured[face.stem]["ascent"]};
  descent-override: {measured[face.stem]["descent"]};
  line-gap-override: {measured[face.stem]["gap"]};
}}"""
        for face in FACES
    )
    return f"""/*
  GENERATED BY scripts/subset-fonts.py — DO NOT EDIT BY HAND.

  Run `npm run fonts` to regenerate. Every number below is measured from the font files in
  scripts/fonts/, not estimated and not copied from a blog post. That is the point of
  generating this file: the overrides are only correct for the exact bytes they were read
  from, and a hand-maintained copy goes stale the first time a face is updated.

  Provenance — source files, committed under scripts/fonts/, all OFL-1.1. The TTFs are the full
  fonts the metrics come from; the base files are the cuts the glyphs come from:

{provenance}

  Measured metrics:

{metrics}
*/

/* ── the real faces ─────────────────────────────────────────────────────── */

/* Each unicode-range is the file's own cmap. Any other character falls through to the fallback,
   as it did when the browser found no glyph for it in the file. */

{real}

/* ── metrics-matched fallbacks ──────────────────────────────────────────────

  These are not a fallback for a missing file. They are what the page is laid out in for the
  few hundred milliseconds before the woff2 arrives, which is why their vertical metrics are
  the real ones and why nothing on the page depends on the webfont having arrived.

  `ascent-override` and `descent-override` hold the line box; `size-adjust` holds the line
  BREAK, which is the half that actually shifts a page. Without it 29% of this site's `<h1>`
  strings wrapped to one more line in the substituted face than in the webfont at a 390px
  viewport, and every one of those swaps moved the whole page below the hero by 42px. The
  percentages, how they were measured and what they measurably fix are in the block above
  `FACES` in scripts/subset-fonts.py. Each ascent and descent is divided by its face's
  `size-adjust` because the descriptor scales the em they resolve against.
*/

{fallbacks}
"""


def preload_pattern(face: Face) -> re.Pattern[str]:
    return re.compile(rf"/fonts/{face.stem}(?:-subset|\.[0-9a-f]{{8}})\.woff2")


def preloads(shipped: dict[str, tuple[str, set[int]]]) -> dict[Path, str]:
    """Each preloading file with its links pointed at the shipped files."""
    out = {}
    for rel in PRELOADERS:
        path = WEB / rel
        text = path.read_text(encoding="utf-8")
        for face in FACES:
            text = preload_pattern(face).sub(f"/fonts/{shipped[face.stem][0]}", text)
        out[path] = text
    return out


# --------------------------------------------------------------------- main


def shipped_file(face: Face) -> Path:
    found = sorted(OUT.glob(f"{face.stem}.*.woff2"))
    if len(found) != 1:
        raise Fail(f"want one public/fonts/{face.stem}.<hash>.woff2, found {len(found)}")
    return found[0]


def check(used: set[int]) -> list[str]:
    failed: list[str] = []
    shipped: dict[str, tuple[str, set[int]]] = {}
    for face in FACES:
        try:
            path = shipped_file(face)
        except Fail as e:
            failed.append(str(e))
            continue
        have, want = cmap(TTFont(path, lazy=True)), coverage(face)
        if missing := want - have:
            in_use = missing & used
            failed.append(
                f"{path.name} lacks {char_list(missing)}, which {base(face).name} has"
                + (f"; the site uses {char_list(in_use)}" if in_use else "")
            )
        shipped[face.stem] = (path.name, have)
        if fallback := (used & cmap(TTFont(SRC / face.ttf, lazy=True))) - want:
            print(
                f"[fonts] note: {face.family} draws these in its fallback face, as before (the TTF "
                f"has them, {base(face).name} does not): {char_list(fallback)}"
            )
    if failed:
        return failed
    if CSS.read_text(encoding="utf-8") != stylesheet(shipped):
        failed.append(f"{CSS.relative_to(WEB)} differs from what the shipped fonts need")
    for path, text in preloads(shipped).items():
        if path.read_text(encoding="utf-8") != text:
            failed.append(f"{path.relative_to(WEB)} preloads a font file that is not shipped")
    return failed


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--check", action="store_true", help="verify the shipped outputs, write nothing")
    ap.add_argument("--dist", type=Path, default=WEB / "dist", help="built site (default: dist)")
    args = ap.parse_args()

    if args.check:
        if failed := check(used_chars(args.dist.resolve())):
            for message in failed:
                print(f"[fonts] FAIL {message}", file=sys.stderr)
            print("[fonts] rerun `npm run fonts` in apps/web", file=sys.stderr)
            sys.exit(1)
        print(f"[fonts] --check: the {len(FACES)} shipped fonts match their base files and fonts.css")
        return

    shipped: dict[str, tuple[str, set[int]]] = {}
    for face in FACES:
        codepoints = coverage(face)
        data = cut(face, codepoints)
        verify(face, codepoints, data)
        name = f"{face.stem}.{hashlib.sha256(data).hexdigest()[:8]}.woff2"
        (OUT / name).write_bytes(data)
        shipped[face.stem] = (name, codepoints)
        print(f"[fonts] {name:<26} {len(data):>6} B  {len(codepoints):>3} codepoints  (base {base(face).stat().st_size} B)")
    keep = {name for name, _ in shipped.values()}
    for old in OUT.glob("*.woff2"):
        if old.name not in keep:
            old.unlink()
            print(f"[fonts] removed public/fonts/{old.name}")
    CSS.write_text(stylesheet(shipped), encoding="utf-8")
    print(f"[fonts] wrote {CSS.relative_to(WEB)}")
    for path, text in preloads(shipped).items():
        if path.read_text(encoding="utf-8") != text:
            path.write_text(text, encoding="utf-8")
            print(f"[fonts] wrote {path.relative_to(WEB)}")


if __name__ == "__main__":
    try:
        main()
    except Fail as e:
        print(f"[fonts] FAIL {e}", file=sys.stderr)
        sys.exit(1)
