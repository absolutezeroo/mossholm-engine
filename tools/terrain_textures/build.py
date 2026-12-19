"""Builds the core pack's soft terrain textures (owner-approved on 2026-12-12, ADR 0022 stage B):

  grass_top.png           32 x 32 grey, biome tinted; tiles with itself (no random rotation)
  dirt.png                32 x 32 colour; a palindromic shared edge, so no seam under random rotation
  grass_side_overlay.png  32 x 32 grey + alpha: the grass fringe drawn over dirt on grass sides
  sand.png                32 x 32 colour, seamless, not rotated (sand.py, 2026-12-12)

Usage: python tools/terrain_textures/build.py [--write]
Writes target/terrain_textures/*.png; with --write also content/mossholm_survival/assets/textures/blocks/.
Painting rules (narrow value ranges, close shades, soft mottling, no per-pixel noise) are the
"Hytale-soft" rules of the voxel-character-art and toon-rendering work; the numbers are in
build_grass.py (grass), tiles.py (dirt) and below (fringe)."""
import os, sys, math, random
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)  # -I drops the script dir
from build_grass import PNoise, N, build as grass_top  # noqa: E402
from tiles import dirt_tile  # noqa: E402
from sand import sand  # noqa: E402

REPO = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(REPO, 'target', 'terrain_textures')
CONTENT = os.path.join(REPO, 'content', 'mossholm_survival', 'assets', 'textures', 'blocks')


def grass_side_overlay(top):
    """The hanging grass fringe, grey with alpha: about 5 to 7 px deep plus pointed blades down
    to about 15 px, its grain taken from the grass top (row 0 is the top's own edge row), darker
    towards the tips. Seamless left to right."""
    tp = top.load()
    edge = PNoise(41, 8); r = random.Random(41)
    depth = [5.5 + edge(x, 0) * 1.6 for x in range(N)]
    for _ in range(8):
        cx, ln, w = r.uniform(0, N), r.uniform(5, 10.5), r.uniform(2.6, 4.0)
        for x in range(N):
            dx = min(abs(x + 0.5 - cx), N - abs(x + 0.5 - cx))
            if dx < w:
                depth[x] = max(depth[x], 4.5 + ln * (1 - dx / w) ** 1.15)
    over = Image.new('RGBA', (N, N), (0, 0, 0, 0)); op = over.load()
    for x in range(N):
        d = depth[x]
        for y in range(N):
            if y < d - 0.15:
                t = y / max(d, 1)
                g = tp[x, 0][0] if y == 0 else tp[x, (y * 3) % N][0]
                v = int(max(110, min(212, g - 22 * t - (8 if y >= d - 1.2 else 0))))
                op[x, y] = (v, v, v, 255)
    return over


if __name__ == '__main__':
    os.makedirs(OUT, exist_ok=True)
    top = grass_top()
    textures = {'grass_top.png': top, 'dirt.png': dirt_tile(1), 'grass_side_overlay.png': grass_side_overlay(top),
                'sand.png': sand()}
    for name, im in textures.items():
        im.save(os.path.join(OUT, name))
        if '--write' in sys.argv[1:]:
            im.save(os.path.join(CONTENT, name))
        print(name, 'written' if '--write' in sys.argv[1:] else 'built in target/terrain_textures')
