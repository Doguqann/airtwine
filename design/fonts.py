# Android cannot read woff2 and needs one file per weight.
import sys
from pathlib import Path
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.merge import Merger
src, tmp, out = map(Path, sys.argv[1:])
for name, weight in (("regular", 400), ("medium", 500), ("semibold", 600), ("bold", 700)):
    parts = []
    for part in ("latin", "latin-ext"):
        font = instantiateVariableFont(TTFont(src / f"figtree-{part}-wght-normal.woff2"), {"wght": weight})
        font.flavor = None
        path = tmp / f"{part}-{weight}.ttf"
        font.save(path); parts.append(str(path))
    font = Merger().merge(parts)
    path = out / f"figtree_{name}.ttf"
    font.save(path)
    have = TTFont(path).getBestCmap()
    print(path.name, path.stat().st_size, [c for c in "aşğıİçöüÇĞ%’…€" if ord(c) not in have])
