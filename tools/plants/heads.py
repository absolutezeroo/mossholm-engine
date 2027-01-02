"""The small things of the plants drawn by hand, pixel by pixel: flower heads, petals, clover leaves, berries, spikes. Each is rows of figures, a tone each: `0` to `6` in its first
ramp (dark to light), `a` to `g` in its second; a space is empty. `put` lays one on an atlas."""
from soft import hex2

# ---- ramps, dark to light: cold in the shade, warm in the light ---------------------------------
WHITE = ('#5f6a88', '#8e97b0', '#bcc1d0', '#dee0e4', '#f5f3ec', '#ffffff')
CREAM = ('#6c6852', '#9c957c', '#c8c0a8', '#e6dfce', '#f8f4e8', '#ffffff')
GOLD = ('#7a3f0a', '#b56c0e', '#e2980f', '#fbc224', '#ffe052', '#fff5ac')
CORNFLOWER = ('#141f5c', '#21389a', '#3559d0', '#5481f0', '#87acff', '#c4d8ff')
VIOLET = ('#24124a', '#44298a', '#6a48c2', '#9471e6', '#c8b0ff', '#f4ecff')
ROSY = ('#4f1436', '#862459', '#bb407f', '#de6ca5', '#f49fc8', '#ffd4e8')
BLUES = ('#1c2068', '#3a3fa4', '#5a63d4', '#8490f2', '#b0bcff', '#e0e6ff')
DISC = ('#7a6a2a', '#a8953c', '#c9b450', '#dfce74', '#f2e8b0')
THISTLE = ('#3a1648', '#68287c', '#9844b2', '#c273da', '#e3a4f2', '#f9daff')
BUD = ('#24401f', '#3c6a2e', '#67964a', '#9abf6a')
RUST = ('#3a2618', '#5e4028', '#80593a', '#a67e50', '#cfaa72', '#f4e9c6')
CRIMSON = ('#4a0810', '#861420', '#bd2428', '#e3423a', '#f9775c', '#ffc0a0')
POPPY = ('#26080e', '#5e0f18', '#971a1d', '#c62a20', '#e5432b', '#f76a48', '#ff9d78')
FLAME = ('#6a1a0a', '#a8340c', '#dc5a10', '#f68a1c', '#ffb840', '#ffe28a')
SEA = ('#22305e', '#3a4f8e', '#5a76ba', '#82a2dc', '#b0caf4', '#e2f0ff')
DOWN = ('#6a5638', '#9a8c74', '#b4b9c4', '#d4d8de', '#eef0f0', '#ffffff')
LIP = ('#5a1848', '#96246c', '#c84496', '#f6eaf4', '#ffffff', '#e898cc')

# ---- heads seen from above ------------------------------------------------------------------------
DAISY = (
    "    54    ",
    " 54 53 43 ",
    " 45253143 ",
    "  2cddc1  ",
    "544dedc443",
    "433ddcb332",
    "  1cbbb1  ",
    " 43143132 ",
    " 33 43 32 ",
    "    32    ")
CORNFLOWER_OVER = (
    "  4 4 4 ",
    " 443343 ",
    "4 322234",
    "432bc23 ",
    " 32ab234",
    "4321123 ",
    " 332 332",
    "  3 32  ")
CORNFLOWER_UNDER = (
    "  5  4  ",
    " 44 4343",
    "  43223 ",
    "5432cb33",
    " 332ab23",
    "4 322 3 ",
    " 4332 32",
    "   3 2  ")
DANDELION = (
    "  4 54  ",
    " 443444 ",
    "44544344",
    "43453434",
    " 3454343",
    "43334333",
    " 343332 ",
    "  3 32  ")
DANDELION_HEART = (
    " 454 ",
    "45354",
    "54543",
    "43433",
    " 323 ")
SEED_CLOCK = (
    "   4 5   ",
    " 4 454 4 ",
    "  53435  ",
    "454213443",
    "  53013 4",
    "454322343",
    "  4 343  ",
    " 3 4 3 3 ",
    "    3    ")
BUTTERCUP = (
    "  454  ",
    " 44544 ",
    "4534443",
    "543b334",
    "4324233",
    " 44133 ",
    " 43 32 ")
YARROW = (
    "   54d   ",
    " 54d3254 ",
    " d3254d3 ",
    "3254d3254",
    "54d3254d3",
    "d3254d325",
    " 54d3254 ",
    " d3254d3 ",
    "   4d3   ")
ANEMONE = (
    "   454   ",
    "44 454 43",
    "454343443",
    " 34dcd32 ",
    "  2cac2  ",
    " 33dcb32 ",
    "454232343",
    "44 343 32",
    "   332   ")
STRAWBERRY_FLOWER = (
    "  454  ",
    "4 444 4",
    "453d344",
    "44dcd43",
    " 3cbc2 ",
    "4431343",
    "433 332")
SORREL_FLOWER = (
    "  45  ",
    " 4442 ",
    "45d434",
    " 4c343",
    "443332",
    " 3 32 ")
AVENS = (
    "   444   ",
    " 4524254 ",
    " 5443443 ",
    "424ded343",
    "454ece443",
    "4 4dcb3 3",
    " 4334333 ",
    " 3414133 ",
    "   333   ")
EDELWEISS = (
    "     5     ",
    " 54  54  4 ",
    " 454 43 43 ",
    "  344d3433 ",
    "   2dcd2   ",
    "5544cecb443",
    "   2dbc2   ",
    "  334c3322 ",
    " 443 43 33 ",
    " 43  43  3 ",
    "     3     ")
MARIGOLD = (
    "  4 54 4 ",
    " 4544443 ",
    "454434344",
    " 443d3343",
    "44 dcd 34",
    "3443c3433",
    " 43433333",
    " 3343432 ",
    "  3 32 3 ")
CACTUS_FLOWER = (
    "  455  ",
    " 44344 ",
    "453c354",
    "44cdc43",
    "343b343",
    " 33233 ",
    "  332  ")
CROWN = (
    "  44  ",
    " 4543 ",
    "44dd43",
    "43dc32",
    " 3332 ",
    "  32  ")
HEATHER = (
    "  4       ",
    " 453   4  ",
    " 342  453 ",
    " 453  342 ",
    " 231  453 ",
    "  3 4 231 ",
    "   453 3  ",
    "   342    ",
    "   453    ",
    "   231    ")
SAXIFRAGE = (
    " 4 ",
    "4b3",
    " 3 ")
# ---- heads seen from the side -----------------------------------------------------------------------
CLOVER_HEAD = (
    "  4 4  ",
    " 45344 ",
    "4354433",
    "3424342",
    "4232321",
    " 31212 ",
    "  cba  ")
THISTLE_HEAD = (
    " 4 5 4 ",
    "4545453",
    "3434343",
    " 32323 ",
    " 2b1b1 ",
    "bdcbcba",
    "acbcbba",
    " abaab ")
PLANTAIN_SPIKE = (
    " 3 ",
    "243",
    "132",
    "252",
    "535",
    "121",
    " 1 ")
VIOLET_FLOWER = (
    "43 32",
    "33132",
    "35d53",
    "23532",
    " 343 ")
STRAWBERRY = (
    "bcb",
    "343",
    "3d2",
    " 2 ")
PRICKLY_FRUIT = (
    "242",
    "354",
    "232")
LAVENDER_SPIKE = (
    " 3 ",
    "243",
    "342",
    " 1 ",
    "354",
    "432",
    " 1 ",
    "354",
    "342",
    " 1 ")
POMPOM = (
    "  454  ",
    " 45454 ",
    "4534343",
    "4343432",
    "3432321",
    " 23212 ",
    "  cba  ")
SEA_HOLLY_HEAD = (
    "  4 4  ",
    " 45354 ",
    "4535343",
    "3454332",
    "4343231",
    " 32321 ",
    "4 3 2 3",
    "343 232",
    " 3   1 ")
PARADISE_CREST = (
    "      4    ",
    "  4  45    ",
    "  54 43  4 ",
    "3 344 3 44 ",
    "44 3434433 ",
    " 4323322   ",
    "  222dd eed",
    "  acbaddd  ",
    "   bcba    ",
    "    ba     ")
ORCHID = (
    "  4444  ",
    " 443443 ",
    "44344344",
    "43522534",
    " 352253 ",
    "  4124  ",
    "  3213  ",
    "   11   ")
# ---- leaves small enough to be drawn -----------------------------------------------------------------
CLOVER_LEAF = (
    "  44 43  ",
    " 4544443 ",
    " 3465633 ",
    "  34543  ",
    " 44131443",
    "454423543",
    "436431562",
    "344 2 433",
    " 33   32 ")
SORREL_LEAF = (
    "  55 54  ",
    " 4451443 ",
    " 4451433 ",
    "  34143  ",
    " 44131443",
    "454423543",
    "441331142",
    "144 2 431",
    " 33   32 ")
STRAWBERRY_LEAF = (
    "    4 4    ",
    "   45543   ",
    "  4354534  ",
    "   45253   ",
    "  4355333  ",
    "4 4315133 4",
    "54542324543",
    "44354145332",
    "5435 3 3523",
    " 443   332 ",
    "  4     2  ")
TWIG_LEAF = (
    "   55",
    " 4553",
    "4432 ",
    "21   ")
# ---- single petals and bells -------------------------------------------------------------------------
# Paper that was folded in the bud: pale at its rim, creased, black where it holds.
POPPY_PETAL = (
    "  545  ",
    " 54445 ",
    "5434345",
    "4343434",
    "3433233",
    " 21012 ",
    "  000  ")
LILY_BELL = (" 2 ", "354", "443", "4 3")
BLUEBELL = (" 1 ", "243", "342", "453", "5 4")
ALOE_BELL = ("2 ", "42", "53", "43", "4 ")
YUCCA_BELL = (" 2 ", "353", "453", "443", " 3 ")
FIREWEED_FLOWER = (" 4 ", "453", " 2 ")
HELICONIA_BRACT = (
    "   4",
    " 344",
    "334e",
    "23d ",
    "12  ")


def put(a, x0, y0, rows, ramp, other=(), box=None, mirror=False):
    """Lays a figure with its high left corner at (`x0`, `y0`), a figure a tone of `ramp`, a letter a tone of `other`."""
    for y, row in enumerate(rows):
        for x, k in enumerate(row[::-1] if mirror else row):
            if k != " ":
                color = ramp[int(k)] if k.isdigit() else other[ord(k) - ord("a")]
                a.put(x0 + x, y0 + y, (hex2(color) if isinstance(color, str) else color[:3]) + (255,), box)


def turned(rows):
    """The same head with its petals the other way: lines for columns, so that the light stays from the high left."""
    return tuple("".join(row[x] for row in rows) for x in range(len(rows[0])))
