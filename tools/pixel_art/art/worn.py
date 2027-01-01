"""What the pack `examples_worn` has worn: a quiver, a satchel, a straw hat, gloves, wings and a feather of the sky."""
import items
from palette import WOOD
from picture import Picture, among
from rules import Excuse

WORN = "content/examples_worn/assets/textures/items/"
HIDE = dict(zip("abcdefg", ("#2e1609", "#54290f", "#7a411d", "#985628", "#b56e37", "#d08b50", "#eab07a")))
BRASS = dict(zip("pqrstu", ("#4a2608", "#7d4511", "#b07420", "#dba437", "#f5d367", "#fff3b0")))
FEATHER = dict(x="#8d8a86", y="#c9c6bf", z="#f0eee8", w=WOOD[2], v=WOOD[5])

TUFT = """
....zz.
...zzyx
..zzyyx
.zzyyx.
.zyyx..
vwxx...
"""
CASE = """
................qqqp............
...............qttssp...........
..............qusbaarp..........
.............betbbaaarp.........
............bedtbbbaaarp........
...........beffetbbbaarp........
..........befffeesbbbarp........
.........befgfeeedsbbarp........
........befgfeeedddsrrqp........
.......qtffffeeeddddcrpa........
......butsffeeeddddcccba........
.....bfqtsseeeddddcccba.........
....bffeqtssreddddcccba.........
...bffffeqssrrdddcccba..........
..qefgfeeeqsrrrddccba...........
..qtffeeeddqrrrqccba............
..qutfeeeddddqrqqpa.............
..qttseeddddccqqpa..............
...qtssdddddcccba...............
...pqsrrddddccba................
....pqrrrqdccba.................
.....ppqrrqqpa..................
.......pppppp...................
"""


def quiver():
    image = items.draw(CASE, BRASS | HIDE, at=(0, 6))
    # Each arrow: where it leaves the dark of the mouth, how long its shaft shows, and its feathers.
    for foot, long, tuft in (((19, 8), 2, (20, 1)), ((20, 11), 5, (24, 1)), ((21, 14), 4, (24, 6))):
        items.bar(image, foot, long, ("vw",), FEATHER)
        items.draw(TUFT, FEATHER, at=tuft, onto=image)
    return image


SATCHEL = """
.........bbbbbb.........
.......bbeeddccbb.......
......beebbbbbbccb......
.....beeb......bcca.....
....beeb........bcca....
....bedb........bcca....
...bedb..........bcca...
...bedb..........bcca...
.bbbedbbbbbbbbbbbbccbbb.
beeffeeeeeeeeeeddddddcca
bfggffffffeeeeeeddddddca
bfgffffeeeeeeeeddddddcca
bfgfffeeeeeeeeddddddccca
bfgffeeeeeeeedddddddccca
bfffeeeeeeeeddddddddccca
bfffeeeeeqqqqqdddddcccca
bafeeeeeeqtusqddddccccab
bdaaeeeeeqtssqddddcccaaa
bedbaaeeeqsrrqddccaaacba
bedccbaaaqsrrqaaaaabccba
beddccccbqrrrpbbbccccbba
bedddcccccpppbcccccccbba
bedddccccccccccccccccbba
bddddccccccccccccccbbbba
bdddccccccccccccccbbbbba
abccccccccccccccbbbbbbaa
.aabbbbbbbbbbbbbbbbbaaa.
...aaaaaaaaaaaaaaaaa....
"""


def satchel():
    return items.draw(SATCHEL, HIDE | BRASS, at=(4, 2))


STRAW = dict(zip("abcdefg", ("#4d3209", "#7d5a1c", "#a98132", "#cda64c", "#e3c26a", "#f2dc92", "#fff3c0")))
BAND = dict(zip("PQRS", ("#4a1c12", "#74301f", "#99462f", "#ba6044")))
HAT = """
...........bbbbbbb..........
.........bbfffeeeebb........
.......bbfgggffeeeddb.......
......bfggffefeedeeddb......
......bfgfeffeedeedddca.....
.....bfgffeefedeededdca.....
.....bfgfefeeeedededdcca....
.....bffefeedeeeddedccca....
....QSSSRRSRRRRRRQRQQQQP....
....QSSRRRRRRRRRRRQQQQQP....
..bbQQSRRRRRRRRQQQQQQQPPbb..
.beefbPQQQQQQQQQQQPPPPaeddb.
bfggfeecbaaaaaaaaaaabcdedecb
bffggffeeedddcccccddeededdca
bcfefgffeefeeeedeeedeeddddca
.bcdfeffefeeedeededededdcca.
..abcddeeefedeededdedddcaa..
....aabccdddddddddddcbaa....
.......aaabbbbbbbbaaa.......
"""


def straw_hat():
    return items.draw(HAT, STRAW | BAND, at=(2, 6))


# The left glove from its back; the other, behind it, is the same turned over.
GLOVE = """
.....bb.bbb.....
....bfeabfeabb..
..bbbfeabfeabfeb
.bfeabfeabfeabea
.bfeabfeabeeabea
.bfeabfeabeeabda
.bfeeeffeeedebda
.bfgffeeeeeedeca
bbbfgfeeeeedddca
febffeeeeeddddca
fedbfeeeeddddcca
bfeeeeeedddddca.
.bfeeeeddddddca.
..bffeedddddcca.
...bfeedddddca..
...QSRRRRQQQQP..
...QSSRRRRQQQP..
...bfeeddddcca..
...bffeedddcca..
...bcccccbbbba..
....aaaaaaaaa...
"""


def gloves():
    front = items.draw(GLOVE, HIDE | BAND, at=(1, 9))
    image = items.draw(GLOVE, HIDE | BAND, at=(1, 2)).transpose(items.Image.Transpose.FLIP_LEFT_RIGHT)
    image = items.recolour(image, {HIDE["g"]: HIDE["f"]})
    image.alpha_composite(front)
    return image


WHITE = dict(zip("klmnop", ("#5d6470", "#8b93a0", "#b4bbc4", "#d6dbdf", "#eef1f1", "#ffffff")))
WING = """
......llll.....
....lloppoll...
...loppooonnl..
..lopponnoonnl.
.lopponmoonmnoR
.lponoomnonmnnR
loponmonmnnmnnR
lponomonmnmnnmR
lpnnmoonmnmnnmQ
lonomonnmnmnml.
lonmoonmnnmnml.
lonmonnmnmnnl..
.lnmonmnnmnml..
.lnmonmnnmnl...
.lmlonmnmnml...
..k.lnmnmnl....
....lnlnmnl....
....kmklnl.....
.....k.lnk.....
.......kk......
"""


def wings():
    left = items.draw(WING, WHITE | BAND, at=(1, 5))
    image = left.transpose(items.Image.Transpose.FLIP_LEFT_RIGHT)
    # The light comes from the left: the right wing is a tone darker.
    order = ("p", "o", "n", "m", "l")
    image = items.recolour(image, {WHITE[a]: WHITE[b] for a, b in zip(order, order[1:])})
    image.alpha_composite(left)
    return image


SKY = dict(zip("hijklmn", ("#1f4a73", "#2f6f9f", "#4a97c4", "#76bbdd", "#a6daee", "#d6f2fa", "#ffffff")))
PLUME = """
........................iii.
......................iimmki
....................iimmnlki
..................iimmlnlkji
.................immllnlkkji
...............iimllmnlkkji.
..............immllmnlkkjji.
.............immllmnlkkkji..
............immllmnlkkjjih..
...........immllmnlkkjjih...
..........immllmnlkkkjih....
.........iimllmnlkkjjih.....
........immilmnlkkjiih......
........imlmmnlkkjhjh.......
.......immllnlkkjjjh........
......imilmnlkkkjih.........
......immlnlkkihih..........
.....imlmnlkkjjh............
.....imlnlkkjih.............
.....iknlkjiih..............
.....inlihhh................
....inl.....................
...inl......................
..inl.......................
..nl........................
.nl.........................
"""


def sky_feather():
    return items.draw(PLUME, SKY, at=(2, 3))


def empty(draw):
    """What a slot shows while it is empty: the shape alone, flat and faint, never taken for a thing that is there."""
    def shape():
        drawn = draw()
        image = items.blank()
        for y in range(items.SIDE):
            for x in range(items.SIDE):
                if drawn.getpixel((x, y))[3]:
                    inside = all(0 <= x + i < items.SIDE and 0 <= y + j < items.SIDE and drawn.getpixel((x + i, y + j))[3]
                                 for i, j in ((1, 0), (-1, 0), (0, 1), (0, -1)))
                    image.putpixel((x, y), (150, 155, 150, 60 if inside else 110))
        return image
    return shape


SLOTS = "content/examples_worn/assets/textures/gui/"
_SHADOW = "the shape of an empty slot: one grey, seen through"
_FLAT = tuple(Excuse(rule, _SHADOW) for rule in ("incorrect_transparency", "broken_outline", "no_volume"))
_MANY = (Excuse("excessive_palette", "leather, brass, wood and feathers at once", most=18),)
_BESIDE = among("leather", "feather", "bread", "bow", "hay")
PICTURES = {draw.__name__: Picture(f"{WORN}{draw.__name__}.png", draw, beside=_BESIDE, excused=_MANY if draw is quiver else ())
            for draw in (quiver, satchel, straw_hat, gloves, wings, sky_feather)} | {
    f"slot_{slot}": Picture(f"{SLOTS}slot_{slot}.png", empty(draw), beside=_BESIDE, excused=_FLAT)
    for slot, draw in (("head", straw_hat), ("hands", gloves), ("back", wings))}
