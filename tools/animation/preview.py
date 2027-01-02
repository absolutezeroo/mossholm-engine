"""The motion of an animal made visible: moments of each clip from the side, from the front and from behind, over a ground that
goes by as it does in the game; its skeleton, the ways of its joints, when each foot is down; what was measured. And films, at
their real speed and at a quarter of it. The review sheets of `tools/creature_models/stage.py` are made of these."""
import hashlib
import math

import numpy as np
from PIL import Image, ImageDraw

from . import validation

GROUND = (118, 138, 104), (108, 127, 96)
SKY = (176, 192, 200)
INK, PALE, GOOD, BAD = (38, 40, 46), (150, 156, 164), (64, 150, 84), (206, 62, 48)
# One colour a leg, near and far, fore and hind: the same on the skeleton, the ways and the footfalls.
LEGS = {"front_r": (214, 96, 44), "front_l": (240, 178, 92), "hind_r": (36, 108, 176), "hind_l": (126, 186, 226), "leg_r": (214, 96, 44), "leg_l": (36, 108, 176)}
FPS = 25


def digest(model):
    """Of all its clips: what moves, when, how much."""
    out = hashlib.sha256()
    for name, (_, tracks) in sorted(model.clips.items()):
        out.update(name.encode())
        for (node, path), (times, values) in sorted(tracks.items()):
            out.update(f"{model.nodes[node]['name']} {path}".encode() + np.round(times, 4).tobytes() + np.round(values, 4).tobytes())
    return out.hexdigest()


def grounded(drawn, gone=0.0, around=40.0):
    """The model on a ground of half blocks, which went back by `gone` blocks."""
    tex = drawn["tex"]
    plain = np.zeros((2, tex.shape[1], 4), np.uint8)
    plain[0], plain[1] = (*GROUND[0], 255), (*GROUND[1], 255)
    P, UV, step = [], [], 8.0
    shift = (gone * 16) % (2 * step)
    n = int(around // step) + 2
    for i in range(-n, n):
        for k in range(-n, n):
            x, z, v = i * step, k * step + shift, tex.shape[0] + ((i + k) % 2) + 0.5
            a, b, c, d = (x, 0, z), (x + step, 0, z), (x + step, 0, z + step), (x, 0, z + step)
            P += [(a, c, b), (a, d, c)]
            UV += [((0.5, v),) * 3] * 2
    return {"P": np.concatenate([drawn["P"], np.array(P, float)]), "UV": np.concatenate([drawn["UV"], np.array(UV, float)]), "tex": np.concatenate([tex, plain])}


class Stage:
    """One animal, where to stand to see it whole."""

    def __init__(self, model, render):
        self.model, self.R = model, render
        points = model.drawn(model.places(None, 0))["P"].reshape(-1, 3)
        self.low, self.high = points.min(0), points.max(0)
        self.size = float(max(self.high - self.low))
        self.middle = (0.0, float(self.high[1]) * 0.47, float(self.low[2] + self.high[2]) / 2)
        self.nodes = {n["name"]: i for i, n in enumerate(model.nodes)}

    def shot(self, clip, t, yaw, wide, stride=None, text="", pitch=6, near=2.3, ss=1):
        long = self.model.clips[clip][0] if clip else 1.0
        drawn = grounded(self.model.drawn(self.model.places(clip, t)), (stride or 0) * t / long, 1.6 * self.size + 16)
        image = self.R.render(drawn, *wide, yaw=yaw, pitch=pitch, dist=self.size * near + 10, target=self.middle, bg=SKY, ss=ss, light=(0.5, 0.75, -0.6))
        ImageDraw.Draw(image).text((6, 4), text, fill=INK)
        return image

    def joints(self, places):
        """The line of each leg and of the back, in texels: {name: [points]}."""
        out, at = {}, lambda name: places[self.nodes[name]][:3, 3] * 16
        soles = validation.soles(self.model)
        for leg in LEGS:
            limb = leg[:-2] + "_limb" + leg[-2:]
            if leg not in self.nodes or limb not in soles:
                continue
            joint, corners = soles[limb]
            ends = (corners @ places[joint].T)[:, :3] * 16
            ends = ends[np.argsort(ends[:, 2])]
            low = at(f"{leg[:-2]}_low{leg[-2:]}")
            out[leg] = [at(leg), low, places[joint][:3, 3] * 16, ends[-2:].mean(axis=0), ends[:2].mean(axis=0)]
        # Of its back: over its hips and its shoulders.
        over = [np.mean([out[f"{name}_{s}"][0] for s in "rl"], axis=0) for name in ("hind", "leg", "front") if f"{name}_r" in out]
        out["spine"] = [at(b) for b in ("tail_end", "tail_high", "tail") if b in self.nodes] + over + [at(b) for b in ("neck", "head") if b in self.nodes]
        return out


def _panel(wide, text):
    image = Image.new("RGB", wide, (232, 234, 232))
    draw = ImageDraw.Draw(image)
    draw.text((6, 4), text, fill=INK)
    return image, draw


def _flat(stage, wide, margin=14):
    """From a place of the model, in texels, to a side view of it: it faces right, as it does in the pictures."""
    span = max((stage.high[2] - stage.low[2]) * 1.35, stage.high[1] * 1.25 * wide[0] / wide[1])
    scale = (wide[0] - 2 * margin) / span
    mid = (stage.low[2] + stage.high[2]) / 2
    return lambda p: (wide[0] / 2 - (p[2] - mid) * scale, wide[1] - margin - p[1] * scale)


def skeleton(stage, clip, t, wide, text="", places=None):
    """Its bones from the side: the near legs dark, what is on the ground marked."""
    image, draw = _panel(wide, text)
    to = _flat(stage, wide)
    draw.line([(0, to((0, 0, 0))[1]), (wide[0], to((0, 0, 0))[1])], fill=PALE)
    lines = stage.joints(stage.model.places(clip, t) if places is None else places)
    for name, points in sorted(lines.items(), key=lambda one: one[0].endswith("_r")):
        line = [to(p) for p in points]
        draw.line(line, fill=LEGS.get(name, INK), width=3 if name.endswith("_r") or name == "spine" else 2)
        for x, y in line:
            draw.ellipse((x - 2, y - 2, x + 2, y + 2), fill=LEGS.get(name, INK))
        if name != "spine" and min(p[1] for p in points[3:]) < validation.NEAR * 16:
            x, y = line[-1]
            draw.rectangle((x - 5, y + 3, x + 7, y + 6), fill=GOOD)
    return image


def ways(stage, clip, places, wide, text=""):
    """The ways of the hip, the knee, the ankle and the toe of its right legs, and of its head, in the model."""
    image, draw = _panel(wide, text)
    to = _flat(stage, wide)
    draw.line([(0, to((0, 0, 0))[1]), (wide[0], to((0, 0, 0))[1])], fill=PALE)
    moments = [stage.joints(p) for p in places]
    for name in moments[0]:
        if name.endswith("_l"):
            continue
        for k in (range(len(moments[0][name])) if name != "spine" else (-1,)):
            draw.line([to(m[name][k]) for m in moments], fill=LEGS.get(name, INK), width=2 if k in (2, 4) else 1)
    return image


def footfalls(contacts, wide, text=""):
    """When each foot is down, over two strides."""
    image, draw = _panel(wide, text)
    tall = (wide[1] - 30) / max(len(contacts), 1)
    for k, (name, down) in enumerate(contacts.items()):
        leg = name.replace("_limb_", "_")
        y = 22 + k * tall
        draw.text((6, y + tall / 2 - 6), leg, fill=INK)
        left, n = 62, len(down) - 1
        for u in range(2 * n):
            x = left + (wide[0] - left - 8) * u / (2 * n)
            if down[u % n]:
                draw.rectangle((x, y + 3, x + (wide[0] - left - 8) / (2 * n), y + tall - 3), fill=LEGS.get(leg, INK))
    x = 62 + (wide[0] - 70) / 2
    draw.line([(x, 20), (x, wide[1] - 8)], fill=PALE)
    return image


def measured(model, strides, gaits, long, free):
    """(the numbers of every clip, what is wrong with them). `free`: {clip: legs that scrape or are held up}."""
    numbers, wrong = {}, []
    for clip in model.clips:
        every = validation.walked(model, clip)
        m = validation.measures(model, clip, strides.get(clip), every, free.get(clip, ()))
        m["turned"], m["turns"] = validation.turned(model, clip)
        gait = gaits.get(clip)
        wrong += validation.faults(clip, m, strides.get(clip), clip == "run", long, gait and gait.name)
        numbers[clip] = m, every[1]
    return numbers, wrong


def whole(stage, numbers, strides, gaits):
    """All there is to see of one animal: lines of pictures."""
    R, out = stage.R, []
    for clip in ("walk", "run"):
        long, stride = stage.model.clips[clip][0], strides.get(clip)
        m, places = numbers[clip]
        gait = gaits.get(clip)
        name = f"{clip}: {gait.name}, " if gait else f"{clip}: "
        said = f"{name}{1 / long:.1f} a second" + (f", {stride:.2f} blocks each" if stride else "")
        out.append(R.row([stage.shot(clip, long * k / 8, 90, (226, 180), stride, said if k == 0 else f"{k}/8") for k in range(8)]))
        out.append(R.row([stage.shot(clip, long * k / 4, yaw, (226, 180), stride, f"{text} {k}/4") for yaw, text in ((0, "facing"), (180, "behind")) for k in range(4)]))
        line = [skeleton(stage, clip, long * k / 5, (252, 190), f"{k}/5", places[round(k / 5 * (len(places) - 1))]) for k in range(5)]
        line.append(ways(stage, clip, places, (284, 190), "the ways of its joints"))
        line.append(footfalls(m["contacts"], (270, 190), f"on the ground (two strides): deep {m['deep']:.3f}, slides {m['slides']:.3f}"))
        out.append(R.row(line))
    line = []
    for clip in stage.model.clips:
        if clip in ("walk", "run"):
            continue
        long = stage.model.clips[clip][0]
        yaw = 90 if clip not in ("blink", "ear_right", "ear_left", "shake", "look", "shift", "swish", "preen", "alert", "sleep") else 38 if clip != "swish" else 150
        near = 2.3 if clip not in ("blink", "ear_right", "ear_left") else 1.6
        line += [stage.shot(clip, long * u, yaw, (150, 124), None, clip if k == 0 else "", near=near) for k, u in enumerate((0.2, 0.42, 0.64))]
    out += [R.row(line[i:i + 12]) for i in range(0, len(line), 12)]
    return out


def short(stage, numbers, strides, gaits):
    """Two lines for one of a group: its gaits, then a moment of all else it does."""
    out = []
    for clip in ("walk", "run"):
        long, stride, n = stage.model.clips[clip][0], strides.get(clip), 5
        out += [stage.shot(clip, long * k / n, 90, (158, 126), stride, f"{clip} {1 / long:.1f}/s" if k == 0 else "") for k in range(n)]
        out.append(footfalls(numbers[clip][0]["contacts"], (150, 126), ""))
    rest = [clip for clip in stage.model.clips if clip not in ("walk", "run", "blink", "ear_right", "ear_left", "hide")]
    wide = (min(158, (1860 - 3 * len(rest)) // max(len(rest), 1)), 112)
    acts = [stage.shot(clip, stage.model.clips[clip][0] * 0.4, 65, wide, None, clip, near=2.5 if wide[0] > 110 else 2.9) for clip in rest]
    return [stage.R.row(out, 3), stage.R.row(acts, 3)]


def film(stage, clip, stride, slow=1.0, seconds=3.0, wide=(260, 220)):
    """The images of a film of a clip: from the side, facing, from behind and its bones; `slow`: 0.25, a quarter of its speed."""
    long, out = stage.model.clips[clip][0], []
    turns = max(1, math.ceil(seconds * slow / long))
    n = max(2, round(turns * long / slow * FPS))
    for k in range(n):
        t = turns * long * k / n
        at, gone = t % long, (stride or 0) * (t // long)
        drawn = stage.model.drawn(stage.model.places(clip, at))
        drawn = grounded(drawn, gone + (stride or 0) * at / long, 1.6 * stage.size + 16)
        shots = [stage.R.render(drawn, *wide, yaw=yaw, pitch=6, dist=stage.size * 2.3 + 10, target=stage.middle, bg=SKY, light=(0.5, 0.75, -0.6)) for yaw in (90, 0, 180)]
        shots.append(skeleton(stage, clip, at, wide, f"{clip}, {'its real speed' if slow == 1 else f'{slow:.0%} of its speed'}"))
        out.append(stage.R.row(shots, 4))
    return out


def saved(images, path):
    images = [image.quantize(64, dither=Image.Dither.NONE) for image in images]
    images[0].save(path, save_all=True, append_images=images[1:], duration=round(1000 / FPS), loop=0)
