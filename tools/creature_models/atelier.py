"""Makes an animal out of its description, whole, and shows it: nothing of it enters a pack.

    python tools/creature_models/atelier.py model NAME...     its body in clay, without any coat: eight sides, its shadow, beside the player, and as it goes and lies
    python tools/creature_models/atelier.py sheet NAME...     with its coat, from four sides, and in motion
    python tools/creature_models/atelier.py list              those that are described (`bodies.py`), and the builds to start from

Python draws it, not the game. Sheets go to `target/creature_models/`."""
import argparse
import os
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import creations  # noqa: E402
import creature_validation  # noqa: E402
import creatures as C  # noqa: E402
import modeller  # noqa: E402
import play  # noqa: E402
import render as R  # noqa: E402
import sculpt  # noqa: E402
from animation import preview, skeleton  # noqa: E402

PLAYER = os.path.join(C.REPO, "content", "mossholm_survival", "assets", "models", "player", "slim.glb")
CLAY = (176, 166, 152, 255)
GROUND = (150, 172, 150)


def made(name):
    """The animal as the game would get it: with all its joints, and carved."""
    return sculpt.carved(skeleton.articulated(creations.created()[name], C.Box, C.painted, C.FINE))


def built(name):
    """(the animal, its model read back from its file, what was measured, what is wrong)."""
    beast = made(name)
    glbs, skins, _, surface = C.build(beast)
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, f"{name}.glb")
        with open(path, "wb") as file:
            file.write(glbs[""])
        model = play.Model(path)
    rest = {key: (times[:1], values[:1]) for key, (times, values) in model.clips["idle"][1].items()}
    for clip, (long, tracks) in model.clips.items():
        if clip not in ("walk", "run"):
            model.clips[clip] = long, {**rest, **tracks}
    numbers, wrong = preview.measured(model, beast.moves.strides, beast.moves.gaits, skeleton.Rig(beast).legs[0].long, {"paw": ("front_r",), "maul": ("front_r", "front_l"), "stomp": ("front_r", "front_l")})
    return beast, model, numbers, [str(f) for f in wrong] + [str(f) for f in creature_validation.faults(surface)], glbs


def stood(drawn, clay=False, by=(0, 0, 0)):
    """What is drawn of a model, moved, and without its coat."""
    out = {**drawn, "P": drawn["P"] + by}
    if clay:
        out["tex"] = R.np.full((1, 1, 4), CLAY, R.np.uint8)
        out["UV"] = out["UV"] * 0 + 0.5
    return out


def both(one, other):
    """Two models in one picture."""
    np = R.np
    a, b = one["tex"], other["tex"]
    tex = np.zeros((max(a.shape[0], b.shape[0]), a.shape[1] + b.shape[1], 4), np.uint8)
    tex[:a.shape[0], :a.shape[1]], tex[:b.shape[0], a.shape[1]:] = a, b
    return {"P": np.concatenate([one["P"], other["P"]]), "UV": np.concatenate([one["UV"], other["UV"] + (a.shape[1], 0)]), "N": np.concatenate([one["N"], other["N"]]), "tex": tex}


def pictures(name, model, clay):
    np = R.np
    still = model.drawn(model.places("idle", 0))
    low, high = still["P"].reshape(-1, 3).min(0), still["P"].reshape(-1, 3).max(0)
    size, middle = float(max(high - low)), tuple((low + high) / 2)
    shot = lambda drawn, yaw, wide=(330, 290), pitch=8, near=1.0, target=middle, **more: R.render(drawn, *wide, yaw=yaw, pitch=pitch, dist=(size * 2.55 + 12) * near, target=target, bg=GROUND, ss=2, light=(0.5, 0.75, -0.6), **more)
    worn = stood(still, clay)
    player = play.Model(PLAYER)
    # As far from the eye as it is, or one of the two looks larger than it is.
    aside = R.camera(40, 0, 1, (0, 0, 0))[2]
    off = (abs(aside[0]) * float(high[0] - low[0]) + abs(aside[2]) * float(high[2] - low[2])) / 2 + 9
    by = np.array((middle[0], 0, middle[2])) - off * aside
    beside = stood(player.drawn(player.places("idle", 0)), by=by)
    among = tuple(np.array((middle[0], max(float(high[1]), 32) / 2, middle[2])) - 8 * aside)
    far = (max(size, 34) + 16) / size
    lines = [[shot(worn, yaw) for yaw in (42, 90, 138, 0)]]
    clips = model.clips
    poses = [shot(stood(model.drawn(model.places(clip, clips[clip][0] * at)), clay), 62, near=1.1) for clip, at in (("walk", 0.2), ("run", 0.15), ("run", 0.6), ("lie", 0.5))]
    if clay:
        lines.append([shot(worn, yaw) for yaw in (180, 222)] + [shot(worn, 90, pitch=80), shot({**worn, "tex": worn["tex"] * 0 + (20, 22, 26, 255)}, 90)])
        lines.append([*poses, shot(stood(model.drawn(model.places("sleep", 0.5)), clay), 62, near=1.1)])
    else:
        lines.append(poses)
    lines[1].append(shot(both(worn, beside), 40, near=0.95 * far, target=among))
    lines[0].append(shot(worn, 30, pitch=5, near=0.5, target=(0, float(high[1]) * 0.78, float(low[2]) + 0.16 * size)))
    R.label(lines[0][0], f"{name}: {high[1] / 16:.2f} blocks tall, {(high[2] - low[2]) / 16:.2f} long, {len(still['P'])} triangles")
    assert np.isfinite(still["P"]).all()
    return [R.row(line) for line in lines]


def shown(job):
    name, clay = job
    try:
        _, model, _, wrong, _ = built(name)
    except (AssertionError, ValueError) as problem:
        return name, [str(problem)], []
    return name, wrong, pictures(name, model, clay)


def sheet(names, clay):
    with ProcessPoolExecutor(6) as pool:
        all_ = list(pool.map(shown, [(name, clay) for name in names]))
    os.makedirs(C.SHEETS, exist_ok=True)
    path = os.path.join(C.SHEETS, f"{'model' if clay else 'made'}_{names[0]}{'_and_more' if len(names) > 1 else ''}.png")
    lines = [line for _, _, images in all_ for line in images]
    if lines:
        R.column(lines).save(path)
        print(path)
    for name, wrong, _ in all_:
        print(f"  {name}: " + ("; ".join(wrong) or "no fault measured"))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("model", "sheet", "list"))
    parser.add_argument("names", nargs="*")
    asked = parser.parse_args()
    if asked.command == "list":
        print("described:", *creations.CREATIONS)
        print("builds:", *modeller.LIKE)
        return
    unknown = set(asked.names) - set(creations.CREATIONS)
    if unknown:
        parser.error(f"no animal is described as {', '.join(sorted(unknown))}; there are: {', '.join(creations.CREATIONS)}")
    sheet(asked.names or list(creations.CREATIONS), asked.command == "model")


if __name__ == "__main__":
    main()
