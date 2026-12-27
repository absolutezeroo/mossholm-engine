"""Paints the textures of the preview screen, the fire of a furnace's and the icons of the statuses
and the states of the menus' buttons (`assets/textures/gui/`): our own, no third-party pixels.

A bevelled panel and button to nine-slice (their borders are the `slice` of the look), and an
arrow drawn twice, empty and full, that a gauge reveals; an icon a status, 16 x 16, and the engine
pack's for one that has none. Run from the repository root:
`python tools/screen_textures/build.py`.
"""

from pathlib import Path

from PIL import Image, ImageColor

OUT = Path("content/mossholm_survival/assets/textures/gui")
ENGINE = Path("content/mossholm/assets/textures/gui")

LINE = (73, 51, 51, 255)


def bevelled(size, face, light, dark, depth):
    """A square with a one-pixel outline, then `depth` pixels of light above and left and of
    shadow below and right: nine-slice it with `depth + 1`."""
    image = Image.new("RGBA", (size, size), face)
    last = size - 1
    for y in range(size):
        for x in range(size):
            top = min(x, y)
            bottom = min(last - x, last - y)
            if min(top, bottom) == 0:
                colour = LINE
            elif min(top, bottom) <= depth:
                colour = light if top < bottom else dark if bottom < top else face
            else:
                continue
            image.putpixel((x, y), colour)
    return image


def banded(top, side, face, bottom):
    """A 24 x 24 button lit from above: a band of `top`, each a height and a colour, then of `bottom`, and
    between them `face` with two pixels of `side` on its left. Nine-slice it with 4."""
    image = Image.new("RGBA", (24, 24), ImageColor.getcolor(face, "RGBA"))
    image.paste(ImageColor.getcolor(side, "RGBA"), (0, 0, 2, 24))
    image.paste(ImageColor.getcolor(top[1], "RGBA"), (0, 0, 24, top[0]))
    image.paste(ImageColor.getcolor(bottom[1], "RGBA"), (0, 24 - bottom[0], 24, 24))
    return image


# The states of the menus' two buttons, `mh_action` and `mh_soft`, whose resting pictures are not
# painted here. Pressed, the light comes from below: the button is sunk and its size the same.
BUTTON_STATES = {
    "mh_action_hover": ((2, "#f6ffe4ff"), "#e6ffc4ff", "#d6ffa6f5", (3, "#7fb568ff")),
    "mh_action_pressed": ((3, "#4f7a41ff"), "#86b866ff", "#9ad464f0", (2, "#c4f08eff")),
    "mh_action_disabled": ((2, "#9aa996e6"), "#92a28ee6", "#8a9a86e6", (3, "#566657ff")),
    "mh_soft_hover": ((2, "#b3eeff5a"), "#ffffff14", "#ffffff14", (3, "#04151b7a")),
    "mh_soft_pressed": ((3, "#04151b8c"), "#04151b28", "#04151b28", (2, "#b3eeff28")),
    "mh_soft_disabled": ((2, "#b3eeff0c"), "#04151b3c", "#04151b3c", (3, "#04151b40")),
}


def arrow(colour):
    """An arrow to the right, 24 x 16: a shaft and a head."""
    image = Image.new("RGBA", (24, 16), (0, 0, 0, 0))
    for y in range(16):
        for x in range(24):
            shaft = x < 14 and 5 <= y <= 10
            head = x >= 14 and abs(2 * y - 15) <= 2 * (22 - x) - 1
            if shaft or head:
                image.putpixel((x, y), colour)
    return image


# What burns in a furnace, 16 x 16: revealed from below as far as fuel is left, over its hollow.
FIRE = ({"r": "#c8371b", "o": "#f07a23", "y": "#ffd45a", "w": "#fff3c4"}, """
................
.......r........
.......rr.......
...r...rrr......
...rr.rrorr..r..
..rrr.rroorr.rr.
..rorrrooorrrrr.
.rrorroooorrorr.
.roorrooyoorror.
.rooorooyyooror.
.rooyooyyyyooor.
.rroyyyywwyyoor.
..rooyywwwyyor..
..rrooywwwyorr..
...rrooyyyorr...
................""")


def fire(hollow):
    """The fire; `hollow`: all of it one colour, as the empty arrow."""
    palette, rows = FIRE
    image = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    for y, row in enumerate(rows.strip("\n").split("\n")):
        for x, letter in enumerate(row):
            if letter != ".":
                colour = (229, 182, 127, 255) if hollow else (*ImageColor.getrgb(palette[letter]), 255)
                image.putpixel((x, y), colour)
    return image


# The icons: each letter is a colour of its palette, a dot nothing. Every one is given a dark outline.
ICONS = {
    "status_burning": ({"r": "#c8371b", "o": "#f07a23", "y": "#ffd45a", "w": "#fff3c4"}, """
................
........r.......
.......rr.......
.......rrr......
....r..rorr.....
....rr.roor.r...
...rrrrroorrr...
...rorrooorrr...
...roorooyoor...
..rrooooyyoorr..
..rroooyyyyoor..
..rrooyywwyoor..
...rooywwwyor...
....royywwyr....
......yyyy......
................"""),
    "status_poison": ({"g": "#5f9e3a", "l": "#a6e06a", "d": "#3c6b28", "c": "#c9a87a"}, """
................
......cccc......
......cccc......
......gllg......
......gllg......
.....gg..lg.....
....gg....lg....
...gddddddddg...
...gdglddddlg...
..gddlldddddlg..
..gddlddddlddg..
..gdddddddddgg..
...gddddlddgg...
....ggddddgg....
.....gggggg.....
................"""),
    "status_slowness": ({"b": "#5a6a8a", "l": "#93a4c4", "d": "#3f4b66"}, """
................
.....bbbbbb.....
....bb....lb....
....b......l....
....b......l....
....bb....lb....
..bbbbbbbbbbbb..
..bllllllllldb..
.bbllbbbbbbddbb.
.blllbbbbbbbddb.
.bllbbbbbbbbddb.
bbllbbbbbbbbbddb
blllbbbbbbbbbddb
blbbbbbbbbbbdddb
bbddddddddddddbb
................"""),
    "status_swiftness": ({"b": "#4aa8d8", "l": "#bfeaff", "d": "#2f7aa6"}, """
................
.......bb.......
.......bbb......
.bb....blbb.....
.bbb...bllbb....
.blbb..blllbb...
.bllbb.bllllbb..
.blllbbblllllbb.
.bllldbblllldbb.
.blldb.bllldb...
.bldb..blldb....
.bdb...bldb.....
.bb....bdb......
.......bb.......
................
................"""),
    "status_leaping": ({"g": "#4f9c3c", "l": "#b8f09a", "d": "#356e29"}, """
................
.......gg.......
......gllg......
.....gllllg.....
....gllllllg....
...gllllllllg...
...ggggllgggg...
......gllg......
......gllg......
......glld......
......glld......
......gddd......
................
..gg...gg...gg..
...gggg..gggg...
................"""),
    "status_feather_fall": ({"w": "#ffffff", "s": "#c9d3e2", "q": "#8b97ad"}, """
................
...........www..
.........wwwww..
........wwwwqw..
.......wwwwqww..
......wwwwqwws..
.....wwwwqwws...
....wwwwqwwss...
....wwwqwwss....
...wwwqwwss.....
...wwqwwss......
...wqwsss.......
...qsss.........
..q.............
.q..............
................"""),
    "status_fire_resistance": ({"s": "#8f98a8", "l": "#c8d0dd", "o": "#f07a23", "y": "#ffd45a", "r": "#c8371b"}, """
................
..ss..ssss..ss..
..lsssllllssss..
..llllllllllls..
..lll..or.llls..
..ll..orr..lls..
..ll.rroor.lls..
..ll.rooor.lls..
..ll.royyor.ls..
..lllryyyor.ls..
...ll.ryyr.ls...
...lll.rr.lls...
....llllllss....
.....lllsss.....
.......ss.......
................"""),
    "status_regeneration": ({"r": "#d8344f", "l": "#ff9ab0", "d": "#9c2038", "w": "#ffffff"}, """
................
...rrr....rrr...
..rllrr..rrrrr..
.rllrrrrrrrrrrr.
.rlrrrrwwrrrrrr.
.rlrrrrwwrrrrrd.
.rrrrrrwwrrrrrd.
.rrrwwwwwwwwrrd.
..rrwwwwwwwwrd..
..rrrrrwwrrrrd..
...rrrrwwrrrd...
....rrrwwrrd....
.....rrrrrd.....
......rrrd......
.......rd.......
................"""),
}
STATUS = ({"p": "#8a6bd8", "l": "#c9b6ff", "d": "#5b3fa6"}, """
................
.......pp.......
.......pp.......
......pllp......
......pllp......
......pllp......
..pppppllppppp..
.pplllllllllldp.
..pplllllllldp..
...ppllllllpp...
....pllllldp....
....plllldlp....
...pllldpllp....
...pldpp.pplp...
...pp......pp...
................""")

OUTLINE = (36, 26, 32, 255)


def icon(palette, rows):
    """The icon drawn by `rows`, with an outline around it where there is room."""
    rows = rows.strip("\n").split("\n")
    if [len(row) for row in rows] != [16] * 16:
        raise ValueError(f"not 16 x 16: {[len(row) for row in rows]}")
    image = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    painted = {(x, y): letter for y, row in enumerate(rows) for x, letter in enumerate(row) if letter != "."}
    for (x, y), letter in painted.items():
        image.putpixel((x, y), (*ImageColor.getrgb(palette[letter]), 255))
        for beside in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)):
            if beside not in painted and all(0 <= side < 16 for side in beside):
                image.putpixel(beside, OUTLINE)
    return image


# Ten of them in a line, one every ten pixels, as the hearts: full, and the hollow behind.
BITE = ({"r": "#c8542b", "l": "#eb9156", "d": "#8a3218", "g": "#5f9e3a", "o": "#2a1410"}, """
....oo...
...ogo...
.oooooo..
olrrrrro.
olrrrrdo.
olrrrrdo.
orrrrddo.
.orrddo..
..oooo...""")


def line_of_ten(palette, rows, hollow):
    """`rows` ten times; `hollow`: all but its outline of one dark colour."""
    image = Image.new("RGBA", (99, 9), (0, 0, 0, 0))
    for y, row in enumerate(rows.strip().splitlines()):
        for x, letter in enumerate(row):
            if letter == ".":
                continue
            colour = palette[letter] if letter == "o" or not hollow else "#3b2a26"
            for place in range(10):
                image.putpixel((x + 10 * place, y), ImageColor.getcolor(colour, "RGBA"))
    return image


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    textures = {
        "panel": bevelled(16, (255, 215, 168, 255), (183, 91, 95, 255), (156, 67, 81, 255), 3),
        "button": bevelled(12, (250, 229, 184, 255), (255, 243, 212, 255), (199, 137, 93, 255), 2),
        "button_hover": bevelled(12, (255, 243, 212, 255), (255, 250, 236, 255), (199, 137, 93, 255), 2),
        "button_pressed": bevelled(12, (229, 182, 127, 255), (199, 137, 93, 255), (250, 229, 184, 255), 2),
        "button_disabled": bevelled(12, (217, 195, 160, 255), (229, 212, 182, 255), (176, 152, 120, 255), 2),
        "arrow_empty": arrow((229, 182, 127, 255)),
        "arrow": arrow((183, 91, 95, 255)),
        "fire_empty": fire(True),
        "fire": fire(False),
    }
    textures |= {name: icon(*drawn) for name, drawn in ICONS.items()}
    textures |= {name: banded(*drawn) for name, drawn in BUTTON_STATES.items()}
    icon(*STATUS).save(ENGINE / "status.png", optimize=True)
    line_of_ten(*BITE, False).save(OUT / "hunger.png", optimize=True)
    line_of_ten(*BITE, True).save(OUT / "hunger_empty.png", optimize=True)
    for name, image in textures.items():
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
