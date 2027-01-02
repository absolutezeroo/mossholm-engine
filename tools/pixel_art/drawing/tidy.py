"""What looks careless at this size, told with its place. Nothing is mended unless asked, and then the places that changed are given: a lone pixel may be a
glint, and a step a knot in the wood."""
import numpy as np

from .shape import CORNERS, SIDES, Shape, slid


def doubled(shape):
    """Pixels of a thin line that only fill a corner."""
    mask = shape.mask
    beside = {way: slid(mask, *way) for way in SIDES}
    many = sum(beside[way].astype(int) for way in SIDES)
    bend = (beside[1, 0] ^ beside[-1, 0]) & (beside[0, 1] ^ beside[0, -1]) & (many == 2)
    thick = np.zeros_like(mask)
    for dx, dy in CORNERS:
        thick |= slid(mask, dx, dy) & slid(mask, dx, 0) & slid(mask, 0, dy)
    return Shape(mask & bend & ~thick)


def uneven(shape):
    """Where the steps of its outline break: a step longer than both its neighbours by two pixels or more, or shorter. [(x, y, long, the one before, the one after)]"""
    out = []
    for turned in (False, True):
        mask = shape.mask.T if turned else shape.mask
        for way in (-1, 1):
            # The outline seen from one side: the first pixel of each column.
            rows = mask if way == 1 else mask[::-1]
            first = np.where(rows.any(0), rows.argmax(0), -99)
            runs, start = [], 0
            for x in range(1, len(first) + 1):
                if x == len(first) or first[x] != first[start]:
                    runs.append((start, x - start, int(first[start])))
                    start = x
            for (_, a, ya), (x, b, yb), (_, c, yc) in zip(runs, runs[1:], runs[2:]):
                if -99 not in (ya, yb, yc) and abs(ya - yb) == abs(yb - yc) == 1 and (ya - yb) == (yb - yc) and (b >= max(a, c) + 2 or b <= min(a, c) - 2):
                    y = yb if way == 1 else mask.shape[0] - 1 - yb
                    out.append((y, x, b, a, c) if turned else (x, y, b, a, c))
    return out


def lone(layer):
    """Its pixels that touch none of their own tone, the corners counted."""
    tone = np.floor(layer.tone + 0.5)
    same = np.zeros(tone.shape, bool)
    for way in SIDES + CORNERS:
        same |= slid(tone, *way, empty=np.nan) == tone
    return Shape(layer.shape.mask & ~same)


def gathered(layer, but=None, rounds=2):
    """Each lone pixel takes the tone most of its neighbours have; `but`: those that are meant. Gives the pixels that changed."""
    changed = layer.sheet.none()
    for _ in range(rounds):
        alone = lone(layer) - but if but else lone(layer)
        tone = np.floor(layer.tone + 0.5)
        for y, x in np.argwhere(alone.mask):
            near = tone[max(0, y - 1):y + 2, max(0, x - 1):x + 2].ravel()
            kinds, many = np.unique(near[~np.isnan(near) & (near != tone[y, x])], return_counts=True)
            if len(kinds):
                layer.paint(layer.sheet.pixels((x, y)), kinds[many.argmax()])
                changed = changed | layer.sheet.pixels((x, y))
    return changed


def swept(layer, least=3, but=None):
    """Every patch of one tone smaller than `least` pixels goes into the patch it touches most, the smallest first: a form is read by its large tones. `but`:
    those that are meant. Gives the pixels that changed."""
    changed = layer.sheet.none()
    for _ in range(200):
        tone, small = np.floor(layer.tone + 0.5), []
        for value in np.unique(tone[layer.shape.mask]):
            small += [(len(part), part) for part in Shape((tone == value) & layer.shape.mask).parts() if len(part) < least and not (but and part & but)]
        # What has a patch beside it to go into.
        for _, part in sorted(small, key=lambda one: one[0]):
            near = tone[(part.halo(corners=False) & layer.shape).mask]
            if len(near):
                # A tone near its own if there is one: a light inside must not be eaten by the edge.
                own = tone[part.mask][0]
                kin = near[abs(near - own) < 1.5]
                kinds, many = np.unique(kin if len(kin) else near, return_counts=True)
                layer.paint(part, kinds[many.argmax()])
                changed = changed | part
                break
        else:
            return changed
    return changed
