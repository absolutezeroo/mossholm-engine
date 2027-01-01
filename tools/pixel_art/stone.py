"""Stone: tones close to one another, in strokes that lie along its beds, or round stones with a shadow between."""
import math
import random

from tiling import Tile


def strata(tones, seed, strokes=150, long=(3, 9)):
    """Raw stone: strokes one pixel high, laid level, a second one often half under the first. `tones` are four."""
    rng = random.Random(seed)
    tile = Tile(tones, fill=1)
    for _ in range(strokes):
        x, y, size = rng.randrange(32), rng.randrange(32), rng.randint(*long)
        tone = rng.choices((0, 1, 2, 3), (4, 5, 6, 2))[0]
        for i in range(size):
            tile.put(x + i, y, tone)
        if rng.random() < 0.55:
            shift, under = rng.randint(-2, 3), max(2, size - rng.randint(1, 4))
            for i in range(under):
                tile.put(x + shift + i, y + 1, tone)
    return tile


def cobbles(tones, stones, seed=1):
    """Round stones of (x, y, half width, half height, turn in degrees), lit from the upper left. Each fades into the
    joint round it: a joint drawn as a line makes marbles. `tones`: six, the joints the darkest."""
    tile = Tile(tones)
    rng = random.Random(seed)
    # Pits two pixels long here and there, never one pixel out of two: a chequer is a pattern one sees.
    pits = [[0.0] * 32 for _ in range(32)]
    for _ in range(150):
        x, y, deep = rng.randrange(32), rng.randrange(32), rng.choice((-0.75, -0.6, 0.6))
        pits[y][x] = deep
        if rng.random() < 0.6:
            pits[(y + rng.choice((0, 1))) % 32][(x + 1) % 32] = deep
    for y in range(32):
        for x in range(32):
            best = None
            for cx, cy, wide, high, turn in stones:
                dx, dy = tile.near(x, y, cx, cy)
                c, s = math.cos(math.radians(turn)), math.sin(math.radians(turn))
                along, across = (dx * c + dy * s) / wide, (dy * c - dx * s) / high
                # Between a round and a square: stones have shoulders.
                far = (abs(along) ** 2.6 + abs(across) ** 2.6) ** (1 / 2.6)
                if best is None or far < best[0]:
                    best = far, dx / wide, dy / high
            far, dx, dy = best
            # Rough stone: pitted where it is lit, broken along each border.
            rough = pits[y][x]
            lit = 4.5 - 1.5 * dx - 2.0 * dy - 2.3 * far ** 2.4
            tile.put(x, y, max(0, round(lit + rough * (far < 1.05))))
    return tile


def plates(tones, seeds, open_=(), minor=(), pits=(), flows=0, seed=1):
    """Rock that broke as it cooled. Large plates, quiet in the middle; where two meet, a step from a tone to another, as if one
    lay a little lower; and few cracks that are open, dark, which narrow and die out. An open crack all round each plate makes a
    pavement. `seeds`: the (x, y, lift) of each plate, `lift` a tone more or less. `open_`: the pairs of plates the cracks are
    between. `minor`: a thin crack within a plate, its start and the steps it takes. `pits`: what gas left, (x, y, rows), each row
    a text of `o` (hole) and `.`; gathered in a plate and absent from others. `flows`: how many short
    strokes, a tone off, run over the plates as the lava did, two or three together: they break the edge of a plate that would be
    counted from block to block. `tones`: seven, the crack the darkest."""
    tile = Tile(tones)
    of = {}
    for x in range(32):
        for y in range(32):
            far = []
            for k, (sx, sy, _) in enumerate(seeds):
                dx, dy = tile.near(x, y, sx, sy)
                # Wider than high, and never straight.
                bent = 1.7 * math.sin(2 * math.pi * (y + 5 * k) / 16) + 1.1 * math.sin(2 * math.pi * (x + 3 * k) / 10.67)
                far.append((math.hypot((dx + bent) * 0.75, (dy + 0.5 * bent) * 1.2), k))
            far.sort()
            of[x, y] = far[0][1], far[1][1], far[1][0] - far[0][0]
    pairs = {frozenset(pair) for pair in open_}
    for (x, y), (k, other, far) in of.items():
        tone = 3 + seeds[k][2]
        under, over = of[(x, (y - 1) % 32)][0] != k, of[(x, (y + 1) % 32)][0] != k
        left, right = of[((x - 1) % 32, y)][0] != k, of[((x + 1) % 32, y)][0] != k
        if frozenset((k, other)) in pairs and far < 1.5:
            # Wide in its middle, one pixel at its ends.
            tone = 0 if far < 0.7 else 1
        elif under or left:
            tone += 1
        elif over or right:
            tone -= 1
        tile.put(x, y, tone)
    rng = random.Random(seed)
    for _ in range(flows):
        x, y, way, long = rng.randrange(32), rng.randrange(32), rng.choice((-1, 1)), rng.randint(3, 6)
        for row in range(rng.randint(1, 2)):
            for i in range(long - 2 * row):
                px, py = x + i + row, y + row - (i * 2 // long) * (row == 0)
                if tile.get(px, py) > 1:
                    tile.put(px, py, max(2, min(5, tile.get(px, py) + way)))
    for (x, y), steps in minor:
        for dx, dy in ((0, 0), *steps):
            x, y = x + dx, y + dy
            tile.put(x, y, tile.get(x, y) - 2)
    for x, y, rows in pits:
        for j, row in enumerate(rows):
            for i, letter in enumerate(row):
                if letter == "o":
                    tile.put(x + i, y + j, 1)
                    if j + 1 == len(rows) or rows[j + 1][i:i + 1] != "o":
                        tile.put(x + i, y + j + 1, tile.get(x + i, y + j + 1) + 1)
    return tile


def crystals(tones, kinds, across, seed, lean=0.0):
    """Rock made of crystals one against the other, no line between them. `kinds`: (tone, how many of a hundred, its lit tone or
    None); `across`: how many lie side by side. Two that touch are seldom of one kind, so that no patch of one tone is counted."""
    tile, rng = Tile(tones), random.Random(seed)
    size = 32 / across
    seeds = []
    for j in range(across):
        for i in range(across):
            seeds.append(((i + 0.5 + 0.5 * (j % 2) + rng.uniform(-0.38, 0.38)) * size, (j + 0.5 + rng.uniform(-0.38, 0.38)) * size))
    held = []
    for k, (sx, sy) in enumerate(seeds):
        beside = {held[n][0] for n in range(k) if sum(v * v for v in tile.near(sx, sy, *seeds[n])) < (1.5 * size) ** 2}
        open_ = [kind for kind in kinds if kind[0] not in beside] or list(kinds)
        pool = open_ if rng.random() < 0.7 else kinds
        held.append(rng.choices(pool, [kind[1] for kind in pool])[0])
    for y in range(32):
        for x in range(32):
            far = []
            for k, (sx, sy) in enumerate(seeds):
                dx, dy = tile.near(x, y, sx, sy)
                # Between a round and a lozenge: crystals have corners.
                far.append((abs(dx + lean * dy) + abs(dy) + 0.6 * math.hypot(dx, dy), k, dx, dy))
            _, k, dx, dy = min(far)
            tone, _, lit = held[k]
            tile.put(x, y, lit if lit is not None and dx + dy < -0.18 * size else tone)
    return tile


def laths(tile, count, seed, pale, dark=None, share=0.25):
    """Small long crystals strewn in a finer rock, two to four pixels, lying this way and that; `share` of them `dark`."""
    rng = random.Random(seed)
    taken = []
    while len(taken) < count:
        x, y = rng.randrange(32), rng.randrange(32)
        if any(sum(v * v for v in tile.near(x, y, *other)) < 15 for other in taken):
            continue
        taken.append((x, y))
        way, tone = rng.choice(((1, 0), (1, 0), (1, 1), (1, -1), (0, 1))), dark if dark is not None and rng.random() < share else pale
        for i in range(rng.randint(2, 3)):
            tile.put(x + i * way[0], y + i * way[1], tone)
            if way == (1, 0) and i < 2 and rng.random() < 0.5:
                tile.put(x + i, y + 1, tone - 1 if tone == pale else tone)
    return tile


def cleaved(tones, planes, lines, seed):
    """A pale rock that parts along slanting planes: large facets a tone apart, their edges straight, a few thin lines that follow them.
    `planes`: (x, y, half width, half height, tone); `lines`: (x, y, long, down by every how many, tone)."""
    tile, rng = Tile(tones, fill=3), random.Random(seed)
    for cx, cy, wide, high, tone in planes:
        for y in range(32):
            for x in range(32):
                dx, dy = tile.near(x, y, cx, cy)
                # A lozenge lying on its side: cleavage.
                if abs(dy) < high and abs(dx + 0.9 * dy) < wide + rng.choice((-0.6, 0, 0, 0.6)):
                    tile.put(x, y, tone)
    for x, y, long, every, tone in lines:
        for i in range(long):
            tile.put(x + i, y - i // every, tone)
    return tile


def ash(tones, seed, clasts, strokes=110):
    """Ash that fell and was pressed: soft slanting beds, with what fell in it, (x, y, rows, tone) each, rows of `o`, lit above and in a
    shadow under."""
    tile, rng = Tile(tones, fill=2), random.Random(seed)
    for _ in range(strokes):
        x, y, size, tone = rng.randrange(32), rng.randrange(32), rng.randint(4, 9), rng.choices((1, 2, 3), (4, 3, 3))[0]
        for i in range(size):
            tile.put(x + i, y - i // 3, tone)
            if rng.random() < 0.6:
                tile.put(x + i, y + 1 - i // 3, tone)
    for x, y, rows, tone in clasts:
        for j, row in enumerate(rows):
            for i, letter in enumerate(row):
                if letter == "o":
                    tile.put(x + i, y + j, tone + (j == 0) - (j == len(rows) - 1 and len(rows) > 2))
                    if j + 1 == len(rows) or rows[j + 1][i:i + 1] != "o":
                        tile.put(x + i, y + j + 1, 0)
    return tile
