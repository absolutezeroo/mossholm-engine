"""Shows an animal as the game moves it: not its clips one by one, which is `stage.py`, but what is seen as one gives way to the next.

    python tools/creature_models/studio.py sheet NAME...      it sets off, runs, turns, jumps, stops: over ground that does not move
    python tools/creature_models/studio.py film NAME...       the same as films, as it is in the pack above, as the scripts make it now below
    python tools/creature_models/studio.py numbers NAME...    what is measured of both, side by side, at several rates of frames
    python tools/creature_models/studio.py clips NAME...      the sheet of `stage.py`, a page each, of the motions on trial
    python tools/creature_models/studio.py family NAME...     one film of them all, the pack above and now below: each walks, runs, goes up a step and stops; with
                                                              `--clip fly`, `--clip swim`..., that clip over and over

An animal whose motion is on trial (`TRIED`, `tools/animation/behaviors.py`) is shown in it, and the pack keeps the one it has. Once the owner has said yes, it goes
into `MANNERS`, and through `stage.py` and `gallery.py` into the pack as any other.

Everything goes to `target/creature_models/`. The game is played by `tools/animation/runtime.py`, never by eye alone: what it says is what
`crates/game_client/src/character/animation/` does. Films need `ffmpeg`, and `numbers` gives no verdict: look first."""
import argparse
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import creatures as C  # noqa: E402
import gallery  # noqa: E402
import looks  # noqa: E402
import play  # noqa: E402
import render as R  # noqa: E402
import stage  # noqa: E402
from animation import feel, gaits, journeys, preview, runtime, skeleton  # noqa: E402

WORKERS = 6
RATES = (30, 60, 120, 144, "varies")
ACTS = ("bite", "maul", "ram", "stomp")
FPS = 30
CELL = (300, 220)


def packed(beast):
    """(its model, how far its gaits go) as they are in the pack; `None` for one that is not there yet."""
    path, look = os.path.join(C.folder(beast), f"{beast.name}.glb"), looks.path(beast, C.REPO)
    if not (os.path.exists(path) and os.path.exists(look)):
        return None
    with open(look, encoding="utf-8") as file:
        strides = {clip: float(v) for clip, v in re.findall(r'(walk|run): \(clip: "\w+", stride: ([\d.]+)', file.read())}
    return (play.Model(path), strides) if len(strides) == 2 else None


def made(name):
    """(the animal, its model and its strides as the scripts make them now, in the motion on trial for it if there is one)."""
    beast, model, *_ = stage.built(name, True)
    return beast, model, beast.moves.strides


def told(model):
    return next((act for act in ACTS if act in model.clips), None)


def played(model, strides, name, journey, rate=60):
    return runtime.play(model, strides, gaits.speeds(name), journey, rate, {act: (0.1, True) for act in ACTS})


def drawn(name):
    _, model, strides = made(name)
    lines = []
    for journey in runtime.journeys(*gaits.speeds(name), told(model)):
        lines += journeys.sheet(model, R, played(model, strides, name, journey), journey)
    path = os.path.join(C.SHEETS, f"journeys_{name}.png")
    R.column(lines, 4).save(path)
    return path


def filmed(job):
    """One journey, before over after, at its real speed; then where it changes, at a quarter of it."""
    name, at = job
    beast, model, strides = made(name)
    journey = runtime.journeys(*gaits.speeds(name), told(model))[at]
    both = [(text, one) for text, one in (("in the pack", packed(beast)), ("now", (model, strides))) if one]
    takes = []
    for text, (its, go) in both:
        seen = played(its, go, name, journey, 4 * FPS)
        takes.append((text, seen, seen.world(), journeys.ledge(seen, journey), [journeys.Camera(its, R, (380, 250), yaw) for yaw in (90, 35)]))
    times, change = takes[0][1].times, min(journey.marks)
    slow = [k for k, t in enumerate(times) if change - 0.1 < t < change + 0.6]
    path = os.path.join(C.SHEETS, f"journey_{name}_{journey.name.replace(', ', '_').replace(' ', '_')}.mp4")
    with tempfile.TemporaryDirectory() as folder:
        for number, (k, text_) in enumerate([*((k, "") for k in range(0, len(times), 4)), *((k, ", a quarter of its speed") for k in slow)]):
            image = R.column([R.row([camera.shot(seen, world, k, f"{name}, {text}: {journey.name}{text_}", step) for camera in cameras], 4) for text, seen, world, step, cameras in takes], 4)
            image.save(os.path.join(folder, f"{number:05}.png"), compress_level=1)
        filmed_from(os.path.join(folder, "%05d.png"), path)
    return path


def celled(job):
    """The pictures of one animal for `family`, as it is in the pack over as it is now, in a folder: how many."""
    name, clip, folder = job
    beast, model, strides = made(name)
    both = [(text, one) for text, one in (("in the pack", packed(beast)), ("now", (model, strides))) if one]
    if clip:
        # One that has no feet has no strides: its model alone is asked for.
        path = os.path.join(C.folder(beast), f"{name}.glb")
        both = [*([("in the pack", (play.Model(path), {}))] if os.path.exists(path) else []), ("now", (model, strides))]
        both = [(text, preview.Stage(its, R), its.clips[clip][0]) for text, (its, _) in both]
        for k in range(FPS * 4):
            R.column([one.shot(clip, k / FPS % long, 50, CELL, None, f"{name}, {text}", near=2.7) for text, one, long in both], 4).save(os.path.join(folder, f"{name}_{k:05}.png"), compress_level=1)
        return FPS * 4
    walk, run = gaits.speeds(name)
    about = runtime.Journey("goes about", 5.0, [(0, walk, 0, None), (1.2, run, 0, None), (2.6, walk, 0, None), (4.3, 0, 0, None)], {1.2: "runs", 2.6: "walks", 4.3: "stops"}, 3.1)
    takes = []
    for text, (its, go) in both:
        seen = played(its, go, name, about, FPS)
        camera = journeys.Camera(its, R, CELL, 75, 3.1, 14)
        # A small one is seen from farther: a step is as high as ever, and it would be behind it, or out of the picture.
        camera.near = max(camera.near, 75 / camera.size)
        takes.append((text, seen, seen.world(), journeys.ledge(seen, about), camera))
    for k in range(len(takes[0][1].times)):
        R.column([camera.shot(seen, world, k, f"{name}, {text}", step) for text, seen, world, step, camera in takes], 4).save(os.path.join(folder, f"{name}_{k:05}.png"), compress_level=1)
    return len(takes[0][1].times)


def family(names, clip=None):
    """One film of several animals, a column each."""
    path = os.path.join(C.SHEETS, f"family_{names[0]}{f'_{clip}' if clip else ''}.mp4")
    with tempfile.TemporaryDirectory() as folder:
        with ProcessPoolExecutor(WORKERS) as pool:
            count = min(pool.map(celled, [(name, clip, folder) for name in names]))
        for k in range(count):
            R.row([R.Image.open(os.path.join(folder, f"{name}_{k:05}.png")) for name in names], 4).save(os.path.join(folder, f"all_{k:05}.png"), compress_level=1)
        filmed_from(os.path.join(folder, "all_%05d.png"), path)
    return path


def filmed_from(pictures, path):
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-framerate", str(FPS), "-i", pictures, "-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2", "-pix_fmt", "yuv420p", "-crf", "18", path], check=True)


def numbered(name):
    """What is measured of an animal in the pack and now."""
    beast, model, strides = made(name)
    walk, run = gaits.speeds(name)
    both = [one for one in (packed(beast), (model, strides)) if one]
    lines = [name]
    for clip, speed in (("walk", walk), ("run", run)):
        all_ = [feel.going(its, clip, go[clip], speed) for its, go in both]
        lines.append(f"  {clip}: " + ", ".join(f"{k} {' -> '.join(f'{one[k]:.2f}' for one in all_)}" for k in all_[0]))
    for journey in runtime.journeys(walk, run, told(model)):
        since = min(journey.marks)
        said = []
        for its, go in both:
            seen = [feel.passage(its, played(its, go, name, journey, rate), since, since + 0.5) for rate in RATES]
            said.append(f"slides {np.mean([one['slides'] for one in seen]):.2f} ({min(one['slides'] for one in seen):.2f} to {max(one['slides'] for one in seen):.2f} by the rate), a joint turns {max(one['turns'] for one in seen):.0f} degrees in a frame")
        lines.append(f"  {journey.name}: " + " -> ".join(said))
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("sheet", "film", "numbers", "clips", "family"))
    parser.add_argument("names", nargs="+")
    parser.add_argument("--of", help="of a film: the journeys whose name holds these words alone")
    parser.add_argument("--clip", help="of a family: this clip in place of their steps")
    asked = parser.parse_args()
    known = gallery.named()
    if unknown := [name for name in asked.names if name not in known]:
        parser.error(f"no animal is named {', '.join(unknown)}")
    os.makedirs(C.SHEETS, exist_ok=True)
    if asked.command == "clips":
        for name in asked.names:
            stage.sheet([name], True)
        return
    if asked.command == "family" and asked.clip:
        print(family(asked.names, asked.clip))
        return
    if footless := [name for name in asked.names if not skeleton.Rig(known[name]).legs]:
        parser.error(f"{', '.join(footless)}: no foot to follow over the ground; see `clips`")
    if asked.command == "family":
        print(family(asked.names))
        return
    there = [at for at, one in enumerate(runtime.journeys(1, 2)) if (asked.of or "") in one.name]
    jobs = [(name, at) for name in asked.names for at in there] if asked.command == "film" else asked.names
    with ProcessPoolExecutor(WORKERS) as pool:
        print(*pool.map({"sheet": drawn, "film": filmed, "numbers": numbered}[asked.command], jobs), sep="\n")


if __name__ == "__main__":
    main()
