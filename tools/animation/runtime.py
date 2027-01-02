"""What the game makes of the clips, played here: the tables it reads them into, how one fades into another, what an act does over the
steps, the speed of a body and the way it turns. A clip without a fault may slide, jolt or snap as it gives way to the next one:
only this shows it.

It follows `crates/game_client/src/character/animation/` (`clips.rs`, `fades.rs`, `creature.rs`, `animation.rs`) and the ground of
`game_sim` (`physics/player.rs`). `test_runtime.py` reads their constants in the code: one that changes there fails here."""
import math
from dataclasses import dataclass, field

import numpy as np

RATE = 240.0                 # samples a second of a table (`clips.rs`)
FADE = 0.2                   # seconds a movement takes to come in (`fade_ms`, `animation.rs`)
IDLE_MAX_SPEED = 0.5
SETS_OFF = 0.25              # seconds, for an act as its body sets off (`creature.rs`)
TURN_RATE = 6.0              # how fast a creature is drawn turning (`CreatureSettings`)
TICKS = 30.0                 # of the simulation, a second
GROUND = 43780 / 65536       # of its speed a body keeps at each of them
JUMP_FADE = 0.08             # into `jump_start` and `land` (`jump_fade_ms`)
ONCE = ("jump_start", "land")
FALLS = 3.0                  # blocks a second down, past which one that left the ground falls (`fall_min_speed`)
GRAVITY = 28.0               # blocks a second a second, near enough for a picture of a jump
HEAD = (70.0, 7.0)           # how far a head turns to a side, in degrees, and how fast (`TurningHead`, `creature_looks.rs`)
LEADS_FROM = 0.05            # radians between how a body is turned and the way it goes, past which its head goes first (`character/creatures.rs`)


def lerped(a, b, t):
    """`Quat::lerp`: straight, the short way, made a turn again."""
    near = np.where((a * b).sum(axis=-1, keepdims=True) < 0, -1.0, 1.0)
    q = a + (b * near - a) * t
    return q / np.linalg.norm(q, axis=-1, keepdims=True)


def slerped(a, b, t):
    """As the sampler of a `.glb` goes from key to key."""
    d = (a * b).sum(axis=-1, keepdims=True)
    b, d = np.where(d < 0, -b, b), np.minimum(np.abs(d), 1.0)
    h = np.arccos(d)
    s = np.sin(h)
    near = s < 1e-4
    safe = np.where(near, 1.0, s)
    q = np.where(near, a + (b - a) * t, (np.sin((1 - t) * h) * a + np.sin(t * h) * b) / safe)
    return q / np.linalg.norm(q, axis=-1, keepdims=True)


@dataclass
class Table:
    """A clip, sampled evenly. `turns` and `places`: (sample, bone, number); `keyed`: which bones it says something of."""
    length: float
    turns: np.ndarray
    places: np.ndarray
    turned: np.ndarray
    placed: np.ndarray
    stride: float = None

    def done(self, time):
        return time >= self.length - 1e-9

    def at(self, time):
        """(turns, places) at `time`, between the two samples around it."""
        steps = len(self.turns) - 1
        k = min(max(time / self.length * steps, 0.0), float(steps))
        i = int(k)
        j, part = min(i + 1, steps), k - i
        return lerped(self.turns[i], self.turns[j], part), self.places[i] + (self.places[j] - self.places[i]) * part


class Bones:
    """The bones of a model that its clips move, and where all its nodes are as they are held."""

    def __init__(self, model):
        self.model = model
        nodes = model.nodes
        moved = {node for _, tracks in model.clips.values() for node, _ in tracks}
        self.order = []
        def down(i):
            self.order.append(i)
            for c in nodes[i].get("children", []):
                down(c)
        for i in range(len(nodes)):
            if i not in model.parent:
                down(i)
        self.names = {nodes[i]["name"]: i for i in range(len(nodes))}
        self.moved = moved
        self.turns = np.array([n.get("rotation", (0, 0, 0, 1)) for n in nodes], float)
        self.places = np.array([n.get("translation", (0, 0, 0)) for n in nodes], float)
        self.scales = np.array([n.get("scale", (1, 1, 1)) for n in nodes], float)

    def table(self, clip, stride=None, whole=False):
        """The clip as the game reads it. `whole`: it holds at rest what it does not say, as those of the movements of a body do."""
        length = self.model.clips[clip][0]
        turns, places, turned, placed = self.sampled(clip, np.linspace(0.0, length, max(1, round(length * RATE)) + 1))
        if whole:
            turned[:] = placed[:] = True
        return Table(length, turns, places, turned, placed, stride)

    def sampled(self, clip, at):
        """(turns, places, which are turned, which are placed) at the moments `at`, from key to key; at rest what it says nothing of."""
        n, at = len(self.turns), np.asarray(at, float)
        turns, places = np.repeat(self.turns[None], len(at), 0), np.repeat(self.places[None], len(at), 0)
        turned, placed = np.zeros(n, bool), np.zeros(n, bool)
        for (node, path), (times, values) in self.model.clips[clip][1].items():
            i = np.clip(np.searchsorted(times, at, side="right") - 1, 0, max(len(times) - 2, 0))
            j = np.minimum(i + 1, len(times) - 1)
            part = np.clip((at - times[i]) / np.maximum(times[j] - times[i], 1e-9), 0, 1)[:, None]
            if path == "rotation":
                turns[:, node], turned[node] = slerped(values[i], values[j], part), True
            else:
                places[:, node], placed[node] = values[i] + (values[j] - values[i]) * part, True
        return turns, places, turned, placed

    def matrices(self, turns, places):
        """Where every node is in the model, (frame, node, 4, 4), for turns and places of shape (frame, node, number)."""
        x, y, z, w = np.moveaxis(turns, -1, 0)
        own = np.zeros((*turns.shape[:2], 4, 4))
        own[..., 0, 0], own[..., 0, 1], own[..., 0, 2] = 1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)
        own[..., 1, 0], own[..., 1, 1], own[..., 1, 2] = 2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)
        own[..., 2, 0], own[..., 2, 1], own[..., 2, 2] = 2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)
        own[..., :3, :3] *= self.scales[None, :, None, :]
        own[..., :3, 3], own[..., 3, 3] = places, 1.0
        out = np.empty_like(own)
        for i in self.order:
            out[:, i] = out[:, self.model.parent[i]] @ own[:, i] if i in self.model.parent else own[:, i]
        return out


@dataclass
class _Playing:
    slot: str
    time: float = 0.0
    shown: float = 0.0
    fade: float = 0.0

    def shown_in(self, seconds):
        if self.fade > 0:
            return min(self.shown + seconds / self.fade, 1.0)
        return 1.0 if seconds > 0 else self.shown


class Fades:
    """`fades.rs`: each movement comes in over the one before; the gaits share one step. `shares`: whether the step goes on by the strides of
    all the gaits that show, each by as much as it does, or by that of the last one alone, as it did before."""

    def __init__(self, clips, slot="idle", shares=True):
        self.clips, self.under, self.top, self.step, self.shares = clips, [], _Playing(slot, shown=1.0), 0.0, shares

    def stride(self, seconds=0.0):
        """`seconds` from now, by how far in each is then."""
        last = next((self.clips[p.slot].stride for p in (self.top, *reversed(self.under)) if self.clips[p.slot].stride), None)
        if last is None or not self.shares:
            return last
        mixed, shown = 0.0, 0.0
        for p in (*self.under, self.top):
            own, part = self.clips[p.slot].stride, p.shown_in(seconds)
            mixed, shown = mixed + ((own or 0.0) - mixed) * part, shown + ((1.0 if own else 0.0) - shown) * part
        return mixed / shown if shown > 1e-4 else last

    def done(self):
        return self.top.slot in ONCE and self.clips[self.top.slot].done(self.top.time)

    def start(self, slot, fade=FADE):
        if not any(self.clips[p.slot].stride for p in (*self.under, self.top)):
            self.step = 0.0
        self.under.append(self.top)
        self.top = _Playing(slot, fade=fade)

    def advance(self, seconds, travelled):
        if stride := self.stride(seconds / 2):
            self.step = (self.step + travelled / stride) % 1.0
        for p in (*self.under, self.top):
            length = self.clips[p.slot].length
            p.time = min(p.time + seconds, length) if p.slot in ONCE else (p.time + seconds) % length
            p.shown = p.shown_in(seconds) if p.fade > 0 else 1.0
        if self.top.shown >= 1.0:
            self.under = []
        elif whole := [k for k, p in enumerate(self.under) if p.shown >= 1.0]:
            self.under = self.under[whole[-1]:]

    def lay(self, pose):
        for p in (*self.under, self.top):
            clip = self.clips[p.slot]
            pose = laid(pose, clip, self.step * clip.length if clip.stride else p.time, p.shown)
        return pose


def turned(yaw, q):
    """The turn `q` of a bone, turned by `yaw` about what it hangs from (`Pose::turn`)."""
    s, c = math.sin(yaw / 2), math.cos(yaw / 2)
    x, y, z, w = q
    return np.array((c * x + s * z, c * y + s * w, c * z - s * x, c * w - s * y))


def laid(pose, clip, time, weight):
    """`clip` over the pose, on the bones it says something of."""
    (turns, places), (new, there) = pose, clip.at(time)
    return (np.where(clip.turned[:, None], lerped(turns, new, weight), turns), np.where(clip.placed[:, None], places + (there - places) * weight, places))


class Acting:
    """`creature.rs`: what it does over its steps, or where it stands."""

    def __init__(self, clips, looks):
        self.clips, self.looks, self.all = clips, looks, []

    def advance(self, seconds, act, rests):
        wanted = act if act in self.clips and (rests or self.looks[act][1]) else None
        if wanted and (not self.all or self.all[-1][0] != wanted):
            self.all.append([wanted, 0.0, 0.0])
        for one in self.all:
            one[1] = (one[1] + seconds) % self.clips[one[0]].length
        part = lambda fade: seconds / fade if fade > 0 else 1.0
        if wanted:
            self.all[-1][2] = min(1.0, self.all[-1][2] + part(self.looks[wanted][0]))
            if self.all[-1][2] >= 1.0:
                self.all = self.all[-1:]
        else:
            for one in self.all:
                fade = self.looks[one[0]][0]
                one[2] -= part(fade if rests else min(fade, SETS_OFF))
            self.all = [one for one in self.all if one[2] > 0]

    def lay(self, pose):
        for name, time, shown in self.all:
            pose = laid(pose, self.clips[name], time, shown * shown * (3 - 2 * shown))
        return pose


@dataclass
class Journey:
    """What a body is told to do: [(from when, its speed in blocks a second, its heading in degrees, its act)]."""
    name: str
    seconds: float
    told: list
    marks: dict = field(default_factory=dict)   # {moment: what to call it on a picture}
    jumps: float = None    # when it goes up a step of one block, as high a leap as its body's

    def at(self, t):
        return next(one[1:] for one in reversed(self.told) if one[0] <= t + 1e-9)


@dataclass
class Played:
    """A journey as it is seen: of each frame its moment, where the feet of its body are, how it is turned, and every node in the world."""
    times: np.ndarray
    feet: np.ndarray
    yaw: np.ndarray
    speed: np.ndarray
    slots: list
    local: np.ndarray    # (frame, node, 4, 4) in the model
    turns: np.ndarray

    def world(self):
        turn = np.zeros((len(self.times), 4, 4))
        c, s = np.cos(self.yaw), np.sin(self.yaw)
        turn[:, 0, 0], turn[:, 0, 2], turn[:, 2, 0], turn[:, 2, 2], turn[:, 1, 1], turn[:, 3, 3] = c, s, -s, c, 1, 1
        turn[:, :3, 3] = self.feet
        return turn[:, None] @ self.local


def frames(seconds, rate, seed=0):
    """How long each frame lasts: `rate` a second, or, for "varies", from 25 to 144, never twice alike."""
    if rate != "varies":
        return np.full(round(seconds * rate), 1.0 / rate)
    draw = np.random.default_rng(seed)
    out = []
    while sum(out) < seconds:
        out.append(1.0 / float(draw.uniform(25, 144)))
    return np.array(out)


def slot(now, done, speed, rises, walk, run):
    """`next_anim`, without water nor wings. `rises`: how fast it goes up, or `None` on the ground."""
    goes = "idle" if speed < min(IDLE_MAX_SPEED, walk / 4) else "run" if speed >= (walk + run) / 2 else "walk"
    grounded = now in ("idle", "walk", "run", "land")
    if rises is not None:
        if now == "jump_start" and not done:
            return now
        if grounded and rises > 0:
            return "jump_start"
        return now if grounded and rises > -FALLS else "fall"
    if goes == "idle" and (now in ("jump_start", "fall") or now == "land" and not done):
        return "land"
    return goes


def _owner(wanted, clips):
    """The slot whose clip plays for `wanted`: its own, or its neighbour's (`BodySlot::nearest`)."""
    beside = {"jump_start": "fall", "run": "walk"}
    while wanted not in clips:
        wanted = beside.get(wanted, "idle")
    return wanted


def play(model, strides, speeds, journey, rate=60, acts=None, size=1.0, shares=True, leads=True, kept=GROUND, leaps=1.3):
    """`journey` as the game draws it. `strides`: of the gaits; `speeds`: (walk, run) of the body; `acts`: {name: (seconds to come in, over its steps too)}; `leaps`: how high its body jumps, in blocks;
    `shares` and `leads`: as the game does, or as it did before its steps went by all the gaits that show, and before heads went first in a turn."""
    bones = Bones(model)
    gaits = {name: bones.table(name, strides.get(name), True) for name in ("idle", "walk", "run", "jump_start", "fall", "land") if name in model.clips}
    acts = acts or {}
    fades, acting = Fades(gaits, shares=shares), Acting({name: bones.table(name) for name in acts if name in model.clips}, acts)
    at, velocity, yaw, was, late, tick = np.zeros(3), np.zeros(3), math.radians(journey.told[0][2]), np.zeros(3), 0.0, 0
    out = Played([], [], [], [], [], [], [])
    t, does, faces, head = 0.0, "idle", 0.0, bones.names.get("head")
    for seconds in frames(journey.seconds, rate):
        t += seconds
        # The body goes by ticks, and is drawn between the last two.
        while (tick + 1) / TICKS <= t + 1e-9:
            asked, heading, _ = journey.at(tick / TICKS)
            way = math.radians(heading)
            wanted = np.array((-math.sin(way), 0.0, -math.cos(way))) * asked
            velocity = velocity * kept + wanted * (1 - kept)
            was, at, tick = at, at + velocity / TICKS, tick + 1
        late = min(max((t - tick / TICKS) * TICKS, 0.0), 1.0)
        _, heading, act = journey.at(t)
        yaw += ((math.radians(heading) - yaw + math.pi) % (2 * math.pi) - math.pi) * (1 - math.exp(-TURN_RATE * seconds))
        speed = float(np.linalg.norm(velocity))
        rises, high = None, 0.0
        if journey.jumps is not None and t >= journey.jumps:
            since, thrown = t - journey.jumps, math.sqrt(2 * GRAVITY * leaps)
            high, rises = thrown * since - GRAVITY * since ** 2 / 2, thrown - GRAVITY * since
            if rises < 0 and high <= 1.0:
                high, rises = 1.0, None
        does = slot(does, _owner(does, gaits) != does or fades.done(), speed, rises, *speeds)
        now = _owner(does, gaits)
        if now != fades.top.slot:
            fades.start(now, JUMP_FADE if now in ONCE else FADE)
        fades.advance(seconds, speed * seconds / size)
        pose = fades.lay((bones.turns, bones.places))
        acting.advance(seconds, act, now == "idle")
        pose = acting.lay(pose)
        if leads and head is not None:
            off = (math.radians(heading) - yaw + math.pi) % (2 * math.pi) - math.pi
            most = math.radians(HEAD[0])
            to = min(max(off, -most), most) if abs(off) > LEADS_FROM and rises is None and speed > 1e-3 else 0.0
            faces += (to - faces) * (1 - math.exp(-HEAD[1] * seconds))
            pose[0][head] = turned(faces, pose[0][head])
        out.times.append(t), out.feet.append(was + (at - was) * late + (0.0, high, 0.0)), out.yaw.append(yaw), out.speed.append(speed), out.slots.append(does)
        out.turns.append(pose[0]), out.local.append(pose[1])
    turns = np.array(out.turns)
    return Played(np.array(out.times), np.array(out.feet), np.array(out.yaw), np.array(out.speed), out.slots, bones.matrices(turns, np.array(out.local)), turns)


def journeys(walk, run, act=None):
    """What is asked of every animal that goes on its feet."""
    out = [
        Journey("sets off and stops", 3.0, [(0, 0, 0, None), (0.4, walk, 0, None), (2.2, 0, 0, None)], {0.4: "sets off", 2.2: "stops"}),
        Journey("walks, runs, walks", 3.6, [(0, walk, 0, None), (1.1, run, 0, None), (2.5, walk, 0, None)], {1.1: "runs", 2.5: "walks"}),
        Journey("runs and stops", 2.6, [(0, run, 0, None), (1.5, 0, 0, None)], {1.5: "stops"}),
        Journey("turns as it walks", 3.0, [(0, walk, 0, None), (1.0, walk, 90, None)], {1.0: "turns"}),
        Journey("turns as it runs", 2.4, [(0, run, 0, None), (1.0, run, 90, None)], {1.0: "turns"}),
        Journey("goes up a step", 2.2, [(0, walk, 0, None)], {0.9: "jumps"}, 0.9),
    ]
    if act:
        out.append(Journey(f"{act}, then off", 2.4, [(0, 0, 0, None), (0.4, 0, 0, act), (0.95, walk, 0, None)], {0.4: act, 0.95: "sets off"}))
    return out
