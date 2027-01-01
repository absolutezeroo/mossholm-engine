"""What grows or rots: small clumps one over another, each with a light end and a shadow under it."""
import random

from tiling import Tile

# A clump, its tones from the one it is given: 1 lighter, 0 its own, -1 its shadow.
CLUMPS = (
    ((0, 0, 1), (1, 0, 0), (1, 1, 0), (2, 1, -1)),
    ((0, 0, 0), (1, 0, 1), (0, 1, 0), (1, 1, -1)),
    ((0, 0, 1), (1, 0, 1), (2, 0, 0), (1, 1, 0), (2, 1, -1), (3, 1, -1)),
    ((0, 0, 0), (-1, 1, 0), (0, 1, -1), (-1, 2, -1)),
)


def clumps(tones, seed, count=330, pale=16):
    """Moss, leaves on the ground, peat: clumps of every tone but the palest, until no ground shows, then a few pale
    ones. Tones that alternate between two hues, a warm and a cold one, look alive."""
    rng = random.Random(seed)
    tile = Tile(tones, fill=1)
    for i in range(count):
        tone = len(tones) - 2 if i >= count - pale else rng.choices(range(len(tones) - 1), (2, 4, 4, 2, 1)[:len(tones) - 1])[0]
        x, y = rng.randrange(32), rng.randrange(32)
        for dx, dy, way in rng.choice(CLUMPS):
            tile.put(x + dx, y + dy, tone + way)
    return tile
