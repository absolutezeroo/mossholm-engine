"""Makes the glow of a block texture from its brightest texels (ADR 0022, step K5e).

    python tools/glow_textures/build.py <texture.png> <low> <high> [<share> ...]

Writes `<texture>_glow.png` beside the texture: its colours, and in alpha nothing where the
texel's lightness is under `low` (0 to 255), all where it is over `high`, a soft step between.
Each share (1 without any) is a frame of the glow, that much of the alpha. A glow already there
is replaced. Needs Pillow.
"""

import sys
from pathlib import Path

from PIL import Image


def main() -> None:
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    source, low, high = Path(sys.argv[1]), float(sys.argv[2]), float(sys.argv[3])
    shares = [float(share) for share in sys.argv[4:]] or [1.0]
    texture = Image.open(source).convert("RGBA")
    width, height = texture.size
    glow = Image.new("RGBA", (width, height * len(shares)))
    for frame, share in enumerate(shares):
        for y in range(height):
            for x in range(width):
                red, green, blue, alpha = texture.getpixel((x, y))
                lightness = 0.3 * red + 0.59 * green + 0.11 * blue
                part = min(max((lightness - low) / (high - low), 0.0), 1.0)
                part = part * part * (3.0 - 2.0 * part)
                covered = round(alpha * part * share)
                glow.putpixel((x, frame * height + y), (red, green, blue, covered))
    out = source.with_name(f"{source.stem}_glow.png")
    glow.save(out, optimize=True)
    print(f"{out}: {len(shares)} frame(s)")


if __name__ == "__main__":
    main()
