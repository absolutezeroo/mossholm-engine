"""What the look of an animal (`assets/creatures/<name>.ron`) must say of its model: how far it goes in a turn of its legs, the clips of its leap, and
what it does by itself now and then. Written there with the model, by `gallery.py install`; the rest of the file is written by hand."""
import os
import re

NOTE = "    // What it does by itself now and then, written with its model by `tools/creature_models/gallery.py`.\n"
BLOCK = re.compile(re.escape(NOTE) + r"    fidgets: \{\n(?:        .*\n)*    \},\n")
LEAP = "        // Up each step of the land, and where it stops there.\n" + "".join(f'        {clip}: (clip: "{clip}"),\n' for clip in ("jump_start", "fall", "land"))
LEFT = re.compile(r'"fidgets\.\w+"(?:, )?')


def path(beast, repo):
    return os.path.join(repo, "content", getattr(beast, "pack", None) or "mossholm_survival", "assets", "creatures", f"{beast.name}.ron")


def _number(v):
    return f"{v:.2f}".rstrip("0").rstrip(".")


def line(name, one):
    least, most = one.every
    said = f'        "{name}": (clip: "{name}", every_s: ({_number(least)}, {_number(most)})'
    return said + (", moving: true" if one.moving else "") + (f", fade_ms: {one.fade_ms}" if one.fade_ms != 200 else "") + "),\n"


def elder(text):
    """The name of the look that this one is based on, if it is."""
    based = re.search(r'^    based_on: "(\w+)",\n', text, re.M)
    return based and based[1]


def written(beast, text, elder):
    """The text of its look as it must be, from the one there is. `elder`: the animal whose look it is based on, if it is."""
    moves = beast.moves
    for clip, stride in moves.strides.items():
        if clip in moves.gaits:
            text = re.sub(rf'({clip}: \(clip: "{clip}", stride: )[\d.]+', lambda m: m[1] + _number(stride), text)
    if moves.leaps and not (elder is not None and elder.moves.leaps) and "jump_start: " not in text:
        # Else it does so as it stands, its legs straight under it.
        text = re.sub(r'(        run: \(.*\n)', lambda m: m[1] + LEAP, text, count=1)
    own = {name: line(name, one) for name, one in moves.fidgets.items()}
    gone = []
    if elder is not None:
        its = {name: line(name, one) for name, one in elder.moves.fidgets.items()}
        gone = [name for name in its if name not in own]
        own = {name: said for name, said in own.items() if its.get(name) != said}
        other = [clip for clip in moves.gaits if _number(moves.strides[clip]) != _number(elder.moves.strides.get(clip, 0))]
        if other and "    plays: {" not in text:
            # Its steps are not those of the one it is based on.
            at = re.search(r"^    (?:model|based_on): .*\n(?!    model)", text, re.M).end()
            said = "".join(f'        {clip}: (clip: "{clip}", stride: {_number(moves.strides[clip])}),\n' for clip in other)
            text = text[:at] + "    plays: {\n" + said + "    },\n" + text[at:]
    text = BLOCK.sub("", text)
    if own:
        block = NOTE + "    fidgets: {\n" + "".join(own.values()) + "    },\n"
        at = re.search(r"^    (?:head|gives|calls|steps|coats|sizes|glides|leans|swarm|shown): ?|^    // What its calls|^\)", text, re.M)
        text = text[:at.start()] + block + text[at.start():]
    left = re.search(r"^    without: \[(.*)\],\n", text, re.M)
    others = [s for s in re.findall(r'"[^"]+"', left[1]) if not LEFT.fullmatch(s)] if left else []
    all_ = others + [f'"fidgets.{name}"' for name in gone]
    if left:
        text = text[:left.start()] + text[left.end():]
    if all_:
        at = re.search(r'^    based_on: "\w+",\n', text, re.M).end()
        text = text[:at] + f"    without: [{', '.join(all_)}],\n" + text[at:]
    return text
