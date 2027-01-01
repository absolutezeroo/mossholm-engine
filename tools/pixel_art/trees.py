"""The trees of the pack, grown from its own programs by the rules of `game_worldgen::features`, to look at leaves and bark where they are seen.
A flat face says next to nothing of a crown. Drawn by `voxels.py`, NOT by the game: no fog, and the light under a crown is a guess.

    python tools/pixel_art/trees.py KIND...     `oak`, `large_oak`, `spruce`...: a kind of `features` of the pack's `worldgen.ron`

Writes target/pixel_art/tree_KIND.png: on the left with the textures the pack holds, on the right with those the scripts draw; from afar, then
from under its edge. Which cells of its rim are skipped is drawn here, not as in a world."""
import math
import random
import sys
from multiprocessing import Pool

import numpy as np
from PIL import Image, ImageDraw

import ron
import voxels
from block_sheet import faces
from catalogue import PACK, REPO, looks
from preview import BACK, _font

STEP = {"u": (0, 1, 0), "d": (0, -1, 0), "n": (0, 0, -1), "s": (0, 0, 1), "e": (1, 0, 0), "w": (-1, 0, 0)}
LEAF, WOOD, EARTH, GROUND = 1, 2, 3, 4
MARGIN = 9


def _plus(a, b):
    return tuple(i + j for i, j in zip(a, b))


def cells_of(program):
    """[(cell, number of its parent or None)], each after its parent: a letter steps, brackets come back to where they opened."""
    cells, forks, here = [((0, 0, 0), None)], [], 0
    for letter in program:
        if letter == "[":
            forks.append(here)
        elif letter == "]":
            here = forks.pop()
        else:
            cells.append((_plus(cells[here][0], STEP[letter]), here))
            here = len(cells) - 1
    return cells


def grown(kind, program, seed=3):
    """({cell: how thick its wood is, 1 to 8}, the cells of its leaves) of one of `features.kinds`."""
    cells = cells_of(program)
    area = [kind["taper"]] * len(cells)
    for k in range(len(cells) - 1, 0, -1):
        area[cells[k][1]] += area[k]
    wood, thick = {}, []
    for (cell, parent), much in zip(cells, area):
        here = min(8, max(1, math.ceil(math.sqrt(much))))
        if parent is not None:
            here = min(here, thick[parent], kind["limb_radius"] if cells[parent][0][1] == cell[1] else 8)
        if kind.get("widen") and much >= kind["widen"]:
            here = 8
            wood.update({_plus(cell, (i, 0, j)): 8 for i in (0, 1) for j in (0, 1)})
        thick.append(here)
        wood[cell] = here
    cover, leaves, drawn, rng = kind.get("cover"), set(), {}, random.Random(seed)
    if cover:
        wide, high = cover["radius"], cover["height"]
        disc = [(i, j, k) for j in range(-high, high + 1) for k in range(-wide, wide + 1) for i in range(-wide, wide + 1) if i * i + k * k <= wide * wide + wide]
        for cell, here in wood.items():
            if here > cover["around"] or cell[1] < 0:
                continue
            for i, j, k in disc:
                at = _plus(cell, (i, j, k))
                rim = i * i + k * k > (wide - 1) * wide or (high > 0 and abs(j) == high)
                if not rim or drawn.setdefault(at, rng.random()) >= cover["skip"]:
                    leaves.add(at)
    return wood, leaves - set(wood)


class Trees(voxels.Scene):
    """`thick`: how thick the wood of each cell is, of 16 to each side of its middle; it has an arm to each of its own beside it. `sky`: the light
    of each cell. Of a mass of leaves only its outside and one layer within are drawn (`culled_by_its_kind` of the mesher)."""

    def __init__(self, cells, blocks, thick, sky):
        super().__init__(cells, blocks)
        self.thick, self.sky = thick, sky

    def _held(self, grid, cell):
        inside = ((cell >= 0) & (cell < grid.shape)).all(-1)
        at = np.clip(cell, 0, np.array(grid.shape) - 1)
        return np.where(inside, grid[at[..., 0], at[..., 1], at[..., 2]], 0)

    def _wood(self, eye, rays, cell):
        """Where each ray meets the wood of its cell, inf if it does not, and across which axis."""
        half, near, axis, from_ = self._held(self.thick, cell) / 16, np.full(len(cell), np.inf), np.zeros(len(cell), int), eye - cell

        def box(low, high, there):
            one, other = (low - from_) / rays, (high - from_) / rays
            enters, leaves = np.minimum(one, other), np.maximum(one, other)
            at = enters.max(1)
            hit = there & (at <= leaves.min(1)) & (at > 1e-6) & (at < near)
            near[hit], axis[hit] = at[hit], enters.argmax(1)[hit]

        box(0.5 - half[:, None], 0.5 + half[:, None], half > 0)
        for way in voxels.OUT:
            arm = np.minimum(half, self._held(self.thick, cell + way) / 16)
            if way[1] < 0:
                arm = np.where(self.at(cell + way) == GROUND, half, arm)
            low, high, k = np.repeat(0.5 - arm[:, None], 3, 1), np.repeat(0.5 + arm[:, None], 3, 1), abs(way).argmax()
            low[:, k], high[:, k] = (0.5, 1) if way[k] > 0 else (0, 0.5)
            box(low, high, arm > 0)
        return near, axis

    def cast(self, eye, rays, step):
        rays = np.where(np.abs(rays) < 1e-9, 1e-9, rays)
        long = np.linalg.norm(rays, axis=1)
        up = rays[:, 1] / long
        out = voxels.SKY * (1 - np.clip(up, 0, 1)[:, None] * 0.35) + 0.12 * (1 - np.clip(up * 3, 0, 1))[:, None]
        first, last = (-eye) / rays, (np.array(self.cells.shape) - eye) / rays
        enters, leaves = np.minimum(first, last), np.maximum(first, last)
        near, face_axis = np.maximum(enters.max(1), 0), enters.argmax(1)
        left = np.flatnonzero(leaves.min(1) > near)
        way, rays, long, t0, axis = np.sign(rays[left]).astype(int), rays[left], long[left], near[left], face_axis[left]
        cell = np.floor(eye + rays * (t0 + 1e-6)[:, None]).astype(int)
        after = ((cell + (way > 0)) - eye) / rays
        for _ in range(sum(self.cells.shape) + 3):
            if not len(left):
                break
            block, at, across, row = self.at(cell), t0.copy(), axis.copy(), np.arange(len(left))
            wood = np.flatnonzero(block == WOOD)
            if len(wood):
                at[wood], across[wood] = self._wood(eye, rays[wood], cell[wood])
            back = np.zeros_like(cell)
            back[row, axis] = -way[row, axis]
            hidden = (block == LEAF) & (self.at(cell + back) == LEAF) & (self.at(cell + 2 * back) == LEAF)
            hit, done = np.flatnonzero((block > 0) & np.isfinite(at) & ~hidden), np.zeros(len(left), bool)
            if len(hit):
                face = 2 * across[hit] + (way[hit, across[hit]] > 0)
                place = eye + rays[hit] * at[hit, None] - cell[hit]
                s, t = (place * voxels.RIGHT[face]).sum(1) % 1, (place * voxels.DOWN[face]).sum(1) % 1
                lod = np.log2(np.maximum(32 * step * at[hit] * long[hit] / np.abs(rays[hit, across[hit]]), 1e-6))
                colour = self.sample(block[hit], face, cell[hit], s, t, lod)
                solid = colour[:, 3] >= voxels.CUTOFF
                shown, front = hit[solid], np.clip(cell[hit[solid]] + voxels.OUT[face[solid]], 0, np.array(self.cells.shape) - 1)
                light = self.shade(cell[shown], face[solid], s[solid], t[solid]) * self.sky[tuple(front.T)]
                out[left[shown]], done[shown] = colour[solid, :3] * light[:, None], True
            axis = after.argmin(1)
            t0 = after[row, axis]
            cell = cell.copy()
            cell[row, axis] += way[row, axis]
            after[row, axis] += way[row, axis] / rays[row, axis]
            keep = ~(done | ((cell < 0) & (way < 0) | (cell >= self.cells.shape) & (way > 0)).any(1))
            left, way, rays, long, t0, axis, cell, after = (v[keep] for v in (left, way, rays, long, t0, axis, cell, after))
        return out


def _light(cells, thick):
    """Less under each leaf, and it spreads sideways."""
    sky, light = np.ones(cells.shape), np.ones((cells.shape[0], cells.shape[2]))
    for y in range(cells.shape[1] - 1, -1, -1):
        sky[:, y], here = light, cells[:, y]
        light = np.where(here == LEAF, light * 0.86, np.where((here == WOOD) & (thick[:, y] > 6), light * 0.8, np.where(here > WOOD, 0, light)))
        for axis in (0, 1):
            light = (2 * light + np.roll(light, 1, axis) + np.roll(light, -1, axis)) / 4
    return 0.42 + 0.58 * sky


def _worn(block, drawn):
    """The faces of a block of the pack, those of a branch those of its log."""
    made, turned, _ = faces(looks()[block].faces["up"], drawn)
    return made, turned


def planted(kind, program, drawn=None):
    """(the scene of a tree on grass, its middle, how high and how wide it is); `drawn`: textures in the place of the pack's."""
    wood, leaves = grown(kind, program)
    every = [*wood, *leaves]
    low, high = (np.array([f(cell[k] for cell in every) for k in range(3)]) for f in (min, max))
    lift = 2 + kind.get("lift", 0) * 2
    move, shape = (MARGIN - low[0], lift, MARGIN - low[2]), tuple(high - low + 1 + 2 * MARGIN)
    cells = np.zeros((shape[0], high[1] + lift + 2, shape[2]), int)
    thick = np.zeros_like(cells)
    cells[:, 0], cells[:, 1] = EARTH, GROUND
    for block, parts in ((LEAF, dict.fromkeys(leaves, 0)), (WOOD, wood)):
        for cell, here in parts.items():
            at = _plus(cell, move)
            if at[1] > 1:
                cells[at], thick[at] = block, here
    name = lambda said: said.split(":")[1].split("[")[0]
    blocks = [_worn(name(kind["cover"]["block"]), drawn), _worn(name(kind["stem"]), drawn), _worn("dirt", drawn), _worn("grass_block", drawn)]
    return Trees(cells, blocks, thick, _light(cells, thick)), np.array(shape) / 2, cells.shape[1], max(high[0] - low[0], high[2] - low[2])


def looked_at(kind, program, drawn, near):
    """The tree from afar or, `near`, from under its edge."""
    scene, middle, high, wide = planted(kind, program, drawn)
    x, z, far = middle[0], middle[2], max(high + 2, wide * 1.25) * 1.12 + 3
    if near:
        return scene.look((x - wide * 0.42 - 2.5, 3.6, z + wide * 0.42 + 4.5), (x + 0.5, high * 0.62, z), (560, 440), fov=62)
    return scene.look((x - far * 0.62, high / 2 + far * 0.16, z + far * 0.82), (x, high / 2, z), (560, 620), fov=52)


def main(names):
    import studio
    said = ron.read((REPO / PACK / "world/worldgen.ron").read_text(encoding="utf-8"))["features"]
    kinds = {kind["name"].split(":")[1]: kind for kind in said["kinds"] if (kind.get("cover") or {}).get("block")}
    if not names or set(names) - set(kinds):
        raise SystemExit(f"name some of: {', '.join(kinds)}")
    drawn = {name: picture.draw() for name, picture in studio.pictures().items() if picture.kind != "item" and name.endswith(("_leaves", "_log_side", "_log_top"))}
    program = lambda name: (classes := said["programs"][kinds[name]["programs"]])[min(1, len(classes) - 1)][1]
    with Pool(4) as pool:
        views = iter(pool.starmap(looked_at, [(kinds[name], program(name), textures, near) for name in names for textures in (None, drawn) for near in (False, True)], 1))
    for name in names:
        out = Image.new("RGB", (1132, 1108), BACK[:3])
        ImageDraw.Draw(out).text((8, 8), f"{name}: the pack's, then what is drawn. Python, not the game", fill="white", font=_font(20))
        for place in ((0, 40), (0, 668), (572, 40), (572, 668)):
            out.paste(next(views).convert("RGB"), place)
        path = studio.OUT / f"tree_{name}.png"
        out.save(path)
        print(path)


if __name__ == "__main__":
    main(sys.argv[1:])
