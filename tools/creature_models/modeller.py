"""The modeller: an animal on four legs out of a few words about its body, and not out of boxes placed one by one.

    Creature("hyena", like="dog", tall=15, trunk=Trunk(long=1.1, rump=0.84), neck=Neck(up=0.1, ahead=0.16), ears=Ears("round"), ...)

`like` is the build it starts from (`LIKE`): all that is not said is as in that one. Lengths are shares of its height at the withers, `tall`, in units of 16 a block: a taller one is
the same animal, larger. Out of it come the boxes, the bones and the legs of a `Beast`, with the names that `sculpt.py` carves, `tools/animation/` moves and `covering.py` covers; so what is
described here is whole at once: a body, a coat, and all its clips.

A size that is painted is a whole number of units, so that texels stay square; places are not. Nothing here knows a given animal: those are in `creations.py`. The coat is in `coats.py`."""
import math
from dataclasses import dataclass, field, fields, replace

from beasts import Beast  # (it adds `tools/pixel_art/` to the path)
import coats
import fur

NEAR = 0.02      # units between two faces that would show in one place (`creatures.check`)
STEP = 0.03


# ------------------------------------------------------------------ what one says
@dataclass(frozen=True)
class Trunk:
    long: float = 1.2         # from its chest to its rump
    wide: float = 0.45        # its chest
    legs: float = 0.5         # how high its chest hangs: the rest of its height is the chest
    rump: float = 0.97        # how high its rump is
    hips: float = 0.9         # how wide they are beside the chest
    waist: float = 0.1        # how much higher its belly is before the hind legs, of the depth of the chest
    chest: float = 0.5        # how much of its length is chest


@dataclass(frozen=True)
class Neck:
    """Said by where it carries the head: that is what one sees of an animal from afar."""
    up: float = 0.0           # how high the middle of its head is over its withers; below 0, under them
    ahead: float = 0.1        # from its chest to the back of its head
    thick: float = 0.4        # from its throat to its nape
    wide: float = 0.8         # beside the chest: over 1, a ruff
    over: float = 0.0         # how high its nape stands over the withers: that of one with a ruff, or a mane all round


@dataclass(frozen=True)
class Mane:
    """Hair that stands along its nape."""
    high: float = 0.07
    wide: float = 0.07
    lock: float = 0.0         # how long the one between its ears is


@dataclass(frozen=True)
class Head:
    wide: float = 0.36
    high: float = 0.36
    long: float = 0.32
    drops: float = 0          # degrees its face looks down
    eyes: str = "side"        # or "front", as what hunts
    eye: float = 0.35         # how far down its face they are
    cheeks: float = 0.0       # how long the hair is that hangs from them
    dome: float = 0.0         # how high its crown stands over its brow


@dataclass(frozen=True)
class Muzzle:
    wide: float = 0.6         # beside the head, as the two others
    high: float = 0.5
    long: float = 0.8
    low: float = 0.0          # how far over the chin


@dataclass(frozen=True)
class Ears:
    kind: str = "point"       # "point", "leaf", "round"
    long: float = 0.2
    wide: float = 0.14
    out: float = 10           # degrees they lean outwards
    at: float = 0.65          # how far from the middle of the head, 1 its edge
    low: float = 0.0          # how far down the side of the head
    turn: float = 0.0         # degrees they are laid back along the head, about their front edge: 90, flat against it


@dataclass(frozen=True)
class Horns:
    long: float = 0.5
    thick: float = 0.1
    bend: tuple = (10, 30, 50)   # degrees each part leans back, from the root to the tip: below 0, ahead
    out: float = 15           # degrees they go outwards
    opens: float = 0.0        # by how many more each part does
    at: float = 0.5
    back: float = 0.35        # how far back on the head
    root: float = 1.0         # how high on the head
    tines: float = 0.0        # how long the points are that leave it at each bend, ahead: antlers


@dataclass(frozen=True)
class Tusks:
    long: float = 0.3
    thick: float = 0.07
    bend: tuple = (100, 75, 40)  # degrees from upright, ahead
    out: float = 8            # degrees they head outwards
    opens: float = 0.0        # by how many more each part does: below 0, their tips come in again


@dataclass(frozen=True)
class Proboscis:
    """A nose that hangs to the ground: parts, each leant ahead by so many degrees from straight down."""
    long: float = 0.75
    thick: float = 0.17
    bend: tuple = (12, 4, 0, 14)


@dataclass(frozen=True)
class Tail:
    kind: str = "brush"       # "brush": thick, in two; "whip": long and thin, in two; "rope": hangs, with a tuft; "hair": hangs, all of it hair; "bob": short
    long: float = 0.6
    thick: float = 0.17
    hangs: float = 55         # degrees below level
    lifts: float = 0          # degrees its end comes up again


@dataclass(frozen=True)
class Legs:
    wide: float = 0.16
    deep: float = 0.2
    hind: float = 1.0         # the thickness of its hind legs beside that of the others
    foot: str = "paw"         # "paw", "claw", "hoof", "pad"


@dataclass(frozen=True)
class Hump:
    at: float = 0.25          # its middle, from the chest to the rump
    long: float = 0.4
    high: float = 0.15
    wide: float = 0.7         # beside the chest
    kind: str = "round"       # "round": it stands by itself; "withers": steep before, and it goes down into the back; "ridge": a line of bristles


@dataclass(frozen=True)
class Spines:
    """Along its back, from the neck to the rump."""
    many: int = 6
    long: float = 0.25
    thick: float = 0.08
    lean: float = 35
    from_: float = 0.05
    to: float = 0.85


@dataclass(frozen=True)
class Creature:
    name: str
    like: str = "dog"
    tall: float = 16
    trunk: Trunk = None
    neck: Neck = None
    mane: Mane = None
    head: Head = None
    muzzle: Muzzle = None
    ears: Ears = None
    legs: Legs = None
    tail: Tail = None
    horns: Horns = None
    tusks: Tusks = None
    proboscis: Proboscis = None
    humps: tuple = ()
    spines: Spines = None
    beard: float = 0.0        # how far it hangs under the chin
    coat: coats.Coat = field(default_factory=coats.Coat)
    grain: object = None      # what covers it, when it is not that of its build
    goes: str = ""            # the animal it goes as (`behaviors.MANNERS`), when it is not that of its build
    speeds: tuple = (1.3, 3.4)   # blocks a second, walking and running: those of its body once it has one
    strikes: tuple = ()       # of `blows.BLOWS`


@dataclass(frozen=True)
class Like:
    """A build: the family `sculpt.py` carves it by, how it goes, and the body of an ordinary one."""
    family: str
    goes: str
    trunk: Trunk
    neck: Neck
    head: Head
    muzzle: Muzzle
    ears: Ears
    legs: Legs
    tail: Tail
    grain: object
    nose: str = "pad"         # "pad", as a dog's; "nostrils"
    kneels: bool = False      # its hind legs fold at a knee, forward, and not at a hock


# Measured on those of the pack that the owner approved: the wolf and the fox, the lynx, the doe, the horse, the cow, the boar, the bear.
LIKE = {
    "dog": Like("dog", "fox", Trunk(0.92, 0.39, 0.5, 0.95, 0.86, 0.12), Neck(0.06, 0.15, 0.44, 0.98), Head(0.33, 0.33, 0.28, eyes="front"), Muzzle(0.5, 0.5, 0.95), Ears("point", 0.22, 0.13, 8),
                Legs(0.13, 0.17), Tail("brush", 0.62, 0.17, 54), fur.fur(3, 0.9)),
    "cat": Like("cat", "lynx", Trunk(0.95, 0.36, 0.52, 1.0, 0.92, 0.1), Neck(0.06, 0.08, 0.42, 0.88), Head(0.4, 0.34, 0.29, eyes="front"), Muzzle(0.48, 0.46, 0.36), Ears("round", 0.14, 0.14, 14, 0.7),
                Legs(0.17, 0.18), Tail("whip", 0.9, 0.11, 66, 52), fur.sleek(0.95, 0.1, 10, 1.2, 0.6)),
    "deer": Like("deer", "doe", Trunk(0.8, 0.3, 0.61, 1.0, 0.92, 0.1), Neck(0.3, 0.05, 0.18, 0.5), Head(0.23, 0.23, 0.22), Muzzle(0.62, 0.64, 0.7), Ears("leaf", 0.25, 0.1, 40, 0.8),
                 Legs(0.09, 0.1, foot="hoof"), Tail("bob", 0.14, 0.12, 50), fur.sleek(1.1, 0.03, 12), "nostrils"),
    "horse": Like("horse", "horse", Trunk(0.8, 0.34, 0.59, 1.02, 1.0, 0.05), Neck(0.3, 0.2, 0.22, 0.5), Head(0.19, 0.23, 0.26, 32), Muzzle(0.8, 0.8, 0.85), Ears("leaf", 0.12, 0.06, 10, 0.6),
                  Legs(0.11, 0.12, 1.1, "hoof"), Tail("hair", 0.58, 0.11, 81), fur.sleek(1.1, 0.03, 12), "nostrils"),
    "ox": Like("cow", "cow", Trunk(0.88, 0.5, 0.5, 1.0, 0.93, 0.06), Neck(-0.04, 0.12, 0.38, 0.55), Head(0.33, 0.33, 0.25), Muzzle(0.75, 0.62, 0.66), Ears("leaf", 0.17, 0.09, 74, 0.95, 0.3),
               Legs(0.13, 0.14, foot="hoof"), Tail("rope", 0.55, 0.05, 84), fur.sleek(0.9, long=0.9, wide=0.8), "nostrils"),
    "boar": Like("boar", "boar", Trunk(1.0, 0.59, 0.35, 0.9, 0.9, 0.04), Neck(-0.26, 0.02, 0.6, 0.8), Head(0.41, 0.47, 0.35), Muzzle(0.57, 0.5, 0.83), Ears("leaf", 0.23, 0.17, 24, 0.7),
                 Legs(0.18, 0.18, foot="hoof"), Tail("rope", 0.34, 0.06, 76), fur.fur(3, 0.8), "nostrils"),
    "bear": Like("bear", "bear", Trunk(1.15, 0.6, 0.4, 0.95, 1.06, 0.03), Neck(-0.18, 0.1, 0.46, 0.64), Head(0.4, 0.4, 0.35, eyes="front"), Muzzle(0.5, 0.5, 0.57), Ears("round", 0.14, 0.12, 10, 0.75),
                 Legs(0.25, 0.25, foot="claw"), Tail("bob", 0.1, 0.13, 30), fur.fur(3, 1.0)),
    # None of the pack is one: legs as pillars, a heavy head held high, hardly a neck.
    "elephant": Like("elephant", "elephant", Trunk(1.06, 0.6, 0.42, 0.93, 0.96, 0.04), Neck(0.06, 0.04, 0.5, 0.66), Head(0.4, 0.46, 0.34), Muzzle(0.66, 0.4, 0.2, 0.1), Ears("leaf", 0.34, 0.26, 96, 0.96, 0.1),
                     Legs(0.22, 0.22, foot="pad"), Tail("rope", 0.42, 0.05, 84), fur.sleek(1.0, 0.04, 10), kneels=True),
}


def settled(creature):
    """The description, each part that is not said taken from the build it is like."""
    if creature.like not in LIKE:
        raise ValueError(f"{creature.name}: there is no build {creature.like!r}; there are {', '.join(LIKE)}")
    build = LIKE[creature.like]
    left = {f.name: getattr(build, f.name) for f in fields(Like) if f.name not in ("family", "nose", "kneels") and not getattr(creature, f.name)}
    return replace(creature, **left)


def but(like, part, **said):
    """The part of a build with something else in it: `but("dog", "trunk", rump=0.85)`."""
    return replace(getattr(LIKE[like], part), **said)


# ------------------------------------------------------------------ the body
def whole(v):
    return max(1, round(v))


def hung(turn, out):
    """The tilt, around X, then Y, then Z, of what leans outwards by `out` and is then turned back by `turn` about the vertical."""
    t, o = math.radians(turn), math.radians(out)
    return tuple(math.degrees(v) for v in (math.atan2(math.sin(t) * math.sin(o), math.cos(t)), math.asin(-math.sin(t) * math.cos(o)), math.atan2(-math.sin(o), math.cos(t) * math.cos(o))))


def modelled(creature):
    """The `Beast` of a description."""
    c, build = settled(creature), LIKE[creature.like]
    tall = c.tall
    paint = coats.Painter(c, build.nose)
    a = Beast(c.name, c.coat.ramps(), coats.grown(c.coat, c.grain))
    a.family, a.goes, a.speeds, a.strikes, a.coats = build.family, c.goes, c.speeds, c.strikes, {name: replace(c.coat, **said).ramps() for name, said in c.coat.others.items()}
    a.shaped = {"ear": c.ears.kind, **{f"hump{k}": hump.kind for k, hump in enumerate(c.humps)}}
    a.mounds = {}
    a.gait = dict(walk=24, run=40, bob=0.5, kneels=build.kneels)

    # The trunk: a chest and a rump, one behind the other.
    t = c.trunk
    low, long = t.legs * tall, whole(t.long * tall)
    chest_long = min(max(whole(t.chest * long), 2), long - 2)
    half, front, back = whole(t.wide * tall) / 2, -long / 2, long / 2
    deep = whole(tall - low)
    low = tall - deep
    split = front + chest_long
    rump_low = low + t.waist * deep
    rump_high = whole(t.rump * tall - rump_low)
    rump_half = whole(t.wide * t.hips * tall) / 2
    top = rump_low + rump_high
    paint.body = dict(low=low, top=tall, front=front, back=back, half=half)
    a.bone("body", "root", (0, low + 0.35 * deep, 0))
    a.box("chest", "body", (-half, half, low, tall, front, split), paint.trunk)
    a.box("rump", "body", (-rump_half, rump_half, rump_low, top, split, back), paint.trunk)

    # The head where it is carried, and the neck from the chest to it: its nape goes on from the withers.
    n, h = c.neck, c.head
    wide, high, deep_ = whole(h.wide * tall), whole(h.high * tall), whole(h.long * tall)
    y, z = (1 + n.up) * tall - high / 2, front - n.ahead * tall
    joint = (0, y + 0.42 * high, z - 0.12 * deep_)
    thick = whole(n.thick * tall)
    lean = math.radians(60)
    for _ in range(6):
        root = (0, tall + n.over * tall - 0.5 * thick * math.sin(lean) - 0.25 * deep * math.cos(lean), front + thick * (0.5 * math.cos(lean) + 0.1))
        lean = math.atan2(root[2] - joint[2], joint[1] - root[1])
    far = math.hypot(joint[1] - root[1], joint[2] - root[2])
    reach = whole(far + 0.3 * thick)
    sunk = reach - far
    neck_half = whole(2 * half * n.wide) / 2
    a.bone("neck", "body", root)
    # Of a neck that goes ahead more than up, the sides are as high as it is thick: what is carved round is its nape and its throat.
    stands = far > 1.1 * thick or lean < math.radians(40)
    if stands:
        nape = dict(tilt=(-math.degrees(lean), 0, 0), about=root)
        at = (root[1] - sunk, root[1] - sunk + reach, root[2] - thick / 2, root[2] + thick / 2)
    else:
        nape = dict(tilt=(min(max(90 - math.degrees(lean), -12), 18), 0, 0), about=root)
        # Its throat stays over the chest's own foot: one that lies would have to throw its head back.
        thick = min(thick, whole(root[1] + thick / 2 - low - 0.16 * deep))
        nape_y = tall + n.over * tall
        at = (nape_y - thick, nape_y, root[2] + sunk - reach, root[2] + sunk)
    if n.wide > 1.15:
        a.shaped["throat"] = "ruff"
    a.box("throat", "neck", (-neck_half, neck_half, *at), paint.neck, **nape)
    if c.mane:
        up_, w = whole(c.mane.high * tall), whole(c.mane.wide * tall) / 2
        if stands:
            a.box("mane", "neck", (-w, w, at[0] + 0.35 * reach, at[0] + 0.35 * reach + whole(0.68 * reach), at[3] - 0.4, at[3] - 0.4 + up_), paint.mane, **nape)
        else:
            a.box("hackle", "neck", (-w, w, at[1] - 0.4, at[1] - 0.4 + up_, at[2] + 0.2, at[2] + 0.2 + whole(0.9 * reach)), paint.mane, **nape)

    a.bone("head", "neck", joint)
    drops = dict(tilt=(-h.drops, 0, 0), about=joint)
    a.box("face", "head", (-wide / 2, wide / 2, y, y + high, z - deep_, z), paint.head, **drops)
    m = c.muzzle
    mw, mh, ml = whole(m.wide * wide), min(whole(m.high * high), high - 1), whole(m.long * deep_)
    chin, nose = y + m.low * high + 0.1, z - deep_ - ml
    a.box("muzzle", "head", (-mw / 2, mw / 2, chin, chin + mh, nose, z - deep_), paint.muzzle, **drops)

    def on_head(at, tilt):
        """A box of the head leans with it, about a place of its own."""
        if not h.drops:
            return dict(tilt=tilt, about=at)
        s, k = math.sin(math.radians(-h.drops)), math.cos(math.radians(-h.drops))
        dy, dz = at[1] - joint[1], at[2] - joint[2]
        return dict(tilt=(tilt[0] - h.drops, *tilt[1:]), about=(at[0], joint[1] + k * dy - s * dz, joint[2] + s * dy + k * dz))

    def placed(name, size, at, tilt, painter):
        """A pair of boxes that grow from `at` upwards, before they lean."""
        w, l, d = size
        said = on_head(at, tilt)
        x, yy, zz = said["about"]
        a.pair(name, "head", (x - w / 2, x + w / 2, yy - 0.3, yy - 0.3 + l, zz - d / 2, zz + d / 2), painter, **said)
        return said

    e = c.ears
    if e.long:
        ear_w, ear_l = whole(e.wide * tall), whole(e.long * tall)
        x_, z_, lies = e.at * (wide / 2 - 0.3), z - 0.3 * deep_, (0, 0, -e.out)
        if e.turn:
            # Held by its front edge, in the middle of the head, or it would lie on the neck.
            laid = math.radians(e.turn)
            x_, z_, lies = x_ + 0.5 * ear_w * math.cos(laid), z - 0.56 * deep_ + 0.5 * ear_w * math.sin(laid), hung(e.turn, e.out)
        placed("ear", (ear_w, ear_l, 1), (x_, y + high - e.low * high, z_), lies, paint.ear)
    if h.dome:
        # As broad as the skull, and deep enough in it that the brow, which is carved lower, still holds it: no step shows, as one would under a hat.
        over, dw = h.dome * tall, max(wide - 1, 1)
        dh = whole(over + 0.2 * high)
        a.shaped["dome"] = "crown"
        a.box("dome", "head", (-dw / 2, dw / 2, y + high + over - dh, y + high + over, z - deep_ + 0.1, z + 0.1), paint.hump, **drops)

    if h.cheeks:
        placed("cheek", (max(whole(0.22 * wide), 1), whole(h.cheeks * tall), max(whole(0.45 * deep_), 1)), (0.5 * wide + 0.1, y + 0.62 * high - whole(h.cheeks * tall), z - 0.38 * deep_), (0, 0, 7), paint.cheek)
    if c.mane and c.mane.lock:
        w, l = whole(c.mane.wide * tall), whole(c.mane.lock * tall)
        said = on_head((0, y + high - 0.3, z - 0.45 * deep_), (38, 0, 0))
        x_, yy, zz = said["about"]
        a.box("forelock", "head", (-w / 2, w / 2, yy - 0.2, yy - 0.2 + l, zz - w / 2, zz + w / 2), paint.mane, tilt=(-142 - h.drops, 0, 0), about=said["about"])

    def curve(name, bends, long_, thick_, start, out, opens, painter, ahead=False, tines=0.0):
        """Boxes one after the other, each leant as it says: a horn, a tusk, a trunk of a nose."""
        x, yy, zz = start
        part = long_ / len(bends)
        for k, lean_ in enumerate(bends):
            w = whole(thick_ * (1 - 0.66 * k / len(bends))) if thick_ >= 1.5 else 1
            aside = out + opens * k
            l = whole(part + 0.3)
            pitch = -lean_ if ahead else lean_
            a.pair(f"{name}{k}", "head", (x - w / 2, x + w / 2, yy - 0.3, yy - 0.3 + l, zz - w / 2, zz + w / 2), painter(k / len(bends)), tilt=(pitch, -aside, 0) if ahead else (pitch, 0, -aside), about=(x, yy, zz))
            if tines and k < len(bends) - 1:
                # The first one over the brow, the longest; the others where it bends.
                up_ = 0.3 * l if k == 0 else l - 0.8
                u, v = math.radians(pitch), math.radians(aside)
                fx, fy, fz = x + up_ * math.sin(v), yy + up_ * math.cos(u) * math.cos(v), zz + up_ * math.sin(u) * math.cos(v)
                a.pair(f"tine{k}", "head", (fx - 0.5, fx + 0.5, fy - 0.2, fy - 0.2 + whole(tines * (1 - 0.2 * k)), fz - 0.5, fz + 0.5), painter(0.7), tilt=(-62 + 14 * k, 0, -0.5 * aside), about=(fx, fy, fz))
            u, v = math.radians(pitch), math.radians(aside)
            step = l - 0.5
            if ahead:
                # What goes ahead heads to a side, as one walks; what stands leans to it.
                x, yy, zz = x - step * math.sin(u) * math.sin(v), yy + step * math.cos(u), zz + step * math.sin(u) * math.cos(v)
                continue
            x, yy, zz = x + step * math.sin(v), yy + step * math.cos(u) * math.cos(v), zz + step * math.sin(u) * math.cos(v)

    if c.horns:
        r = c.horns
        at = on_head((r.at * wide / 2, y + r.root * high - 0.2, z - (1 - r.back) * deep_), (0, 0, 0))["about"]
        curve("horn", r.bend, r.long * tall, r.thick * tall, at, r.out, r.opens, paint.horn, tines=r.tines * tall)
    if c.tusks:
        r = c.tusks
        at = on_head((mw / 2 + 0.1, chin + 0.6, nose + 0.5 * ml), (0, 0, 0))["about"]
        curve("tusk", r.bend, r.long * tall, r.thick * tall, at, r.out, r.opens, paint.tusk, ahead=True)
    if c.proboscis:
        r = c.proboscis
        yy, zz, part = chin + 0.75 * mh, nose + 0.35 * ml, r.long * tall / len(r.bend)
        for k, lean_ in enumerate(r.bend):
            w, l = whole(r.thick * tall * (1 - 0.16 * k)), whole(part + 0.6)
            a.box(f"proboscis{k}", "head", (-w / 2, w / 2, yy + 0.5 - l, yy + 0.5, zz - w / 2, zz + w / 2), paint.nose, tilt=(lean_, 0, 0), about=(0, yy, zz))
            yy, zz = yy - (l - 0.7) * math.cos(math.radians(lean_)), zz - (l - 0.7) * math.sin(math.radians(lean_))
    if c.beard:
        bl, bw = whole(c.beard * tall), whole(0.5 * mw)
        a.box("beard", "head", (-bw / 2, bw / 2, chin + 0.5 - bl, chin + 0.5, z - deep_ - bw / 2, z - deep_ + bw / 2 + 0.3), paint.mane, **drops)

    # What its back carries.
    for k, hump in enumerate(c.humps):
        hl, sinks = whole(hump.long * long), 0.25 * deep
        hh = whole(hump.high * tall + sinks)
        mid = max(front + hump.at * long, front + hl / 2 + 0.02 * long)
        hw = whole(2 * half * hump.wide) / 2
        ground = tall if mid < split else top
        a.mounds[f"hump{k}"] = ground
        a.box(f"hump{k}", "body", (-hw, hw, ground + hump.high * tall - hh, ground + hump.high * tall, mid - hl / 2, mid + hl / 2), paint.hump)
    if c.spines:
        s = c.spines
        for k in range(s.many):
            at = front + long * (s.from_ + (s.to - s.from_) * k / max(s.many - 1, 1))
            sl, sw = whole(s.long * tall * (1 - 0.5 * abs(2 * k / max(s.many - 1, 1) - 0.7))), whole(s.thick * tall)
            ground = (tall if at < split else top) - 0.6
            a.box(f"thorn{k}", "body", (-sw / 2, sw / 2, ground, ground + sl, at - sw / 2, at + sw / 2), paint.spine, tilt=(s.lean, 0, 4 if k % 2 else -4), about=(0, ground, at))

    # The tail.
    r = c.tail
    tw, tl = whole(r.thick * tall), whole(r.long * tall)
    ty = top - 0.16 * rump_high - 0.3
    a.bone("tail", "body", (0, ty, back))
    if r.kind == "bob":
        a.box("bob", "tail", (-tw / 2, tw / 2, ty - tw / 2, ty + tw / 2, back - 0.4, back - 0.4 + max(tl, 1)), paint.tail, tilt=(r.hangs, 0, 0), about=(0, ty, back))
    elif r.kind == "hair":
        a.box("dock", "tail", (-tw / 2, tw / 2, ty + 0.4 - tl, ty + 0.4, back - 0.3, back - 0.3 + tw), paint.tail_end, tilt=(r.hangs - 90, 0, 0), about=(0, ty, back))
    elif r.kind == "rope":
        tuft = max(whole(0.34 * tl), 2)
        lean_ = -(90 - r.hangs)
        wide_tuft = tw + 1 if tw < 3 else tw
        a.box("rope", "tail", (-tw / 2, tw / 2, ty + 0.4 - (tl - tuft), ty + 0.4, back, back + tw), paint.tail, tilt=(lean_, 0, 0), about=(0, ty, back))
        a.box("tuft", "tail", (-wide_tuft / 2, wide_tuft / 2, ty + 0.6 - tl, ty + 0.6 - tl + tuft, back + (tw - wide_tuft) / 2, back + (tw + wide_tuft) / 2), paint.tail_end, tilt=(lean_, 0, 0), about=(0, ty, back))
    else:
        name, first = ("brush", 0.52) if r.kind == "brush" else ("whip", 0.5)
        one = max(whole(first * tl), 2)
        two = max(tl - one, 2) + 1
        u = math.radians(r.hangs)
        end = (0, ty - (one - 1) * math.sin(u), back - 0.5 + (one - 1) * math.cos(u))
        a.bone("tail_end", "tail", end)
        thin = max(tw - 1, 1) if r.kind == "brush" else tw
        a.box(name, "tail", (-tw / 2, tw / 2, ty - tw / 2, ty + tw / 2, back - 0.5, back - 0.5 + one), paint.tail, tilt=(r.hangs, 0, 0), about=(0, ty, back - 0.5))
        a.box(f"{name}_end", "tail_end", (-thin / 2, thin / 2, end[1] - thin / 2, end[1] + thin / 2, end[2] - 0.5, end[2] - 0.5 + two), paint.tail_end, tilt=(r.hangs - r.lifts, 0, 0), about=end)

    # The legs, under the two ends of the trunk, flush with its sides.
    g = c.legs
    for name, thick_, under, belly, ahead, side_ in (("front", 1.0, front, low, 1, half), ("hind", g.hind, back, rump_low, -1, rump_half)):
        w, d = whole(g.wide * tall * thick_), whole(g.deep * tall * thick_)
        up = whole(belly + 0.12 * deep)
        x = max(side_ - w / 2 - 0.15, w / 2 + 0.15)
        a.leg(name, x, under + ahead * (d / 2 + 0.07 * long), up, up * (0.5 if ahead > 0 else 0.55), paint.leg, w=w, d=d, back=ahead < 0)
    unstuck(a)
    return a


def unstuck(beast):
    """Where two boxes that do not lean would show in one place, one grows by a hair."""
    flat = [b for b in beast.boxes if b.tilt == (0, 0, 0)]
    legs = [limb[0] for limb in beast.limbs]
    side = lambda b, k, way: b.b[2 * k + (way > 0)] + way * b.grow

    def stuck(a, b):
        for k in range(3):
            if all(min(side(a, j, 1), side(b, j, 1)) - max(side(a, j, -1), side(b, j, -1)) > 0.05 for j in range(3) if j != k) and any(abs(side(a, k, way) - side(b, k, way)) < NEAR for way in (1, -1)):
                return True
        return False
    for _ in range(40):
        found = next((a for i, a in enumerate(flat) for b in flat[i + 1:] + legs if stuck(a, b)), None)
        if found is None:
            return
        found.grow += STEP
    raise ValueError(f"{beast.name}: boxes that stay in one place")
