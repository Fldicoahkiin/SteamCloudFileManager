#!/usr/bin/env python3
"""Draws the app icon and writes every icon file in the repository.

Needs macOS with Icon Composer, and `brew install imagemagick`.
Usage: scripts/icon.py
"""

import json
import math
import struct
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
DOCUMENT = ASSETS / "steam_cloud.icon"
ICONS = ROOT / "desktop" / "src" / "ui" / "icons"
ICTOOL = "/Applications/Icon Composer.app/Contents/Executables/ictool"

# Drawn on 1024 points. The cloud: three lobes (center and radius) on a flat base.
LOBES = [(300, 556, 168), (530, 440, 232), (752, 566, 158)]
BASE = 724
# Steam's linkage: center and radius of its wheels, then the rings cut into them.
SCALE, SHIFT = 0.7, (193.6, 166.9)
FAR, JOINT, BIG = (81.8, 487.1, 70), (409.3, 621.6, 88), (612, 433, 150)
ROD = (79.5, 100)
RINGS = {FAR: (39.8, 51.7), JOINT: (49.8, 64.7), BIG: (87, 103)}
# How far down both sit on the plate, so that they look centered.
DOWN = 32

# The app's own window in its dark theme: `background` and `foreground` of desktop/theme.json.
PLATE = "#1b1c1e"
CLOUD = "#ececee"


def circle(x, y, r, hole=False):
    sweep = 0 if hole else 1
    return (
        f"M{x - r:.2f} {y:.2f}A{r:.2f} {r:.2f} 0 0 {sweep} {x + r:.2f} {y:.2f}"
        f"A{r:.2f} {r:.2f} 0 0 {sweep} {x - r:.2f} {y:.2f}Z"
    )


def polygon(points):
    area = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(points, points[1:] + points[:1]))
    if area < 0:
        points = points[::-1]
    return "M" + "L".join(f"{x:.2f} {y:.2f}" for x, y in points) + "Z"


def cloud():
    left, top, right = LOBES
    inside = [(left[0], 500), top[:2], (right[0], 500), (right[0], BASE), (left[0], BASE)]
    return "".join(circle(*lobe) for lobe in LOBES) + polygon(inside)


def linkage():
    def place(x, y):
        return x * SCALE + SHIFT[0], y * SCALE + SHIFT[1]

    def disc(wheel, radius, hole=False):
        return circle(*place(wheel[0], wheel[1]), radius * SCALE, hole)

    angle = math.atan2(JOINT[1] - FAR[1], JOINT[0] - FAR[0])
    along, across = (math.cos(angle), math.sin(angle)), (-math.sin(angle), math.cos(angle))

    def beside(wheel, distance, side):
        return place(
            wheel[0] + along[0] * distance + across[0] * side,
            wheel[1] + along[1] * distance + across[1] * side,
        )

    # Rod and arm end outside the rings, which are cut out of the wheels alone.
    rod = [beside(FAR, 54, -ROD[0] / 2), beside(JOINT, -67, -ROD[1] / 2)]
    rod += [beside(JOINT, -67, ROD[1] / 2), beside(FAR, 54, ROD[0] / 2)]
    arm = [
        place(JOINT[0] + 8, JOINT[1] - 88),
        place(BIG[0] - 149, BIG[1]),
        place(BIG[0], BIG[1] + 149),
        place(JOINT[0] + 88, JOINT[1] + 8),
    ]
    shapes = [polygon(rod), polygon(arm)] + [disc(wheel, wheel[2]) for wheel in (FAR, JOINT, BIG)]
    for wheel, (inner, outer) in RINGS.items():
        shapes += [disc(wheel, outer, hole=True), disc(wheel, inner)]
    return "".join(shapes)


def svg(body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">\n{body}\n</svg>\n'


def mark():
    """The cloud in one color with the linkage cut out, for use inside the app."""
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="121 66 800 800">
  <mask id="linkage" maskUnits="userSpaceOnUse" x="121" y="66" width="800" height="800">
    <rect x="121" y="66" width="800" height="800" fill="#fff" />
    <path fill="#000" d="{linkage()}" />
  </mask>
  <path mask="url(#linkage)" fill="currentColor" d="{cloud()}" />
</svg>
"""


def solid(color):
    channels = [int(color[start:start + 2], 16) / 255 for start in (1, 3, 5)]
    return {"solid": "srgb:" + ",".join(f"{channel:.5f}" for channel in channels) + ",1.00000"}


def always(color):
    """The same color in the dark appearance, where the system would otherwise darken it."""
    return [{"value": solid(color)}, {"appearance": "dark", "value": solid(color)}]


def document():
    position = {"scale": 1, "translation-in-points": [0, DOWN]}

    def flat(name, color):
        return {
            "fill-specializations": always(color),
            "glass": False,
            "image-name": f"{name}.svg",
            "name": name,
            "position": position,
        }

    return {
        "fill": solid(PLATE),
        "groups": [
            {
                # The linkage has the plate's color, so that it looks cut out of the cloud.
                "layers": [flat("steam", PLATE), flat("cloud", CLOUD)],
                "shadow": {"kind": "none", "opacity": 0},
                "specular": False,
                "translucency": {"enabled": False, "value": 0.5},
            },
        ],
        "supported-platforms": {"circles": ["watchOS"], "squares": "shared"},
    }


def run(*command):
    subprocess.run([str(part) for part in command], check=True, capture_output=True, timeout=120)


def render(source, platform, look, out):
    run(ICTOOL, source, "--export-image", "--output-file", out, "--platform", platform,
        "--rendition", look, "--width", 1024, "--height", 1024, "--scale", 1)


def flat(shapes, outline, out, scale=1):
    """The icon as the app draws it: one even plate in the outline of a system icon, without the light the system adds to its edge."""
    place = f"translate(512 {512 + DOWN}) scale({scale}) translate(-512 -512)"
    drawn = out.with_suffix(".svg")
    body = "\n".join(shapes.values())
    drawn.write_text(svg(f'<rect width="1024" height="1024" fill="{PLATE}"/>\n<g transform="{place}">{body}</g>'))
    run("magick", "-background", "none", drawn, "-resize", "1024x1024!", "(", outline, "-alpha", "extract", ")",
        "-alpha", "off", "-compose", "CopyOpacity", "-composite", "-strip", out)


def resize(source, size, out):
    run("magick", source, "-resize", f"{size}x{size}", "-strip", "-depth", 8, out)


def write_ico(pictures, out):
    offset = 6 + 16 * len(pictures)
    head, body = struct.pack("<HHH", 0, 1, len(pictures)), b""
    for size, png in pictures:
        # 256 is written as 0
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), offset + len(body))
        body += png
    out.write_bytes(head + body)


def main():
    shapes = {"cloud": f'<path fill="{CLOUD}" d="{cloud()}"/>', "steam": f'<path fill="{PLATE}" d="{linkage()}"/>'}
    for name, shape in shapes.items():
        (ASSETS / f"{name}.svg").write_text(svg(shape))
        (DOCUMENT / "Assets" / f"{name}.svg").write_text(svg(shape))
    (ASSETS / "steam_cloud.svg").write_text(svg("\n".join(shapes.values())))
    (DOCUMENT / "icon.json").write_text(json.dumps(document(), indent="\t") + "\n")
    (ICONS / "mark.svg").write_text(mark())

    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        for look in ("Default", "Dark"):
            for platform in ("iOS", "macOS"):
                rendered = work / f"{platform}-{look}.png"
                render(DOCUMENT, platform, look, rendered)
                out = ASSETS / f"steam_cloud-{platform}-{look}-1024x1024@1x.png"
                if platform == "iOS":
                    resize(rendered, 1024, out)
                    continue
                plate = work / f"flat-{look}.png"
                flat(shapes, rendered, plate)
                # The plate of a macOS icon is 824 of 1024 points, over a soft shadow.
                run("magick", "-size", "1024x1024", "xc:none", "(", plate, "-resize", "824x824", ")",
                    "-geometry", "+100+100", "-composite", "(", "+clone", "-background", "black",
                    "-shadow", "30x10+0+10", ")", "+swap", "-background", "none", "-layers", "merge",
                    "-gravity", "center", "-crop", "1024x1024+0-10", "+repage", "-strip", "-depth", 8, out)

        iconset = work / "AppIcon.iconset"
        iconset.mkdir()
        master = ASSETS / "steam_cloud-macOS-Default-1024x1024@1x.png"
        for points in (16, 32, 128, 256, 512):
            resize(master, points, iconset / f"icon_{points}x{points}.png")
            resize(master, points * 2, iconset / f"icon_{points}x{points}@2x.png")
        run("iconutil", "-c", "icns", iconset, "-o", ASSETS / "AppIcon.icns")

        # Windows, Linux and the app's own windows show the plate edge to edge.
        # Below 40 pixels the cloud fills more of it, to stay readable.
        plate, tight = work / "flat-Default.png", work / "tight.png"
        flat(shapes, work / "macOS-Default.png", tight, 1.16)
        resize(plate, 1024, ASSETS / "steam_cloud-plate-1024x1024@1x.png")
        pictures = []
        for size in (16, 20, 24, 32, 40, 48, 64, 128, 256):
            resize(tight if size < 40 else plate, size, work / f"{size}.png")
            pictures.append((size, (work / f"{size}.png").read_bytes()))
        write_ico(pictures, ASSETS / "app_icon.ico")
        resize(plate, 256, ICONS / "app.png")


if __name__ == "__main__":
    main()
