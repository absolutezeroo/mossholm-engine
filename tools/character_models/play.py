"""Draws the clips of a character's `.glb` as the game plays them: the bones, the edges between them that
turn by half, the skinned meshes. For review only.

Usage: python tools/character_models/play.py [--glb FILE] [--out FILE.gif|.png] [--yaw 35] [--fps 24] clip...
A `.png` shows eight moments of each clip on a line, a `.gif` the clips side by side.
"""
import argparse, io, math, os, sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import render as R  # noqa: E402
from gltf import read_glb  # noqa: E402

SHAPES = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
TYPES = {5121: np.uint8, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}


def matrix(q, t, s=(1, 1, 1)):
    x, y, z, w = np.asarray(q, float) / np.linalg.norm(q)
    m = np.eye(4)
    m[:3, :3] = [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                 [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                 [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    m[:3, :3] *= np.asarray(s, float)
    m[:3, 3] = t
    return m


def slerp(a, b, t):
    a, b = np.asarray(a, float), np.asarray(b, float)
    d = float(a @ b)
    if d < 0:
        b, d = -b, -d
    if d > 0.9995:
        q = a + (b - a) * t
    else:
        h = math.acos(min(d, 1.0))
        q = (math.sin((1 - t) * h) * a + math.sin(t * h) * b) / math.sin(h)
    return q / np.linalg.norm(q)


class Model:
    """The nodes and clips of a `.glb`."""

    def __init__(self, path):
        self.js, self.bin = read_glb(open(path, "rb").read())
        self.nodes = self.js["nodes"]
        self.index = {n["name"]: i for i, n in enumerate(self.nodes)}
        self.parent = {c: i for i, n in enumerate(self.nodes) for c in n.get("children", [])}
        self.clips = {}
        for clip in self.js.get("animations", []):
            tracks = {}
            for channel in clip["channels"]:
                sampler = clip["samplers"][channel["sampler"]]
                times, values = self.read(sampler["input"])[:, 0], self.read(sampler["output"])
                tracks[channel["target"]["node"], channel["target"]["path"]] = times, values
            self.clips[clip["name"]] = max(t[-1] for t, _ in tracks.values()), tracks

    def read(self, accessor):
        a = self.js["accessors"][accessor]
        view, n = self.js["bufferViews"][a["bufferView"]], SHAPES[a["type"]]
        assert "byteStride" not in view, "interleaved buffers are not read"
        start = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        return np.frombuffer(self.bin, TYPES[a["componentType"]], a["count"] * n, start).reshape(-1, n).astype(float)

    def places(self, clip=None, time=0.0):
        """The place of every node in the model at `time` of `clip`, or at rest."""
        tracks = self.clips[clip][1] if clip else {}
        held = {}

        def value(i, path, rest):
            if (i, path) not in tracks:
                return rest
            times, values = tracks[i, path]
            k = int(np.clip(np.searchsorted(times, time) - 1, 0, max(len(times) - 2, 0)))
            if len(times) == 1 or time <= times[0]:
                return values[0]
            t = min((time - times[k]) / (times[k + 1] - times[k]), 1.0)
            return slerp(values[k], values[k + 1], t) if path == "rotation" else values[k] * (1 - t) + values[k + 1] * t

        for i, n in enumerate(self.nodes):
            held[i] = [value(i, "rotation", n.get("rotation", (0, 0, 0, 1))),
                       value(i, "translation", n.get("translation", (0, 0, 0))), n.get("scale", (1, 1, 1))]
        for name, i in self.index.items():
            if name.endswith("_mid"):
                below = held[self.index[name[:-4]]]
                held[i] = [slerp((0, 0, 0, 1), below[0], 0.5), below[1], held[i][2]]
        out = {}

        def place(i):
            if i not in out:
                own = matrix(*held[i])
                out[i] = place(self.parent[i]) @ own if i in self.parent else own
            return out[i]
        for i in range(len(self.nodes)):
            place(i)
        return out

    def drawn(self, places):
        """The model as `render.render` draws it, in texels."""
        P, UV, N = [], [], []
        view = self.js["bufferViews"][self.js["images"][0]["bufferView"]]
        tex = Image.open(io.BytesIO(self.bin[view["byteOffset"]:view["byteOffset"] + view["byteLength"]])).convert("RGBA")
        for i, n in enumerate(self.nodes):
            if "mesh" not in n:
                continue
            for prim in self.js["meshes"][n["mesh"]]["primitives"]:
                at = prim["attributes"]
                pos = np.c_[self.read(at["POSITION"]), np.ones(self.js["accessors"][at["POSITION"]]["count"])]
                if "skin" in n:
                    skin = self.js["skins"][n["skin"]]
                    back = self.read(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
                    holds = np.array([places[j] @ b for j, b in zip(skin["joints"], back)])
                    # Each corner goes with the bones that hold it, as much as each does.
                    goes = np.einsum("nk,nkij->nij", self.read(at["WEIGHTS_0"]), holds[self.read(at["JOINTS_0"]).astype(int)])
                    pos = np.einsum("nij,nj->ni", goes, pos)
                else:
                    goes = np.broadcast_to(places[i], (len(pos), 4, 4))
                    pos = pos @ places[i].T
                nrm = np.einsum("nij,nj->ni", goes[:, :3, :3], self.read(at["NORMAL"]))
                index = self.read(prim["indices"])[:, 0].astype(int).reshape(-1, 3)
                P.append(pos[:, :3][index] * 16)
                UV.append((self.read(at["TEXCOORD_0"]) * (tex.width, tex.height))[index])
                N.append(nrm[index[:, 0]] / np.maximum(np.linalg.norm(nrm[index[:, 0]], axis=1, keepdims=True), 1e-9))
        return {"P": np.concatenate(P), "UV": np.concatenate(UV), "N": np.concatenate(N), "tex": np.asarray(tex)}


def frame(job):
    path, clip, time, size, view, text = job
    model = Model(path)
    drawn = model.drawn(model.places(clip, time))
    return R.label(R.render(drawn, *size, bg=(58, 66, 82), **view), text)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("clips", nargs="+", help="clip, or clip@file.glb")
    parser.add_argument("--glb", default=os.path.join(HERE, "../../content/mossholm_survival/assets/models/player/slim.glb"))
    parser.add_argument("--out", default=os.path.join(HERE, "../../target/character_models/clips.gif"))
    parser.add_argument("--yaw", type=float, default=50)
    parser.add_argument("--pitch", type=float, default=8)
    parser.add_argument("--fps", type=int, default=24)
    parser.add_argument("--seconds", type=float, default=3.0)
    parser.add_argument("--moments", type=int, default=8)
    args = parser.parse_args()
    view = dict(yaw=args.yaw, pitch=args.pitch, target=(0, 14, 0), dist=130)
    wanted = [(c.split("@")[0], c.split("@")[1] if "@" in c else args.glb) for c in args.clips]
    long = {(c, g): Model(g).clips[c][0] for c, g in wanted}
    still = args.out.endswith(".png")
    count = args.moments if still else round(args.seconds * args.fps)
    jobs = [(g, c, long[c, g] * k / count if still else (k / args.fps) % long[c, g], (170, 230) if still else (230, 310),
             view, f"{c} {k / count:.2f}" if still else c) for c, g in wanted for k in range(count)]
    with ProcessPoolExecutor(6) as pool:
        images = list(pool.map(frame, jobs, chunksize=4))
    lines = [images[i:i + count] for i in range(0, len(images), count)]
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    if still:
        R.column([R.row(line) for line in lines]).save(args.out)
    else:
        wide = 5
        frames = [R.column([R.row([line[k] for line in lines[i:i + wide]]) for i in range(0, len(lines), wide)])
                  for k in range(count)]
        frames[0].save(args.out, save_all=True, append_images=frames[1:], duration=round(1000 / args.fps), loop=0)
    print(args.out)


if __name__ == "__main__":
    main()
