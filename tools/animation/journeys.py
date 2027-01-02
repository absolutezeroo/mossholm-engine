"""A journey made visible: an animal that sets off, runs, turns, jumps and stops, over ground that does not move. One that walks where it stands hides
what its feet do; here each foot that holds the ground is a point, and each that slides is a line. The pictures of `tools/creature_models/studio.py`."""
import numpy as np
from PIL import Image, ImageDraw

from . import feel, validation
from .preview import BAD, GOOD, GROUND, INK, LEGS, PALE, SKY

PAPER = (232, 234, 232)
SEEN = 0.004    # blocks a foot goes over the ground in a frame, past which it is drawn as a slide


def _line(draw, at, fill, width=1):
    if len(at) > 1:
        draw.line([tuple(map(float, p)) for p in at], fill=fill, width=width)


def _bones(model, world, frame):
    """The lines of its legs and of its back in the world: {name: [points]}."""
    at = lambda name: world[frame, model.index[name], :3, 3]
    out = {leg: [at(leg), at(f"{leg[:-2]}_low{leg[-2:]}"), at(next(n for n in (f"{leg[:-2]}_foot{leg[-2:]}", f"foot{leg[-2:]}", f"palm{leg[-2:]}", f"{leg[:-2]}_low{leg[-2:]}") if n in model.index))]
           for leg in LEGS if leg in model.index}
    over = [np.mean([out[f"{name}_{s}"][0] for s in "rl"], axis=0) for name in ("hind", "leg", "front") if f"{name}_r" in out]
    out["spine"] = [at(b) for b in ("tail",) if b in model.index] + over + [at(b) for b in ("neck", "head") if b in model.index]
    return out


def way(model, played, journey, wide, every=0.1):
    """All of it from the side, or from above when it turns: its bones every tenth of a second, its feet where they hold and where they slide."""
    image = Image.new("RGB", wide, PAPER)
    draw = ImageDraw.Draw(image)
    world = played.world()
    turns = np.ptp(played.yaw) > 0.2
    # It goes to the right.
    flat = (lambda p: (-p[2], p[0])) if turns else (lambda p: (-p[2], -p[1]))
    lines = [_bones(model, world, int(k)) for k in np.searchsorted(played.times, np.arange(0, played.times[-1], every)) if k < len(world)]
    points = np.array([flat(p) for one in lines for line in one.values() for p in line])
    low, high = points.min(0), points.max(0)
    scale = min((wide[0] - 30) / max(high[0] - low[0], 1e-6), (wide[1] - 44) / max(high[1] - low[1], 1e-6))
    put = lambda p: (15 + (flat(p)[0] - low[0]) * scale, wide[1] - 14 + (flat(p)[1] - high[1]) * scale)
    if not turns:
        draw.line([(0, put((0, 0, 0))[1]), (wide[0], put((0, 0, 0))[1])], fill=PALE)
    for k, one in enumerate(lines):
        old = 0.72 * (1 - k / max(len(lines) - 1, 1)) + 0.1
        for name, line in one.items():
            if name.endswith("_l"):
                continue
            ink = tuple(round(c + (p - c) * old) for c, p in zip(LEGS.get(name, INK), PAPER))
            _line(draw, [put(p) for p in line], ink, 2)
    slid = feel.slides(model, played)
    for name, (joint, corners) in validation.soles(model).items():
        at = np.einsum("fij,cj->fci", world[:, joint], corners)[:, :, :3]
        for k in range(len(at) - 1):
            if slid[name][k] > 0:
                p, q = put(at[k].mean(0)), put(at[k + 1].mean(0))
                draw.line([p, q], fill=BAD if slid[name][k] > SEEN else GOOD, width=4)
    total = sum(float(v.sum()) for v in slid.values())
    draw.text((6, 4), f"{journey.name}{', from above' if turns else ''}: a tenth of a second from one to the next; green: a foot that holds, red: one that slides ({total:.2f} blocks in all)", fill=INK)
    return image


def curves(model, played, journey, wide):
    """Its speed, how high its body and its head are, what pushes its body, and the movement it plays."""
    image = Image.new("RGB", wide, PAPER)
    draw = ImageDraw.Draw(image)
    left, t = 74, played.times
    x = lambda s: left + (wide[0] - left - 8) * s / t[-1]
    world = played.world()
    body, head = world[:, model.index["body"], 1, 3], world[:, model.index["head"], 1, 3]
    # Once evenly in time: a frame lasts what it lasts.
    even = np.linspace(t[0], t[-1], max(8, round((t[-1] - t[0]) * 60)))
    high = np.interp(even, t, body)
    push = np.zeros_like(high)
    push[1:-1] = (high[2:] - 2 * high[1:-1] + high[:-2]) * 3600
    rows = [("speed", t, played.speed, "b/s"), ("body", t, body, "b"), ("head", t, head, "b"), ("push", even, np.convolve(push, np.ones(3) / 3, "same"), "b/s2")]
    tall = (wide[1] - 24) / len(rows)
    for k, (name, at, v, unit) in enumerate(rows):
        y0, lo, hi = 20 + k * tall, float(v.min()), float(v.max())
        y = lambda w: y0 + tall - 8 - (tall - 16) * (w - lo) / max(hi - lo, 1e-6)
        draw.text((4, y0 + 2), name, fill=INK)
        draw.text((4, y0 + 14), f"{lo:.1f}..{hi:.1f} {unit}", fill=(110, 114, 120))
        _line(draw, [(x(a), y(b)) for a, b in zip(at, v)], (36, 108, 176), 2)
        draw.line([(left, y0 + tall - 2), (wide[0] - 8, y0 + tall - 2)], fill=PALE)
    was = None
    for a, name in zip(t, played.slots):
        if name != was:
            draw.line([(x(a), 16), (x(a), wide[1] - 4)], fill=PALE)
            draw.text((x(a) + 2, 4), name, fill=INK)
            was = name
    return image


def land(middle, step=None, around=4):
    """The blocks it goes over, of two shades, fixed in the world; `step`: how many blocks on, towards -Z, they are one higher."""
    P, UV = [], []
    cx, cz = (int(np.floor(v)) for v in middle)
    for i in range(cx - around, cx + around + 1):
        for k in range(cz - around, cz + around + 1):
            high = step is not None and k < -step
            y, shade = 16.0 * high, ((0.5, (i + k) % 2 + 0.5),) * 3
            a, b, c, d = ((16 * u, y, 16 * v) for u, v in ((i, k), (i + 1, k), (i + 1, k + 1), (i, k + 1)))
            P += [(a, c, b), (a, d, c)]
            UV += [shade] * 2
            if high and k == -step - 1:
                # The side of the step, which it has before it.
                low, far = (16 * i, 0, 16 * (k + 1)), (16 * (i + 1), 0, 16 * (k + 1))
                P += [(low, far, c), (low, c, d)]
                UV += [((0.5, i % 2 + 0.5),) * 3] * 2
    return np.array(P, float), np.array(UV, float)


class Camera:
    """What is beside one that goes its way: it follows its body, never its feet, and the ground goes by."""

    def __init__(self, model, render, wide, yaw=90, near=2.5, pitch=8, ss=1):
        self.model, self.R, self.wide, self.yaw, self.near, self.pitch, self.ss = model, render, wide, yaw, near, pitch, ss
        points = model.drawn(model.places(None, 0))["P"].reshape(-1, 3)
        self.size, self.high = float(max(points.max(0) - points.min(0))), float(points.max(0)[1])

    def shot(self, played, world, k, text="", step=None):
        drawn = self.model.drawn(world[k])
        x, _, z = played.feet[k]
        P, UV = land((x, z), step)
        tex = drawn["tex"]
        plain = np.zeros((2, tex.shape[1], 4), np.uint8)
        plain[0], plain[1] = (*GROUND[0], 255), (*GROUND[1], 255)
        drawn = {"P": np.concatenate([drawn["P"], P]), "UV": np.concatenate([drawn["UV"], UV + (0, tex.shape[0])]), "tex": np.concatenate([tex, plain])}
        up = self.high * 0.5 + 16 * min(1.0, 0.6 * played.feet[k][1])
        image = self.R.render(drawn, *self.wide, yaw=self.yaw, pitch=self.pitch, dist=self.size * self.near + 10, target=(16 * x, up, 16 * z), bg=SKY, ss=self.ss, light=(0.5, 0.75, -0.6))
        ImageDraw.Draw(image).text((6, 4), text, fill=INK)
        return image


def ledge(played, journey):
    """How far on the step is that it goes up: right under it as it comes down on it."""
    if journey.jumps is None:
        return None
    lands = next((k for k in range(1, len(played.times)) if played.feet[k][1] == 1.0), None)
    gone = -played.feet[:, 2]
    off = int(np.searchsorted(played.times, journey.jumps))
    return round(gone[off] + 0.75 * (gone[lands] - gone[off])) if lands else None


def sheet(model, render, played, journey, wide=(226, 176), count=8):
    """A journey, in two lines: its way and its curves, then moments of it, close to each other where it changes."""
    first = min(journey.marks, default=0.0)
    moments = np.linspace(first - 0.06, min(first + 0.62, journey.seconds - 0.02), count)
    camera, world, step = Camera(model, render, wide, 90 if np.ptp(played.yaw) < 0.2 else 40), played.world(), ledge(played, journey)
    shots = [camera.shot(played, world, int(np.searchsorted(played.times, t)), f"{t - first:+.2f} s {played.slots[min(int(np.searchsorted(played.times, t)), len(played.slots) - 1)]}", step) for t in moments]
    return [render.row([way(model, played, journey, (1230, 190)), curves(model, played, journey, (622, 190))]), render.row(shots)]
