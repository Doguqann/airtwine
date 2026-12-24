"""Turns tokens.json and the icons into files for the computer and the phone.

Run it after changing anything in this folder: python design/build.py
"""
import json, re
from pathlib import Path

HERE = Path(__file__).parent
ROOT = HERE.parent
WEB = ROOT / "windows/ui"
ANDROID = ROOT / "android/app/src/main"
NOTE = "Made by design/build.py, do not edit."

tokens = json.loads((HERE / "tokens.json").read_text("utf8"))
kebab = lambda name: re.sub(r"[A-Z]", lambda m: "-" + m[0].lower(), name)


def luminance(color):
    parts = [int(color[i : i + 2], 16) / 255 for i in (1, 3, 5)]
    r, g, b = (c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in parts)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def check_contrast():
    pairs = [(t, g) for t in ("text", "text2", "text3", "accentText") for g in ("window", "panel", "field", "raised")]
    pairs += [("onAccent", "accent"), ("onOwn", "own")]
    for text, ground in pairs:
        for theme in (0, 1):
            a, b = sorted((luminance(tokens["colors"][n][theme]) for n in (text, ground)), reverse=True)
            ratio = (a + 0.05) / (b + 0.05)
            assert ratio >= 4.5, f"{text} on {ground}: {ratio:.2f}, theme {theme}"
    # Pictures need less than words.
    for name, color in tokens["tiles"].items():
        for theme in (0, 1):
            a, b = sorted((luminance(color[theme]), luminance(tokens["colors"]["raised"][theme])), reverse=True)
            assert (a + 0.05) / (b + 0.05) >= 3, f"{name}, theme {theme}"


def web():
    block = lambda theme: "".join(f"--{kebab(n)}:{c[theme]};" for n, c in tokens["colors"].items()) + "".join(
        f"--tile-{n}:{c[theme]};" for n, c in tokens["tiles"].items()
    )
    radius = "".join(f"--r-{n}:{v}px;" for n, v in tokens["radius"].items())
    css = f"/* {NOTE} */\n:root{{{block(0)}{radius}color-scheme:dark}}\n"
    css += f":root[data-theme=light]{{{block(1)}color-scheme:light}}\n"
    css += f"@media(prefers-color-scheme:light){{:root[data-theme=system]{{{block(1)}color-scheme:light}}}}\n"
    (WEB / "theme.css").write_text(css, "utf8", newline="\n")
    icons = {p.stem: re.findall(r'<path d="([^"]+)"', p.read_text("utf8")) for p in sorted((HERE / "icons").glob("*.svg"))}
    assert all(len(d) == 1 for d in icons.values()), [n for n, d in icons.items() if len(d) != 1]
    lines = ",\n".join(f'"{n}":"{d[0]}"' for n, d in icons.items())
    (WEB / "icons.js").write_text(f"// {NOTE}\nexport const ICONS = {{\n{lines}\n}};\n", "utf8", newline="\n")


def android():
    if not ANDROID.exists():
        return
    argb = lambda c: "0xFF" + c[1:].upper()
    fields = "".join(f"    val {n}: Color,\n" for n in tokens["colors"])
    theme = lambda t: "".join(f"    {n} = Color({argb(c[t])}),\n" for n, c in tokens["colors"].items())
    radius = "".join(f"    val {n} = {v}.dp\n" for n, v in tokens["radius"].items())
    tiles = "".join(f'    "{n}" to (Color({argb(d)}) to Color({argb(l)})),\n' for n, (d, l) in tokens["tiles"].items())
    code = (
        f"// {NOTE}\npackage io.github.airtwine.ui\n\n"
        "import androidx.compose.ui.graphics.Color\nimport androidx.compose.ui.unit.dp\n\n"
        f"data class Colors(\n{fields})\n\nval DarkColors = Colors(\n{theme(0)})\n\nval LightColors = Colors(\n{theme(1)})\n\n"
        f"object Radius {{\n{radius}}}\n\n"
        "/** The colours of the buttons by their names: dark, light. */\n"
        f"val TileColors = mapOf(\n{tiles})\n"
    )
    (ANDROID / "java/io/github/airtwine/ui/Tokens.kt").write_text(code, "utf8", newline="\n")
    folder = ANDROID / "res/drawable"
    folder.mkdir(parents=True, exist_ok=True)
    values = "".join(f'    <color name="{n}">{tokens["colors"][n][0]}</color>\n' for n in ("window", "accent"))
    (ANDROID / "res/values/colors.xml").write_text(f"<!-- {NOTE} -->\n<resources>\n{values}</resources>\n", "utf8", newline="\n")
    front = re.search(r'<path d="([^"]+)"', (HERE / "icons/devices-fill.svg").read_text("utf8"))[1]
    # Launchers show the middle 72 of these 108 units, cut to any shape.
    (folder / "launcher_front.xml").write_text(
        f'<!-- {NOTE} -->\n<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="108dp" '
        'android:height="108dp" android:viewportWidth="108" android:viewportHeight="108">\n'
        '    <group android:scaleX="0.18" android:scaleY="0.18" android:translateX="30.96" android:translateY="30.96">\n'
        f'        <path android:fillColor="{tokens["colors"]["onAccent"][0]}" android:pathData="{front}" />\n    </group>\n</vector>\n',
        "utf8", newline="\n",
    )
    source = "".join(p.read_text("utf8") for p in (ANDROID / "java").rglob("*.kt")) + (ANDROID / "AndroidManifest.xml").read_text("utf8")
    for svg in (HERE / "icons").glob("*.svg"):
        name = "ic_" + svg.stem.replace("-", "_")
        target = folder / f"{name}.xml"
        if not re.search(rf"\b{name}\b", source):
            target.unlink(missing_ok=True)
            continue
        path = re.search(r'<path d="([^"]+)"', svg.read_text("utf8"))[1]
        target.write_text(
            f'<!-- {NOTE} -->\n<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="24dp" '
            'android:height="24dp" android:viewportWidth="256" android:viewportHeight="256">\n'
            f'    <path android:fillColor="#FFFFFFFF" android:pathData="{path}" />\n</vector>\n',
            "utf8", newline="\n",
        )


check_contrast()
web()
android()
print("tamam")
