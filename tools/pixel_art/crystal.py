"""Crystal: flat facets with sharp edges, no step between two tones but the edge itself, and few glints."""
from tiling import Tile


def point(tile, x, y, left, right, up, down, height=0):
    """A crystal seen from its point at (x, y), which reaches so far on each side: four flat facets, the upper left one
    lit and the lower right one dark, and the two ridges towards the light paler. `height` lifts every tone."""
    for dy in range(-up, down + 1):
        for dx in range(-left, right + 1):
            part = abs(dx) / (left if dx < 0 else right) + abs(dy) / (up if dy < 0 else down)
            if part > 1:
                continue
            tone = (2 if dx <= 0 else 1) if dy <= 0 else (1 if dx <= 0 else 0)
            if (dx == 0 and dy < 0) or (dy == 0 and dx < 0):
                tone = 3 if part < 0.75 else 2
            if dx == dy == 0:
                tone = 4
            tile.put(x + dx, y + dy, tone + height)


def bed(tones, points):
    """A face all of crystals, those behind first. `tones` are seven, from the deepest facet to the glint."""
    tile = Tile(tones, fill=1)
    for one in points:
        point(tile, *one)
    return tile
