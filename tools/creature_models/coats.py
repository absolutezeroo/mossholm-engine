"""What an animal of the modeller wears, in a few words: its colours, and its marks said of the body and not of a texel.

    Coat(coat="#b98a52", belly="#e6d8bd", feet="#4a3a2c", marks=(Stripes("#2b2320"),), others={"white": dict(coat="#e9e4da")})

The colours that are not said are made out of those that are. The hair, the light and the border of two colours are laid by `covering.py`, as on every animal."""
from dataclasses import dataclass, field

from beasts import FINE, eye, ragged, side  # (it adds `tools/pixel_art/` to the path)
import palette
import fur
from fur import Lay, hung
from markings import patch, spots, stripes, waver


@dataclass(frozen=True)
class Stripes:
    colour: str
    every: float = 3.4        # units from one to the next
    wide: float = 1.3
    reach: float = 0.9        # how far down the flank they go
    legs: bool = True
    seed: int = 0


@dataclass(frozen=True)
class Spots:
    colour: str
    apart: float = 3.0
    wide: float = 1.7
    legs: bool = True
    seed: int = 5


@dataclass(frozen=True)
class Patches:
    """Large ones that melt together: [(how far along the body, how far up, half its length, half its height)], shares of the trunk, on both sides."""
    colour: str
    at: tuple = ((0.25, 0.6, 0.16, 0.3), (0.75, 0.55, 0.14, 0.34))


@dataclass(frozen=True)
class Saddle:
    """Darker over the back, `down` the flank, its border ragged."""
    colour: str
    down: float = 0.4
    from_: float = 0.0
    to: float = 1.0


@dataclass(frozen=True)
class Skirt:
    """Long hair that hangs from its flanks, its shoulders and its rump, over the top of its legs."""
    colour: str
    up: float = 0.34          # how far up the flank it starts
    shoulder: float = 0.26    # by how much higher on its shoulders and its chest
    down: float = 0.3         # how far down its legs the last of it starts: its locks go on from there
    hair: Lay = Lay(8.0, 1.6, 0.6, 0.35, 0.0, 0.4)


@dataclass(frozen=True)
class Coat:
    coat: str = "#9a7c5c"
    back: str = ""            # a line along its spine
    belly: str = ""
    belly_up: float = 0.18    # how far it comes up the flank
    face: str = ""            # its head, when it is not as its coat
    muzzle: str = ""
    nose: str = "#211a19"
    mane: str = ""            # its neck, its hump, its beard
    mane_hair: Lay = None     # how it hangs, when it is long
    mane_back: float = 0.0    # how far back along the trunk it thins out into the coat; 0, it ends with the hump
    crown: float = 0.0        # how far down its brow the mane falls, of the height of its head: farther at the back
    ears: str = ""            # inside them
    feet: str = ""
    feet_up: float = 0.3      # how far up the leg
    hoof: str = "#33291f"
    horn: str = "#cbb994"
    horn_tip: str = "#4d3f33"
    tail_end: str = ""
    iris: str = ""
    marks: tuple = ()
    others: dict = field(default_factory=dict)   # {name: what is otherwise}

    def ramps(self):
        """The colour of each of the names the painter uses."""
        darker = paler = palette.shifted
        coat = self.coat
        out = {"coat": coat, "deep": self.back or darker(coat, -0.10), "belly": self.belly or paler(coat, 0.10), "face": self.face or coat, "jaw": self.muzzle or self.belly or paler(coat, 0.05),
               "mane": self.mane or coat, "nose": self.nose, "ear": self.ears or self.back or darker(coat, -0.06), "sock": self.feet or coat, "hoof": self.hoof, "horn": self.horn, "tip": self.horn_tip,
               "tusk": "#e9dfc8", "claw": "#d8cba8", "end": self.tail_end or self.back or darker(coat, -0.10), "eye": "#17110f", "glint": "#f6eee0",
               "line": darker(self.face or coat, -0.07), "iris": self.iris or "#17110f", "dark": darker(coat, -0.32)}
        for k, mark in enumerate(self.marks):
            out[NAMES[type(mark)] + (str(k) if k else "")] = mark.colour
        return out


# Names that `anatomy.KEPT` keeps where they are drawn, but for the large ones, whose border is of hair.
NAMES = {Stripes: "stripe", Spots: "spot", Patches: "patch", Saddle: "saddle", Skirt: "skirt"}


# The hair of each build of `modeller.LIKE`, and those whose nose is two nostrils and no pad.
GRAINS = {"dog": fur.fur(3, 0.9), "cat": fur.sleek(0.95, 0.1, 10, 1.2, 0.6), "deer": fur.sleek(1.1, 0.03, 12), "horse": fur.sleek(1.1, 0.03, 12),
          "ox": fur.sleek(0.9, long=0.9, wide=0.8), "boar": fur.fur(3, 0.8), "bear": fur.fur(3, 1.0), "elephant": fur.sleek(1.0, 0.04, 10)}
NOSTRILS = {"deer", "horse", "ox", "boar"}


def grown(coat, grain):
    """What covers an animal in this coat: `grain`, and over it the hair of the coat that hangs."""
    falls = {NAMES[type(mark)] + (str(k) if k else ""): mark.hair for k, mark in enumerate(coat.marks) if isinstance(mark, Skirt)}
    if coat.mane and coat.mane_hair:
        falls["mane"] = coat.mane_hair
    return hung(falls, grain) if falls else grain


class Painter:
    """Says which colour each texel of a described animal is."""

    def __init__(self, creature, nose="pad"):
        """`nose`: "pad", as a dog's, or "nostrils"."""
        self.c, self.coat, self.body, self.pad = creature, creature.coat, None, nose == "pad"
        light = lambda colour: palette.to_oklch(colour)[0]
        ramps = self.coat.ramps()
        self.mouth = "dark" if light(ramps["dark"]) < light(ramps["jaw"]) - 0.05 else "nose"

    # ------------------------------------------------------------------ marks
    def mark(self, t, leg=False, along=None):
        """`along`: a place along the part, for bars that go across it and not across the trunk."""
        b = self.body
        across, along, up = along, (t.z - b["front"]) / (b["back"] - b["front"]), (t.y - b["low"]) / (b["top"] - b["low"])
        for k, mark in enumerate(self.coat.marks):
            name = NAMES[type(mark)] + (str(k) if k else "")
            if isinstance(mark, Stripes) and (mark.legs or not leg):
                if leg:
                    at = t.y + 0.5 * waver(t.x, t.y, t.z, 3.5)
                    if at % mark.every < 0.8 * mark.wide and t.y > 2:
                        return name, 0.58
                elif across is not None:
                    if (across + 0.7 * waver(t.x, t.y, t.z, 3.5)) % mark.every < mark.wide:
                        return name, 0.58
                elif t.face != "down" and stripes(t, mark.every, mark.wide, mark.reach, mark.seed):
                    return name, 0.58
            elif isinstance(mark, Spots) and (mark.legs or not leg) and t.face != "down" and spots((t.x, t.y, t.z), mark.apart, mark.wide * (0.75 if leg else 1), mark.seed):
                return name, 0.6
            elif isinstance(mark, Patches) and not leg and t.face != "down":
                long, high = b["back"] - b["front"], b["top"] - b["low"]
                blobs = [(s * b["half"], b["low"] + u * high, b["front"] + a * long, 0.9 * b["half"], h * high, w * long) for a, u, w, h in mark.at for s in (1, -1)]
                if patch((t.x, t.y, t.z), blobs, 0.12):
                    return name, 0.58
            elif isinstance(mark, Saddle) and not leg and mark.from_ <= along + 0.05 * waver(t.x, t.y, t.z, 3.0) * (mark.to < 1 or mark.from_ > 0) <= mark.to and (t.face == "up" or t.face != "down" and up > 1 - mark.down - 0.12 * waver(t.x, t.y, t.z)):
                return name, 0.58
            elif isinstance(mark, Skirt) and (found := self.skirt(t, mark, leg, along, up)) is not None:
                return name, found
        return None

    def skirt(self, t, mark, leg, along, up):
        """How light the hair of a skirt is that grows here; None where none does."""
        if leg:
            if t.face == "up":
                return None
            over = t.y - ((1 - mark.down) * t.box.h + 1.8 * waver(t.x, 0, t.z, 4.0))
            return 0.47 if over > 0 else None
        line = mark.up + mark.shoulder * max(0, 1 - along / 0.4) ** 1.5 + 0.1 * max(0, (along - 0.75) / 0.25) + 0.07 * waver(t.x, t.y, t.z, 6.0)
        if t.face == "up" or up > line:
            return None
        return 0.47 if t.face == "down" else 0.60 - 0.13 * min(max((line - up) / line, 0), 1)

    def maned(self, t):
        """Whether its mane, which comes back from its neck over its withers, is still there: farther back the higher."""
        b, c = self.body, self.coat
        up = (t.y - b["low"]) / (b["top"] - b["low"])
        return (t.z - b["front"]) / (b["back"] - b["front"]) < c.mane_back * min(0.45 + 0.55 * up, 1.1) + 0.07 * waver(t.x, t.y, t.z, 4.0)

    def crowned(self, t):
        """Whether the hair of its crown falls so far down its head: a fringe on its brow, and behind its cheeks down to its neck."""
        c = self.coat
        if not (c.mane and c.crown):
            return False
        back = (t.z - t.box.b[4]) / t.box.d
        falls = c.crown * (1 + 0.15 * waver(t.x, 0, t.z, 9.0)) + 0.9 * max(0, back - 0.45) ** 1.3
        return t.face == "up" or t.y > t.box.b[3] - falls * t.box.h

    # ------------------------------------------------------------------ parts
    def trunk(self, t):
        b, c = self.body, self.coat
        if c.mane and c.mane_back and t.face != "down" and t.y > b["low"] + 0.4 * (b["top"] - b["low"]) and self.maned(t):
            return "mane", 0.57
        if c.belly and (t.face == "down" or t.face != "up" and t.y < b["low"] + c.belly_up * (b["top"] - b["low"]) + ragged(t, 1.6)):
            return "belly", 0.53
        if found := self.mark(t):
            return found
        along = (t.z - b["front"]) / (b["back"] - b["front"]) + 0.04 * ragged(t, 1.0)
        if t.face == "up" and abs(t.x) < max(0.14 * b["half"], 0.6) + 0.4 * ragged(t, 1.0) or t.face == "down" and abs(t.x) < 0.55 * b["half"] + ragged(t, 1.2) and 0.08 < along < 0.92:
            return "deep", 0.58
        return "coat", 0.55

    def neck(self, t):
        if self.coat.mane:
            return "mane", 0.5 if t.face == "down" else 0.57
        stands = t.box.h > t.box.d          # else its throat is under it
        low = t.z - t.box.b[4] if stands else t.y - t.box.b[2]
        if self.coat.belly and (t.face == ("north" if stands else "down") or side(t) and low < 0.6 + ragged(t, 1.4)):
            return "belly", 0.55
        nape = t.face == ("south" if stands else "up") and abs(t.x) < 1
        return self.mark(t, along=t.y if stands else t.z) or ("deep" if nape else "coat", 0.57)

    def hump(self, t):
        if self.coat.mane_back and t.box.name != "dome" and not self.maned(t):
            return self.mark(t) or ("coat", 0.58)
        return ("mane", 0.57) if self.coat.mane else self.mark(t) or ("coat", 0.58)

    def mane(self, t):
        return self.mark(t, along=t.y if t.box.h > t.box.d else t.z) or ("mane", 0.5)

    def cheek(self, t):
        low = t.y < t.box.b[2] + 0.34 * t.box.h + ragged(t, 0.8)
        if low and any(isinstance(m, Stripes) for m in self.coat.marks):
            return "stripe", 0.58
        return ("belly" if self.coat.belly and t.y < t.box.b[2] + 0.62 * t.box.h + ragged(t, 0.8) else "face"), 0.6

    def leg(self, t):
        c, foot = self.coat, self.c.legs.foot
        if foot == "hoof" and t.y < 1.5:
            return "hoof", 0.32 if t.face == "north" and t.w > 1 and abs(t.fcol - (t.fw - 1) / 2) < 1 else 0.5
        if foot == "pad" and t.fw >= 16:
            # So broad a foot has nails, and no claws.
            if nail(t):
                return "claw", 0.25 if t.frow == t.fh - 1 else 0.36
        elif foot in ("claw", "pad") and t.y < 1 and t.face == "north" and t.fcol % 2:
            return "claw", 0.6
        if c.feet and t.y < c.feet_up * t.box.h - ragged(t):
            return "sock", 0.52
        return self.mark(t, leg=True) or ("coat", 0.43 if t.face == "south" else 0.53)

    def head(self, t):
        h, m = self.c.head, self.c.muzzle
        muzzle = min(round(m.high * t.box.h), t.box.h - 1) + m.low * t.box.h
        if h.eyes == "front":
            # Above its muzzle, or the muzzle would hide them.
            if found := ahead(t, max(min(round(h.eye * t.box.h), int(t.box.h - muzzle) - 1), 0), self.coat.iris):
                return found
        elif side(t):
            row = round(h.eye * t.box.h)
            if t.box.h < 5:
                c, r = t.ffront - FINE, t.frow - FINE * row
                if 0 <= c < 3 and 0 <= r < 2:
                    return ("glint", 0.9) if (c, r) == (1, 0) else ("eye", 0.25)
                if 0 <= c < 3 and r == -1:
                    return "dark", 0.35
            elif found := eye(t, min(1, t.box.d - 2), row, "dark", "iris" if self.coat.iris else None):
                return found
        # Its throat comes up its cheeks a little: a colour that stops at an edge shows the box.
        if t.face == "north" and t.frow >= t.fh - FINE * muzzle or t.face == "down" or side(t) and t.y < t.box.b[2] + 0.1 * t.box.h + ragged(t, 0.9 * max(1, t.box.h / 10)):
            return "jaw", 0.58
        if self.crowned(t):
            return "mane", 0.57
        return self.mark_head(t) or ("face", 0.6)

    def mark_head(self, t):
        for k, mark in enumerate(self.coat.marks):
            name = NAMES[type(mark)] + (str(k) if k else "")
            if isinstance(mark, Stripes):
                if t.face in ("up", "north") and abs(t.x) > 0.5 and int(abs(t.x) * FINE) % 4 == 2 and (t.face == "up" or t.frow < FINE):
                    return name, 0.6
                if side(t) and t.ffront > 0.5 * t.fw + ragged(t, 1.5) and (t.frow + t.ffront // 3) % 5 < 2:
                    return name, 0.6
            if isinstance(mark, Spots) and t.face == "up" and spots((t.x, t.y, t.z), 0.8 * mark.apart, 0.7 * mark.wide, mark.seed):
                return name, 0.6
        return None

    def muzzle(self, t):
        if self.c.proboscis:
            return "face", 0.58
        high = t.fh
        if t.face == "north":
            if not self.pad:
                if t.frow == 1 + (high > 5) and t.fcol in ((1, t.fw - 2) if t.fw > 4 else (0, t.fw - 1)):
                    return "nose", 0.35
                return "jaw", 0.6 if t.frow else 0.7
            return ("nose", 0.7 if t.frow == 0 else 0.45) if t.frow < 0.5 * high and 0 < t.fcol < t.fw - 1 else ("jaw", 0.55)
        if t.face == "up":
            return ("nose", 0.6) if self.pad and t.frow < 1 else ("face", 0.62)
        if side(t) and t.frow == round(0.66 * high) and t.ffront < 0.75 * t.fw:
            return self.mouth, 0.3
        return ("face" if side(t) and t.frow < 0.34 * high else "jaw"), 0.58

    def nose(self, t):
        # Folds across it, that go round it and break here and there.
        if t.frow % 6 == 4 and t.face not in ("up", "down") and waver(t.x, 2 * t.y, t.z, 6.0) < 0.3:
            return "line", 0.55
        return "face", 0.57

    def ear(self, t):
        rim = max(1, 0.16 * min(t.fw, t.fh) + (ragged(t, 2) if t.fw > 8 else 0))
        inside = t.face == "north" and min(t.frow, t.fcol, t.fw - 1 - t.fcol) >= rim
        tip = t.y > t.box.b[3] - 0.5 - (ragged(t, 0.16 * t.box.h) if t.box.h > 4 else 0)
        return ("ear", 0.55) if inside else ("deep" if tip else "face", 0.58)

    def horn(self, share):
        """`share`: how far up the horn the part is."""
        def paint(t):
            if share > 0.6:
                return "tip", 0.5 + 0.2 * (t.frow / max(t.fh, 1))
            return "horn", 0.2 if t.frow % 4 == 1 and t.face not in ("up", "down") else 0.55
        return paint

    def tusk(self, share):
        return lambda t: ("tusk", 0.5 + 0.12 * share)

    def spine(self, t):
        return ("horn", 0.62) if t.frow < 2 or t.face == "up" else ("tip", 0.55)

    def tail(self, t):
        if self.coat.belly and t.face == "down" and self.c.tail.kind == "brush":
            return "belly", 0.55
        return next(((NAMES[type(m)] + (str(k) if k else ""), 0.58) for k, m in enumerate(self.coat.marks) if isinstance(m, Stripes) and t.face in ("east", "west", "up", "down") and (t.z if t.box.d > t.box.h else t.y) % m.every < m.wide), None) \
            or ("deep" if t.face == "up" else "coat", 0.56)

    def tail_end(self, t):
        far = t.z > t.box.b[4] + 0.45 * t.box.d + ragged(t, 1.2) if t.box.d > t.box.h else True
        return ("end", 0.55) if far else self.tail(t)


def nail(t, many=4):
    """Whether the texel is on one of the nails at the front of a broad foot: as many as said, rounded at the top, a gap between two."""
    if t.face != "north":
        return False
    wide = t.fw / many
    within, up = t.fcol % wide, t.fh - 1 - t.frow
    return up < 4 and (0.6 if up < 3 else 1.6) <= within < wide - (0.6 if up < 3 else 1.6)


def ahead(t, row, iris):
    """Eyes that look ahead: at the edge of the front of the head, each two texels high, with a lid over it."""
    r = t.frow - FINE * row
    if t.face != "north" or not -1 <= r < FINE:
        return None
    f = min(t.fcol, t.fw - 1 - t.fcol) - (t.w > 4)
    if r == -1:
        return ("dark", 0.35) if 0 <= f < 3 else None
    if not 0 <= f < 3:
        return None
    if (r, f) == (0, 1):
        return "eye", 0.25
    if not iris:
        return ("glint", 0.9) if (r, f) == (0, 0) else ("eye", 0.25)
    return ("eye", 0.25) if f == 1 else ("iris", 0.62)
