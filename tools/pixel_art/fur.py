"""Fur: pointed locks that lie the way the hair goes, each over the root of the one behind. A lock is of one tone, so the
light of the body and the border of two colours go by locks, never by columns of texels."""
from dataclasses import dataclass

import numpy as np

import tufts

SHORT = {"head": 0.7, "leg": 0.85, "ear": 0.7}


def fur(long=3.0, strong=1.0, wide=1.15):
    """`long` and `wide` in units of 16 a block; `strong`: how much its locks show, 0 for a coat that lies flat."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        for part in sorted(set(surface.region[which])):
            here = which & (surface.region == part)
            size = SHORT.get(part, 1.0) * tufts.share(surface)
            l, w = long * size, max(wide * size, 0.8)
            seeds = tufts.spread(surface, here, 0.62 * (l * w) ** 0.5 + 0.35, f"{name} {part}")
            # A lock narrows to its point; its root goes under the one before it.
            measure = lambda along, across, l=l, w=w: (
                (across / (w * np.clip(1.05 - 0.75 * along / l, 0.25, 1.1))) ** 2 + (along / np.where(along > 0, l, 0.55 * l)) ** 2)
            texels, of, along, across, _ = tufts.belongs(surface, here, seeds, measure)
            one = tufts.draw(seeds, f"{name} {part} tone")
            two = tufts.draw(seeds, f"{name} {part} root")
            owner[texels] = seeds[of]
            jitter[texels] = (one[of] - 0.5) * 0.5
            lit = (one > 0.90 - 0.16 * strong)[of] & (along > 0.0) & (across < 0.6 * w)
            root = (two < 0.34 * strong)[of] & (along < -0.25 * l)
            mark[texels] = np.where(root, -1, np.where(lit, 1, 0))
        return owner, mark, jitter
    return cover


def spines(long=2.4, wide=0.55):
    """Spines: thin, close, each dark where it comes out from under the others and light at its tip."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        seeds = tufts.spread(surface, which, 1.15, name)
        measure = lambda along, across: (across / wide) ** 2 + (along / np.where(along > 0, long, 0.4 * long)) ** 2
        texels, of, along, across, _ = tufts.belongs(surface, which, seeds, measure)
        owner[texels] = seeds[of]
        mark[texels] = np.where(along > 0.30 * long, 2, np.where(along > 0.05 * long, 0, -2))
        return owner, mark, jitter
    return cover


@dataclass(frozen=True)
class Lay:
    """How the hair of one part of the body lies, in units of 16 a block."""
    long: float = 3.0
    # Half of a lock, across, at its widest.
    wide: float = 0.9
    # How many locks of a hundred part from the coat and throw a shade on those behind: the rest is where the eye rests.
    show: float = 0.5
    # How many of those catch the light at their tip, and how many have a dark strand up their middle.
    tip: float = 0.3
    strand: float = 0.2
    # How much one differs from its neighbours, in tones.
    own: float = 0.25


SMOOTH = {"trunk": Lay(3.4, 0.9, 0.30, 0.25, 0.25), "neck": Lay(3.2, 0.9, 0.5), "head": Lay(1.7, 0.6, 0.15, 0.2, 0.1, 0.15), "leg": Lay(2.2, 0.6, 0.15, 0.2, 0.2, 0.15),
          "ear": Lay(1.6, 0.5, 0.1, 0.1, 0.1, 0.1), "tail": Lay(3.0, 0.8, 0.5)}

# Texels: a patch of one colour smaller than this, inside another, is a crumb and not a lock.
CRUMB = 10


def combed(surface, sway=14.0, seed=7):
    """The way the hair lies all over the body, which `anatomy.lies` says with one line for a whole trunk: on a shoulder it falls down and back, along the flank it goes
    back, over the rump it turns down again, and nowhere is it quite straight: it wanders by `sway` degrees. Lines of (x, y, z), one a texel, along its face."""
    flow, trunk = surface.flow.copy(), surface.region == "trunk"
    if trunk.any():
        low, high = surface.place[trunk].min(0), surface.place[trunk].max(0)
        _, up, back = ((surface.place[trunk] - low) / np.maximum(high - low, 1e-3)).T
        fall = np.interp(back, (0, 0.22, 0.45, 0.72, 1), (1.3, 1.0, 0.35, 0.45, 1.5)) * np.interp(up, (0, 0.5, 1), (0.7, 1.1, 0.6))
        flow[trunk] = np.stack([np.zeros(len(back)), -fall, np.ones(len(back))], 1)
    return swayed(surface, flow, sway, seed)


def swayed(surface, flow, sway, seed=7):
    """The ways of `flow` laid along the face of each texel, and wandering by `sway` degrees; where one goes straight into a face, the way its hair lay there already."""
    x, y, z = surface.place.T
    way = np.radians(sway) * (np.sin(x * 0.9 + y * 0.55 + seed) + np.sin(z * 0.62 - y * 0.8 + 2.1 * seed)) / 1.6
    flat = flow - np.einsum("ij,ij->i", flow, surface.normal)[:, None] * surface.normal
    long = np.linalg.norm(flat, axis=1, keepdims=True)
    flat = np.where(long > 0.15, flat / np.maximum(long, 1e-6), surface.flow)
    return (np.cos(way)[:, None] * flat + np.sin(way)[:, None] * np.cross(surface.normal, flat)).astype(np.float32)


def pelt(lay=None, sway=14.0):
    """A coat of locks that lie one over the other from the nose to the tail, as slates do from the ridge down: of two on one place the one from nearer the nose is on
    top, and where its point ends a shade falls on the next. So the shades say the way the hair goes. `lay`: a `Lay` for each part that is not as in `SMOOTH`."""
    lays = {**SMOOTH, **(lay or {})}

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        kept, surface.flow = surface.flow, combed(surface, sway)
        for part in sorted(set(surface.region[which])):
            here, one = which & (surface.region == part), lays.get(part, lays["trunk"])
            size = tufts.share(surface)
            long, wide = one.long * size, max(one.wide * size, 0.5)
            seeds = tufts.spread(surface, here, 0.9 * (long * wide) ** 0.5, f"{name} {part} pelt")

            def measure(along, across, more=0.0):
                # Inside a lock the one that comes from farthest is on top; outside all, the nearest.
                l, w = long + more, wide + 0.4 * more
                edge = w * np.clip(1.08 - np.clip(along / l, 0, 1) ** 1.6, 0.1, 1)
                inside = (along < l) & (along > -0.35 * l) & (across < edge)
                return np.where(inside, 1.35 - along / l, 9 + (across / w) ** 2 + (along / l) ** 2)
            texels, of, along, across, _ = tufts.belongs(surface, here, seeds, measure)
            _, over, beyond, _, _ = tufts.belongs(surface, here, seeds, lambda a, b: measure(a, b, 0.55))
            dice = [tufts.draw(seeds, f"{name} {part} {what}") for what in ("own", "show", "tip", "strand")]
            shows = dice[1] < one.show
            owner[texels], jitter[texels] = seeds[of], (dice[0][of] - 0.5) * 2 * one.own
            shade = (over != of) & shows[over] & (beyond > 0.45 * long)
            lit = (shows & (dice[2] < one.tip))[of] & (along > 0.45 * long)
            strand = (dice[3] < one.strand)[of] & (across < 0.3) & (along > -0.1 * long) & (along < 0.55 * long)
            mark[texels] = np.where(shade, -1, np.where(lit, 1, np.where(strand, -1, 0)))
        surface.flow = kept
        return tufts.whole(surface, owner, surface.ramp, CRUMB), mark, jitter
    return cover


def hung(falls, rest, sway=14.0):
    """Hair so long that it hangs, over that of `rest`: a skirt, a mane. `falls`: a `Lay` for each colour that is of it, the one on top last. It goes straight down whatever the body does under it, its locks
    end over what is below, each at its own height and lighter than its root, and the shorter hair above lies over their roots."""

    def cover(surface, which, name):
        owner, mark, jitter = rest(surface, which, name)
        hangs = which & np.isin(surface.ramp, list(falls))
        if not hangs.any():
            return owner, mark, jitter
        high = surface.place[:, 1]
        under = hangs & (owner >= 0) & ~hangs[owner] & ~surface.keeps[owner] & (high[owner] > high)
        # None grows from a detail, which would keep its colour all along the lock, nor from the rim of a face that another box hides: its dark would come out on the flank.
        faces = {}
        for i, at in enumerate(zip(surface.box, surface.face)):
            faces.setdefault(at, []).append(i)
        rim = np.zeros(len(which), bool)
        for texels in faces.values():
            rim[texels] = surface.hidden[texels].mean() > 0.7
        grows = hangs & ~surface.keeps & ~rim
        # That of a flank comes down over the legs; that of a head stays off its ears.
        group = np.where(surface.region == "leg", "trunk", surface.region)
        kept, surface.flow = surface.flow, swayed(surface, np.tile((0.0, -1.0, 0.1), (len(which), 1)), sway)
        size = tufts.share(surface)
        # Its own light is that of the body under it, so the shade where two boxes meet fades: long hair hides a joint.
        faded = softened(surface, 5) - surface.light
        for part in sorted(set(group[hangs])):
            for k, (colour, one) in enumerate(falls.items()):
                roots = hangs & (group == part) & (surface.ramp == colour)
                if not (roots & grows).any():
                    continue
                long, wide = one.long * size, max(one.wide * size, 0.5)
                seeds = tufts.spread(surface, roots & grows, 0.8 * (long * wide) ** 0.5, f"{name} {part} {colour}")
                dice = {what: tufts.draw(seeds, f"{name} {part} {colour} {what}") for what in ("own", "show", "tip", "strand", "long")}
                reach = (long * (0.7 + 0.5 * dice["long"])).astype(np.float32)

                def measure(along, across, more=0.0):
                    l, w = reach + more, wide + 0.4 * more
                    edge = w * np.clip(1.08 - np.clip(along / l, 0, 1) ** 2.2, 0.1, 1)
                    return np.where((along < l) & (along > -0.2 * l) & (across < edge), 1.35 - along / l, 9 + (across / w) ** 2 + (along / l) ** 2)
                here = which & (group == part) & ~under & ~np.isin(surface.ramp, list(falls)[k + 1:])
                texels, of, along, across, _ = tufts.belongs(surface, here, seeds, measure)
                _, over, beyond, aside, _ = tufts.belongs(surface, here, seeds, lambda a, b: measure(a, b, 0.55))
                inside = lambda a, b, s, more=0.0: (a < reach[s] + more) & (a > -0.2 * reach[s]) & (b < (wide + 0.4 * more) * np.clip(1.08 - np.clip(a / (reach[s] + more), 0, 1) ** 2.2, 0.1, 1))
                laid = roots[texels] | inside(along, across, of)
                shows, share = dice["show"] < one.show, along / reach[of]
                # A shade along the lower half of each that parts from the others, on what is behind it.
                shade = ((over != of) | ~laid) & shows[over] & (beyond > 0.35 * reach[over]) & inside(beyond, aside, over, 0.55)
                lit = (shows & (dice["tip"] < one.tip))[of] & (share > 0.45) & (across < 0.6 * wide)
                strand = (dice["strand"] < one.strand)[of] & (across < 0.3) & (share > -0.1) & (share < 0.6)
                owner[texels[laid]], jitter[texels[laid]] = seeds[of[laid]], ((dice["own"][of] - 0.5) * 2 * one.own + 0.7 * (np.clip(share, 0, 1) - 0.45) + faded[seeds[of]])[laid]
                mark[texels[laid]] = np.where(lit, 1, np.where(strand, -1, 0))[laid]
                mark[texels[shade]] = -1
        surface.flow = kept
        return tufts.whole(surface, owner, surface.ramp, 3 * CRUMB), mark, jitter
    return cover


# The muscles of one that stands on four long legs, on its side: (how far back, how far up, how wide, how high, how light), the first four as shares of its trunk.
MUSCLES = (
    (0.15, 0.58, 0.10, 0.30, 0.95),    # the shoulder
    (0.30, 0.45, 0.035, 0.34, -0.95),  # the fold behind it
    (0.48, 0.66, 0.11, 0.24, 0.60),    # the ribs
    (0.66, 0.52, 0.045, 0.30, -0.85),  # the hollow of the flank
    (0.85, 0.62, 0.10, 0.30, 1.00),    # the haunch
    (0.50, 0.04, 0.60, 0.15, -0.90),   # what turns to the belly
)


# The gleam along the top of a flank that is brushed, over those.
GLEAM = (*MUSCLES, (0.50, 0.86, 0.60, 0.07, 0.60), (0.50, 0.28, 0.40, 0.10, -0.35))

# One that is round under a thick coat: no fold shows, only what swells and what turns to the ground.
ROUND = ((0.20, 0.66, 0.14, 0.26, 0.55), (0.46, 0.40, 0.08, 0.34, -0.45), (0.78, 0.64, 0.17, 0.28, 0.75), (0.50, 0.06, 0.70, 0.20, -0.85))


def modelled(surface, muscles=MUSCLES):
    """How much lighter or darker, in tones, each texel of the trunk is for the muscles under it: on its sides, its chest and its rump."""
    out, trunk = np.zeros(len(surface.place), np.float32), surface.region == "trunk"
    if not trunk.any():
        return out
    low, high = surface.place[trunk].min(0), surface.place[trunk].max(0)
    over, up, back = ((surface.place[trunk] - low) / np.maximum(high - low, 1e-3)).T
    nx, ny, nz = np.abs(surface.normal[trunk]).T
    side = sum(much * np.exp(-((back - b) / wide) ** 2 - ((up - u) / tall) ** 2) for b, u, wide, tall, much in muscles)
    # A chest and a rump are two halves, a furrow between them.
    halves = 0.7 * np.exp(-((np.abs(over - 0.5) - 0.27) / 0.13) ** 2 - ((up - 0.62) / 0.3) ** 2) - 0.8 * np.exp(-((over - 0.5) / 0.06) ** 2) - 0.7 * np.exp(-(up / 0.18) ** 2)
    # And from above, the spine in the light, a shade on each side of it.
    spine = 0.35 * np.exp(-((over - 0.5) / 0.07) ** 2) - 0.45 * np.exp(-((np.abs(over - 0.5) - 0.2) / 0.08) ** 2)
    out[trunk] = np.where(nx > 0.7, side, np.where(nz > 0.7, halves, np.where(ny > 0.7, spine, 0)))
    return out


def softened(surface, texels=2):
    """The light of each texel, the mean of those within `texels` of it on its face: so the shade where two boxes meet fades into the coat, and is no line."""
    out, faces = surface.light.copy(), {}
    for i, (box, face, at) in enumerate(zip(surface.box, surface.face, surface.texel)):
        faces.setdefault((box, face), {})[at] = i
    for cells in faces.values():
        rows, columns = (max(at[k] for at in cells) + 1 for k in (0, 1))
        light, there = np.zeros((rows, columns), np.float32), np.zeros((rows, columns), np.float32)
        for at, i in cells.items():
            light[at], there[at] = surface.light[i], 1
        total, count = (sum(np.pad(one, texels)[a:a + rows, b:b + columns] for a in range(2 * texels + 1) for b in range(2 * texels + 1)) for one in (light, there))
        for at, i in cells.items():
            out[i] = total[at] / count[at]
    return out


def sleek(strong=1.0, show=0.05, sway=8.0, long=1.05, wide=0.5, muscles=MUSCLES, head=0.8):
    """A coat so short that it is the body one sees: its muscles in wide quiet tones, and hairs only where a tone or a colour ends, and here and there. `strong`: how much the muscles
    show; `show`: how many hairs of a hundred are told from the coat; `head`: how long those of its face are
    beside the others."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        kept, surface.flow = surface.flow, combed(surface, sway)
        # Its tones are those of each texel, and its colours alone those of the hair it is in.
        form = strong * modelled(surface, muscles) + softened(surface)
        for part in sorted(set(surface.region[which])):
            here = which & (surface.region == part)
            size = tufts.share(surface) * (head if part in ("head", "ear") else 1.0)
            l, w = long * size, max(wide * size, 0.45)
            seeds = tufts.spread(surface, here, 0.85 * (l * w) ** 0.5, f"{name} {part} sleek")
            measure = lambda along, across, l=l, w=w: (across / w) ** 2 + (along / l) ** 2
            texels, of, along, across, _ = tufts.belongs(surface, here, seeds, measure)
            own, told = tufts.draw(seeds, f"{name} {part} own"), tufts.draw(seeds, f"{name} {part} told")
            owner[texels] = seeds[of]
            jitter[texels] = form[texels] - surface.light[seeds[of]] + (own[of] - 0.5) * 0.22
            mark[texels] = np.where(told < show * 0.55, -1, np.where(told > 1 - show * 0.45, 1, 0))[of] * (across < 0.3)
        surface.flow = kept
        return tufts.whole(surface, owner, surface.ramp, CRUMB), mark, jitter
    return cover


def strands(long=6.5, wide=0.55, apart=0.9):
    """Hair that hangs, a mane or a tail: strands a texel wide from one end to the other, each of its own tone."""

    def cover(surface, which, name):
        owner, mark, jitter = np.full(len(which), -1), np.zeros(len(which), int), np.zeros(len(which), np.float32)
        if not which.any():
            return owner, mark, jitter
        seeds = tufts.spread(surface, which, 0.8 * (long * wide) ** 0.5, f"{name} strands")
        texels, of, along, _, _ = tufts.belongs(surface, which, seeds, lambda a, b: (b / wide) ** 2 + (a / long) ** 2)
        own = tufts.draw(seeds, f"{name} strand")
        owner[texels], jitter[texels] = seeds[of], (own[of] - 0.5) * 2 * apart
        mark[texels] = np.where((own[of] > 0.72) & (along > 0.2 * long), 1, 0)
        return owner, mark, jitter
    return cover
