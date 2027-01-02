"""The sheet of a block's face: what one counts on a wall, how it lies in a small place with its neighbours, what is left of it
from afar, and what its matter looks like elsewhere in the pack. Drawn in Python (`voxels.py`), not by the game."""
import textwrap

from PIL import Image, ImageDraw

import alike
import craft
import matters
import voxels
from catalogue import PACK, REPO, looks, uses
from preview import BACK, _font, code, enlarge, frame

FAR = (8, 16, 32, 64)
WIDE, HIGH = 2000, 1420
# What a matter lies against in the world, when its picture does not say.
AGAINST = {"rock": ("dirt", "gravel"), "ore": ("stone", "dirt"), "soil": ("stone", "sand"), "grain": ("dirt", "stone"), "planks": ("cobblestone", "oak_log_side"),
           "bark": ("dirt", "oak_planks"), "leaves": ("oak_log_side", "dirt"), "masonry": ("oak_planks", "dirt"), "growth": ("dirt", "stone"),
           "crystal": ("stone", "calcite"), "metal": ("smooth_stone", "oak_planks"), "ice": ("stone", "dirt"), "cloth": ("oak_planks", "cobblestone")}


def texture(name):
    return frame(Image.open(REPO / PACK / "assets/textures/blocks" / f"{name}.png").convert("RGBA"))


def faces(name, drawn=None, top=None):
    """(the six faces of a block that wears the texture, those that turn, what the pack says of it), the pictures of `drawn` in the
    place of those it holds; of a plain cube of it when no whole block does."""
    drawn = drawn or {}
    look = next((look for look in uses(name) if look.cube), None)
    if look is None:
        plain = drawn.get(name) or texture(name)
        return {**dict.fromkeys(voxels.NAMES, plain), **(dict(up=top, down=top) if top else {})}, (), "no whole block wears it yet: a plain cube"
    held = lambda of: drawn.get(of) or texture(of)
    made = {}
    for face in voxels.NAMES:
        over, tint = look.over.get(face), look.tint.get(face)
        made[face] = voxels.worn(held(look.faces[face]), tint, held(over[0]) if over else None, over and over[1])
    if top:
        made["up"] = made["down"] = top
    said = [f"as `{look.block}` wears it", *([f"tinted {next(iter(look.tint.values()))}"] if look.tint else []),
            *(["something laid over"] if look.over else []), *([f"turned at random: {', '.join(look.turned)}"] if look.turned else [])]
    return made, look.turned, "; ".join(said)


def shown(name):
    """What the sheet depends on but the picture itself."""
    return repr(("sheet 2", [(look.block, look.faces, look.tint, look.over, look.turned) for look in uses(name)[:1]]))


def laid(face, turns, times=8):
    """The face beside itself, turned as the game turns it."""
    out = Image.new("RGBA", (32 * times, 32 * times))
    for y in range(times):
        for x in range(times):
            out.paste(face.rotate(90 * int(voxels.quarter_turns(x, 64, y))) if turns else face, (32 * x, 32 * y))
    return out


def sheet(name, image, kind, faults, before=None, beside=(), top=None):
    out = Image.new("RGBA", (WIDE, HIGH), BACK)
    pen = ImageDraw.Draw(out)

    def put(what, at, title):
        pen.text((at[0], at[1] - 18), title, fill="white", font=_font(14))
        out.alpha_composite(what.convert("RGBA"), at)

    one = frame(image.convert("RGBA"))
    worn, turned, said = faces(name, {name: one}, frame(top) if top else None)
    matter, _ = matters.matter(name) or ("no matter known by this name", kind)
    main = next((face for face in ("south", "up", "down") if name in _names(name, face)), "south")
    pen.text((16, 8), f"{name} ({kind}, {matter})", fill="white", font=_font(22))
    pen.text((620, 2), f"code {code(image, name, shown(name))}", fill=(255, 220, 90), font=_font(30))
    pen.text((860, 14), f"{said}. Drawn in Python: the game is looked at afterwards.", fill=(190, 194, 202), font=_font(14))
    put(enlarge(one, 448 // one.width), (16, 68), "the picture, no interpolation")
    lies = laid(worn[main], main in turned)
    put(enlarge(lies, 2), (480, 68), "8 x 8 as the game lays it: what does one count?")
    put(lies.convert("L").convert("RGBA"), (1008, 68), "without colour")
    put(enlarge(laid(worn[main], main in turned, 3), 2), (1008, 360), "3 x 3")
    if before is not None:
        put(enlarge(laid(voxels.worn(frame(before), *_tint(name, main)), main in turned), 2), (1280, 68), "before, 8 x 8")
    near = [n for n in (beside or AGAINST.get(matter, ("stone", "dirt"))) if n != name][:2]
    scene = voxels.Scene(voxels.room(len(near)), [(worn, turned), *(faces(n)[:2] for n in near)])
    put(scene.look((8.2, 2.5, 12.5), (6.2, 1.9, 2), (960, 560), fov=62), (16, 640), f"floor, wall, ceiling, corners, steps; beside {', '.join(near)}")
    far = voxels.Scene(voxels.wall(), [(worn, turned)])
    for k, away in enumerate(FAR):
        put(far.look((20.3, 12.2, 1 + away), (20, 12, 1), (240, 270), voxels.TALL), (992 + 252 * k, 640), f"at {away} blocks, on a screen of 1080")
    same = [n for n in matters_of(matter) if n != name][:7]
    for k, n in enumerate(same):
        put(laid(faces(n)[0]["south"], False, 4), (992 + 142 * k, 948), n[:18])
    if same:
        pen.text((992, 914), "of the same matter in the pack", fill="white", font=_font(14))
    y = 1086
    for share, n in alike.nearest(one, name, 3) if kind == "block" else ():
        pen.text((992, y), f"its drawing is {share:.2f} that of {n} (1 is the same, 0.2 nothing in common)", fill=(255, 190, 120) if share >= alike.SAME else (190, 194, 202), font=_font(14))
        y += 18
    if kind == "block" and same:
        for key, of in (("to count", craft.counted), ("runs on", craft.running)):
            kin = sorted(of(texture(n)) for n in matters_of(matter))
            pen.text((992, y), f"{key:9} {of(one):6.2f}    its matter in the pack: {kin[0]:.2f} to {kin[-1]:.2f}", fill=(190, 194, 202), font=_font(14))
            y += 18
    held = matters.ranges().get(matter)
    if held and kind == "block":
        for key, value in matters.measures(one).items():
            low, middle, high = held[key]
            pen.text((992, y), f"{key:9} {value:6.2f}    its matter: {low:.2f} to {high:.2f}", fill=(190, 194, 202), font=_font(14))
            y += 18
    y = 1214
    pen.text((16, y), "measured:", fill="white", font=_font(16))
    for fault in faults or ["no fault measured (this says clean, not beautiful)"]:
        colour = (150, 230, 150) if not faults else (255, 150, 120) if fault.gravity == "blocks" else (255, 220, 120)
        for part in textwrap.wrap(f"{fault.rule}: {fault}" if faults else fault, 130):
            y += 20
            pen.text((16, y), part, fill=colour, font=_font(14))
    return out.convert("RGB")


def _names(name, face):
    look = next((look for look in uses(name) if look.cube), None)
    return (name,) if look is None else (look.faces.get(face), (look.over.get(face) or (None,))[0])


def _tint(name, face):
    look = next((look for look in uses(name) if look.cube), None)
    return (look.tint.get(face),) if look else ()


def matters_of(matter):
    """The textures of the pack of that matter, those of whole blocks."""
    names = {n for look in looks().values() if look.cube for n in look.faces.values()}
    return sorted(n for n in names if (matters.matter(n) or ("",))[0] == matter)


def together(all_, letters):
    """Several blocks of one family, two a line: each as it is, as it lies, as the pack had it, from afar, and in a small place.
    `all_`: (name, picture, kind, what was measured, what the pack holds, its neighbours)."""
    cell, high = WIDE // 2, 590
    out = Image.new("RGBA", (WIDE, 50 + high * ((len(all_) + 1) // 2)), BACK)
    pen = ImageDraw.Draw(out)
    pen.text((16, 6), f"code {letters}", fill=(255, 220, 90), font=_font(30))
    pen.text((230, 14), "does each have a drawing of its own? what does one count? Drawn in Python: the game is looked at afterwards.", fill="white", font=_font(14))
    drawn = {name: frame(image.convert("RGBA")) for name, image, *_ in all_}
    for k, (name, image, kind, faults, before, beside) in enumerate(all_):
        x, y = 16 + cell * (k % 2), 50 + high * (k // 2)

        def put(what, at, title):
            pen.text((x + at[0], y + at[1] - 17), title, fill="white", font=_font(13))
            out.alpha_composite(what.convert("RGBA"), (x + at[0], y + at[1]))

        # Beside what the same sheet shows, when it does: a wood is judged with its own bark.
        worn, turned, _ = faces(name, drawn)
        main = next((face for face in ("south", "up", "down") if name in _names(name, face)), "south")
        pen.text((x, y), name, fill="white", font=_font(18))
        put(enlarge(drawn[name], 8), (0, 42), "")
        put(laid(worn[main], main in turned), (264, 42), "8 x 8")
        if before is not None:
            put(laid(voxels.worn(frame(before), *_tint(name, main)), main in turned), (528, 42), "before")
        far = voxels.Scene(voxels.wall(), [(worn, turned)])
        put(far.look((20.3, 12.2, 17), (20, 12, 1), (176, 256), voxels.TALL), (792, 42), "at 16 blocks")
        scene = voxels.Scene(voxels.room(len(beside)), [(worn, turned), *(faces(near, drawn)[:2] for near in beside)])
        put(scene.look((8.2, 2.5, 12.5), (6.2, 1.9, 2), (480, 250), fov=58), (0, 320), f"beside {', '.join(beside)}")
        for j, fault in enumerate(faults or ["no fault measured"]):
            colour = (150, 230, 150) if not faults else (255, 150, 120) if fault.gravity == "blocks" else (255, 220, 120)
            for i, part in enumerate(textwrap.wrap(f"{fault.rule}: {fault}" if faults else fault, 62)):
                pen.text((x + 492, y + 322 + 42 * j + 16 * i), part, fill=colour, font=_font(13))
        if image.height > image.width:
            # A strip: each of its frames; how they move is seen in its film.
            for k in range(min(image.height // image.width, 14)):
                one = image.convert("RGBA").crop((0, k * image.width, image.width, (k + 1) * image.width))
                out.alpha_composite(enlarge(one, 2), (x + 492 + 68 * (k % 7), y + 448 + 68 * (k // 7)))
    return out.convert("RGB")
