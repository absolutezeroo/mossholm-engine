"""Numbers of how a movement feels, for two versions of it to be set side by side. None of them is a mark: a bear sways more than a wolf and is
right to, and a head that never moves is a statue's. What is wrong whatever the animal is in `validation.py`.

All of them are taken from what the game would show (`runtime.py`), in blocks and seconds."""
import numpy as np

from . import runtime, validation

NEAR = 0.01      # blocks over the ground, under which a foot is on it for the eye


def going(model, clip, stride, speed, n=240):
    """Of a gait at its own speed: {name: number}."""
    bones, length = runtime.Bones(model), model.clips[clip][0]
    seconds = stride / speed
    table = bones.table(clip, stride, True)
    at = [table.at(length * k / n) for k in range(n)]
    places = bones.matrices(np.array([t for t, _ in at]), np.array([p for _, p in at]))
    def jolt(way):
        """The strongest push it takes, in blocks a second a second: of a loop, its ends joined."""
        v = (np.roll(way, -1, 0) - np.roll(way, 1, 0)) / (2 * seconds / n)
        # Over a fiftieth of a second: the eye sees no less.
        soft = max(1, round(n * 0.02 / seconds))
        v = np.mean([np.roll(v, k, 0) for k in range(-soft, soft + 1)], axis=0)
        return float(np.linalg.norm((np.roll(v, -1, 0) - np.roll(v, 1, 0)) / (2 * seconds / n), axis=-1).max())
    body, head = (places[:, model.index[b], :3, 3] for b in ("body", "head"))
    face = places[:, model.index["head"], :3, :3] @ np.array((0.0, 0.0, -1.0))
    feet = {name: np.einsum("fij,cj->fci", places[:, j], c)[:, :, :3] for name, (j, c) in validation.soles(model).items()}
    ahead = {name: f[:, :, 2].mean(1) for name, f in feet.items()}
    fore, hind = ([z for name, z in ahead.items() if name.startswith(k)] for k in ("front", "hind"))
    out = {"strides_s": 1 / seconds, "body_jolt": jolt(body), "head_jolt": jolt(head), "body_rises": float(np.ptp(body[:, 1])), "head_rises": float(np.ptp(head[:, 1])),
           "sways": float(np.ptp(body[:, 0])), "face_nods": float(np.ptp(np.degrees(np.arcsin(np.clip(face[:, 1], -1, 1))))),
           "aloft": float(np.mean(np.min([f[:, :, 1].min(1) for f in feet.values()], axis=0) > NEAR))}
    if hind:
        apart = np.mean(hind, axis=0) - np.mean(fore, axis=0)
        out["stretched"], out["gathered"] = float(apart.max()), float(apart.min())
    return out


def slides(model, played):
    """How far each foot goes over the ground while it is on it, in blocks: {limb: [of each frame]}."""
    world, out = played.world(), {}
    for name, (joint, corners) in validation.soles(model).items():
        at = np.einsum("fij,cj->fci", world[:, joint], corners)[:, :, :3]
        k, low = np.arange(len(at) - 1), at[:, :, 1].argmin(1)
        a, b = at[k, low[:-1]], at[k + 1, low[:-1]]
        out[name] = np.hypot(b[:, 0] - a[:, 0], b[:, 2] - a[:, 2]) * ((a[:, 1] < NEAR) & (b[:, 1] < NEAR))
    return out


def passage(model, played, since=0.0, until=99.0):
    """Of a journey: how far its feet slide in all between two moments, how deep they go, and the widest turn of a joint in a sixtieth of a second."""
    when = (played.times[1:] >= since) & (played.times[1:] <= until)
    gone = sum(float(v[when].sum()) for v in slides(model, played).values())
    low = min(float(np.einsum("fij,cj->fci", played.local[:, j], c)[1:][when][:, :, 1].min()) for j, c in validation.soles(model).values())
    q = played.turns
    by = np.degrees(2 * np.arccos(np.clip(np.abs((q[1:] * q[:-1]).sum(-1)), 0, 1))) / np.diff(played.times)[:, None] / 60
    return {"slides": gone, "deep": max(0.0, -low), "turns": float(by[when].max())}
