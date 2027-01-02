"""The rules that pictures, coats and motions are measured by: each has a name that never changes, a gravity and a reason.

A fault is its text, so it prints as it is, and knows its rule and what was measured. What is meant in one picture is an
`Excuse`: it names the rule, says why, and how far it goes. Past that, or once nothing is left to excuse, it is told."""
from dataclasses import dataclass

# Goes up when a limit or a rule changes: a review says under which rules it was made. `check` measures again all the same.
VERSION = 5

BLOCKS = "blocks"   # the picture enters no pack
WARNS = "warns"     # to be looked at, and answered in the notes: it may be right
TELLS = "tells"     # a number that helps to see


@dataclass(frozen=True)
class Rule:
    gravity: str
    # What it is of: item, block, face, plant, coat, motion.
    of: tuple
    why: str


ALL = ("item", "block", "face", "plant")
RULES = {
    "nothing_drawn": Rule(BLOCKS, ALL, "an empty picture is a hole in the game"),
    "excessive_palette": Rule(BLOCKS, (*ALL, "coat"), "each matter needs 4 or 5 tones; more is a gradient, or noise"),
    "enlarged": Rule(BLOCKS, ("item",), "a picture of half the size made larger: twice the pixels, and nothing more to see"),
    "isolated_pixels": Rule(BLOCKS, (*ALL, "coat"), "a pixel alone is a glint when there are few, dirt when there are many"),
    "visible_seam": Rule(BLOCKS, ("block",), "two blocks side by side show a line between them"),
    "repeated_landmark": Rule(BLOCKS, ("block",), "a stain is counted from block to block, and the wall becomes a grid"),
    "incorrect_transparency": Rule(BLOCKS, ("item",), "an item's edge is sharp, whatever is behind it"),
    "doubled_corners": Rule(BLOCKS, ("item",), "a thin line that thickens at its corners looks like stairs"),
    "cut_by_edge": Rule(BLOCKS, ("item",), "what goes out of its picture looks broken in a slot"),
    "broken_outline": Rule(BLOCKS, ("item",), "the light comes from the upper left: the other edge is the dark one"),
    "no_volume": Rule(BLOCKS, ("item",), "without a darker edge away from the light, the thing is flat"),
    "insufficient_contrast": Rule(WARNS, ("block",), "a matter of its kind has more: from a few blocks it is one plain colour"),
    "excessive_contrast": Rule(WARNS, ("block",), "a matter of its kind has less: a wall of it tires the eye"),
    "inconsistent_density": Rule(WARNS, ("block",), "its marks are much larger or smaller than those of its kind"),
    "directional_bias": Rule(WARNS, ("block",), "its marks run one way, where those of its kind do not"),
    "artificial_gradient": Rule(WARNS, ("block",), "it gets lighter from one side to the other: a formula, not a matter"),
    "lost_at_distance": Rule(WARNS, ("block",), "what makes it known is gone at 16 blocks"),
    "too_alike": Rule(WARNS, ALL, "the same drawing in other tones: two matters of one world differ by their shape"),
    "crumbled": Rule(WARNS, ("item",), "patches of one or two pixels say nothing of a form: a formula leaves them, a hand gathers them"),
    "stuttering_curve": Rule(WARNS, ("item",), "the steps of a curve lengthen or shorten one after the other, never by turns"),
    "stacked_tones": Rule(WARNS, ("item",), "two tones whose runs end together show the grid, not the thing"),
    "combed": Rule(BLOCKS, ("coat",), "marks that all run down are bark, not hair"),
    "marking_cut": Rule(BLOCKS, ("coat",), "a marking goes on over the edge of a box"),
    "flat_light": Rule(BLOCKS, ("coat",), "the light comes from above: a back is paler than a belly"),
    "lopsided_light": Rule(BLOCKS, ("coat",), "the light comes from above, never from one side"),
    "into_the_ground": Rule(BLOCKS, ("motion",), "what goes under the ground is seen to vanish"),
    "foot_slides": Rule(BLOCKS, ("motion",), "a foot that is down stays where it is"),
    "loop_jumps": Rule(BLOCKS, ("motion",), "a clip that is played again begins where it ended"),
    "joint_snaps": Rule(BLOCKS, ("motion",), "a joint that fast is elsewhere, and is not seen to move"),
    "hangs_in_the_air": Rule(BLOCKS, ("motion",), "one that rests has its weight on the ground, and its shadow under it"),
    "half_turn": Rule(BLOCKS, ("motion",), "the shortest way to a pose a half turn away changes side as the animal breathes"),
    "hurried_legs": Rule(BLOCKS, ("motion",), "an animal's legs have a pace of their own, by their length"),
    "walks_on_air": Rule(BLOCKS, ("motion",), "in a walk one foot is always down"),
}


class Fault(str):
    """What is wrong, in words; with `rule`, its name, `value`, what was measured, and `at`, the part it is of."""

    def __new__(cls, rule, text, value=0.0, at=None):
        if rule not in RULES:
            raise ValueError(f"no rule is named {rule}")
        self = super().__new__(cls, text)
        self.rule, self.value, self.at = rule, float(value), at
        return self

    @property
    def gravity(self):
        return RULES[self.rule].gravity

    def said(self):
        """For a report."""
        return {"rule": self.rule, "gravity": self.gravity, "value": round(self.value, 4), "text": str(self), **({"at": self.at} if self.at else {})}


@dataclass(frozen=True)
class Excuse:
    rule: str
    why: str
    # The most that is meant; None for a rule that measures nothing.
    most: float | None = None
    # The one part it is of.
    at: str | None = None

    def __post_init__(self):
        if self.rule not in RULES:
            raise ValueError(f"no rule is named {self.rule}")
        if len(self.why.split()) < 3:
            raise ValueError(f"{self.rule}: say why it is meant")

    def covers(self, fault):
        return fault.rule == self.rule and (self.at is None or self.at == fault.at) and (self.most is None or fault.value <= self.most)


def judge(faults, excuses=()):
    """(what blocks, what warns, the excuses that nothing needs any more)."""
    left = [fault for fault in faults if not any(excuse.covers(fault) for excuse in excuses)]
    idle = [excuse for excuse in excuses if not any(excuse.covers(fault) for fault in faults)]
    return [f for f in left if f.gravity == BLOCKS], [f for f in left if f.gravity != BLOCKS], idle
