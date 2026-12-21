"""Rebuild the DynamicIsland app and tray artwork with NumPy and Pillow.

Run "python scripts/app_icon.py" from the repository. The 96 px image in
the UI is byte-for-byte identical to the 96 px PNG inside the Windows icon.
"""

from io import BytesIO
from pathlib import Path
import struct

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
SIZES = (16, 20, 24, 28, 32, 40, 48, 64, 96, 128, 256)


def rgb(code):
    return np.array(list(bytes.fromhex(code)), dtype=np.float32)


def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def bell(t, width):
    return np.exp(-((t / width) ** 2))


def ramp(t, stops):
    offset, colors = zip(*stops)
    channels = np.array([rgb(c) for c in colors]).T
    return np.stack([np.interp(t, offset, c).astype("f") for c in channels], axis=-1)


def noise(x, freq, seed):
    rng = np.random.default_rng(seed)
    values = rng.uniform(-1, 1, freq + 1)
    return np.interp(x, np.linspace(0, 1, freq + 1), values).astype("f")


def wave(seed, y):
    return noise(y, 45, seed) + .68 * noise(y, 100, seed + 20) + .46 * noise(y, 187, seed + 78)


def render(size):
    # Draw in normalized coordinates. Reclaim the outer margin at tray scale.
    n = max(160, min(1024, size * 3))
    small = float(np.clip((56 - size) / 40, 0, 1))
    detail = 1 - small
    margin = .028 * detail
    axis = ((np.arange(n, dtype="f") + .5) / n - margin) / (1 - 2 * margin)
    x, y = np.meshgrid(axis, axis)
    u, v = x - .5, y - .5

    def dab(color, alpha):
        ink = rgb(color) if isinstance(color, str) else color
        canvas[:] += (ink - canvas) * np.clip(alpha, 0, 1)[..., None]

    sun_r = .218 + .027 * small
    dist = np.hypot(u, y - .408 + .006 * small)
    tint = y + .1 * u + .07 * np.cos(5 * u) - .015
    canvas = ramp(tint, [
        (-.1, "302575"), (.12, "a84c8e"), (.28, "ff4f40"), (.44, "ff9a24"), (.62, "ffdd84")
    ])
    dab("fff59c", .65 * bell(dist, .286) + .12 * bell(dist, .43))
    dab("fff6b8", .52 * bell(dist - sun_r, .065))
    dab("ffa41c", .41 * bell(dist - sun_r, .025))
    dab("fffcc1", .9 * bell(dist - sun_r, .007))
    sun = ramp(y, [(.18, "fffffa"), (.3, "fffdea"), (.41, "fff6aa"), (.55, "ffb848")])
    dab(sun, smooth(sun_r + .001, sun_r - .001, dist))

    # Mountain profiles echo the evening panorama on the home screen.
    capes = [
        ([.32, .36, .359, .408, .47, .54, .56, .52, .47, .408, .387, .325, .31], "d84062", .44),
        ([.413, .414, .462, .488, .54, .56, .57, .53, .49, .472, .428, .431, .384], "b02358", .7),
        ([.48, .496, .517, .535, .55, .57, .58, .57, .545, .494, .49, .465, .445], "5b1d50", .85),
    ]
    mist = (.8 * detail + .2) * (.73 + .24 * smooth(.28, .48, abs(u)))
    for i, (points, color, strength) in enumerate(capes):
        ridge = np.interp(axis, np.linspace(0, 1, len(points)), points).astype("f")
        for freq, weight in [(28, .019), (61, .009), (119, .003), (367, .0018)]:
            ridge += weight * noise(axis, freq, freq + i)
        dab(color, strength * mist * smooth(ridge - .001, ridge + .001, y))

    # Break the reflection into narrow ripples, keeping a single pool of
    # light in the tray icon where the water is just a handful of pixels.
    horizon = .56
    h = np.clip((y - horizon) / (1 - horizon), 0, 1)
    surface = ramp(h, [
        (0, "ffa548"), (.143, "f75b28"), (.28, "e7354e"),
        (.54, "b82262"), (.83, "491169"), (1, "24123e"),
    ])
    dab(surface, smooth(-.002, .002, y - horizon))
    dab("ff9643", bell(u, .337) * bell(h, .64) * smooth(-.004, .006, y - horizon))
    center = u + (.019 + .023 * detail) * wave(1, h)
    drift = .005 * np.sin(29*x + 17*h) + .005 * np.sin(64*x - 28*h) + .002 * np.sin(187*x + 14*h)
    ripple = wave(14, h + drift)
    sheen = wave(29, h + drift * .48) + wave(51, h - .026 * noise(axis, 16, 3)) * .63
    width = np.clip(.25 - .167 * h + .093 * ripple * (detail + .15), .019, .31)
    wet = smooth(0, .04, h)
    dab("fff178", .97 * wet * bell(center, width) * smooth(1.05, .2, h))
    dab("fff9c1", .95 * wet * smooth(width * .97, width * .48, abs(center)) * smooth(1., .52, h))
    dab("331148", .26 * wet * smooth(0, .9, -sheen) * detail)
    dab("fda885", .31 * wet * smooth(.4, 1.3, sheen) * detail)
    dab("ff4309", .27 * wet * bell(h - .8, .2) * bell(u, .33))
    dab("180b3f", smooth(.69, 1, h) * .56)

    # Float a black ceramic capsule just above the waterline.
    cy = .525
    radius = .104 + small * .014
    if size <= 32:
        cy = round(size * cy) / size
        radius = round(size * radius) / size
    half = .395 + small * .016 - radius

    def capsule(dy):
        return np.hypot(np.maximum(abs(u) - half, 0), dy) - radius

    dy = y - cy
    shape = capsule(dy)
    shade = capsule(dy - .055 - .008 * ripple * detail)
    dab("28042b", .78 * bell(np.maximum(shade, 0), .041) * wet)
    dab("340527", .5 * bell(np.maximum(capsule(dy - .035), 0), .016) * wet)
    material = ramp(dy / radius, [
        (-1, "82788b"), (-.92, "4b3b57"), (-.75, "2a283a"), (-.33, "13131f"),
        (.16, "080913"), (.46, "080715"), (.73, "140e1b"), (.91, "251826"), (1, "724931"),
    ])
    dab(material, shape < 0)
    dab("00000a", .51 * small * (shape < 0))
    dab("ffe29d", .56 * bell(shape, .0025))
    dab("ffd166", .98 * bell(shape, .0051) * bell(u, .204))
    dab("fffed0", .75 * bell(shape + .002, .0016) * bell(u, .165))
    dab("fff7ea", .43 * bell(shape + .008, .0034) * bell(u + .26, .12) * smooth(0, -radius*.85, dy))
    dab("f65d30", .52 * bell(shape + .012, .007) * bell(u, .25) * smooth(0, radius, dy))

    # At tray scale snap each lit bar to a pixel center. A two-pixel
    # pitch keeps a dark column between adjacent bars after resampling.
    if size <= 24:
        heights = [.10, .171, .076]
    elif size <= 40:
        heights = [.052, .10, .142, .069, .046]
    else:
        heights = [.027, .067, .098, .052, .082, .043, .027]
    pixel = 1 / (size * (1 - 2 * margin))
    space = 2 * pixel if size <= 40 else .048
    line = max(.027, 1.05 * pixel)
    for i, height in enumerate(heights):
        offset = (i - (len(heights) - 1) / 2) * space
        if size <= 40:
            offset += .5 * pixel
        bar = np.hypot(u - offset, np.maximum(abs(dy) - (height - line) / 2, 0)) - line / 2
        dab("ff7335", bell(np.maximum(bar, 0), .009) * .69)
        dab("fffde8", bar < 0)

    # A continuous-curvature rim with a narrow highlight along the lit edge.
    grain = np.random.default_rng(2026).normal(0, 1.6, (n, n)).astype("f")
    canvas += (detail * grain)[..., None]
    curve = 4.65
    d = (abs(u)**curve + abs(v)**curve)**(1 / curve) - .5
    shine = np.clip(.52 - 1.6 * v - .7 * u, 0, 1)
    dab("fff8cf", .53 * bell(d + .0035, .0039) * shine)
    dab("521634", .42 * bell(d + .0035, .0038) * (1 - shine))
    dab("fff7ff", .26 * bell(d + .002, .001))
    alpha = smooth(.5 / n, -.5 / n, d)
    raster = np.dstack((canvas, alpha * 255))
    image = Image.fromarray(np.uint8(np.clip(raster + .5, 0, 255)))
    pixels = np.array(image.resize((size, size), Image.Resampling.LANCZOS))
    pixels[pixels[..., 3] < 4] = 0  # Remove faint ringing outside the rim.
    return Image.fromarray(pixels)


def build():
    layers = {}
    for size in SIZES:
        buffer = BytesIO()
        render(size).save(buffer, "PNG", optimize=True)
        layers[size] = buffer.getvalue()

    # Each entry carries a native-size PNG, including 125% and 175% tray sizes.
    header = bytearray(struct.pack("<HHH", 0, 1, len(layers)))
    offset = len(header) + 16 * len(layers)
    for size, data in layers.items():
        side = size % 256  # A zero width/height represents 256 in ICONDIRENTRY.
        header.extend(struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(data), offset))
        offset += len(data)
    icon = header + b"".join(layers.values())
    (ROOT / "src/DynamicIsland.App/Resources/AppIcon.ico").write_bytes(icon)
    (ROOT / "native/ui/art/app-icon.png").write_bytes(layers[96])
    render(512).save(ROOT / "docs/app-icon.png", optimize=True)


if __name__ == "__main__":
    build()

