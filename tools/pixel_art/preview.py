"""The sheet one looks at before a picture enters a pack. Never an interpolation: a pixel stays a square.

Its code is written in the picture alone. Whoever installs must give it, so must have opened the sheet of this very
picture: another pixel, another code."""
import hashlib
import textwrap

from PIL import Image, ImageDraw, ImageFont

from tiling import mosaic

BACK, DARK, PALE, SLOT = (74, 76, 82, 255), (32, 34, 40, 255), (214, 206, 186, 255), (139, 139, 139, 255)
LETTERS = "ACDEFHJKLMNPRTUVWXY34679"


def code(image, sheet_of):
    """Four letters of the picture and of its name."""
    digest = hashlib.sha256(sheet_of.encode() + repr(image.size).encode() + image.convert("RGBA").tobytes()).digest()
    return "".join(LETTERS[b % len(LETTERS)] for b in digest[:4])


def enlarge(image, times):
    return image.resize((image.width * times, image.height * times), Image.Resampling.NEAREST)


def frame(image):
    """The first frame of a strip."""
    return image.crop((0, 0, image.width, image.width)) if image.height > image.width else image


def cube(top, side, size=8):
    """Three faces of a block seen from above, each darker as it turns from the light, `size` screen pixels a pixel."""
    n = top.width
    half, rise = n * size, n * size // 2
    out = Image.new("RGBA", (2 * half, 2 * rise + n * size), (0, 0, 0, 0))

    def face(image, shade, a, b, c, d, e, f):
        red, green, blue, alpha = image.convert("RGBA").split()
        darker = Image.merge("RGBA", [v.point(lambda t: int(t * shade)) for v in (red, green, blue)] + [alpha])
        laid = darker.transform(out.size, Image.Transform.AFFINE, (a, b, c, d, e, f), Image.Resampling.NEAREST)
        out.alpha_composite(laid)

    s = 1 / size
    face(top, 1.0, s / 2, s, -n / 2, -s / 2, s, n / 2)
    face(side, 0.8, s, 0, 0, -s / 2, s, -n / 2)
    face(side, 0.6, s, 0, -n, s / 2, s, -n * 1.5)
    return out


def _font(size):
    return ImageFont.load_default(size=size)


def _slot(image, times):
    out = Image.new("RGBA", (36 * times, 36 * times), SLOT)
    pen = ImageDraw.Draw(out)
    pen.rectangle((0, 0, out.width - 1, times - 1), fill=(55, 55, 55, 255))
    pen.rectangle((0, 0, times - 1, out.height - 1), fill=(55, 55, 55, 255))
    out.alpha_composite(enlarge(image, times), (2 * times, 2 * times))
    return out


def _flat(image, colour):
    out = Image.new("RGBA", image.size, colour)
    out.putalpha(image.getchannel("A").point(lambda a: 255 if a else 0))
    return out


def _grey(image):
    grey = image.convert("RGB").convert("L")
    return Image.merge("RGBA", (grey, grey, grey, image.getchannel("A")))


def sheet(name, image, kind, notes, before=None, neighbours=(), top=None):
    """One picture of 1560 x 860: the texture at 512, then what its kind is judged by."""
    out = Image.new("RGBA", (1560, 860), BACK)
    pen = ImageDraw.Draw(out)

    def put(what, at, title, ground=None):
        pen.text((at[0], at[1] - 18), title, fill="white", font=_font(14))
        if ground:
            pen.rectangle((*at, at[0] + what.width - 1, at[1] + what.height - 1), fill=ground)
        out.alpha_composite(what, at)

    one = frame(image.convert("RGBA"))
    pen.text((16, 10), f"{name} ({kind})", fill="white", font=_font(20))
    pen.text((560, 4), f"code {code(image, name)}", fill=(255, 220, 90), font=_font(28))
    put(enlarge(one, 512 // one.width), (16, 64), "512, no interpolation", (120, 120, 126, 255))
    if kind == "block":
        put(mosaic(one), (548, 64), "8 x 8: what does one count?")
        put(enlarge(mosaic(one, 4), 3), (824, 64), "4 x 4, three times larger")
        put(cube(frame(top) if top else one, one, 6), (1100, 470), "on a block")
        put(mosaic(_grey(one), 8), (548, 350), "without colour")
        if before:
            put(mosaic(frame(before), 8), (272, 600), "before")
    else:
        put(enlarge(one, 8), (548, 64), "on dark", DARK)
        put(enlarge(one, 8), (820, 64), "on pale", PALE)
        put(enlarge(_flat(one, (255, 255, 255, 255)), 8), (1092, 64), "silhouette: is it known?", DARK)
        put(enlarge(_grey(one), 5), (1364, 64), "without colour", DARK)
        x = 548
        for k, (label, near) in enumerate([(name, one), *neighbours]):
            put(_slot(frame(near), 3), (x + (k % 8) * 120, 370 + (k // 8) * 140), label[:15])
        for k, (_, near) in enumerate([(name, one), *neighbours]):
            out.alpha_composite(_slot(frame(near), 1), (x + k * 44, 540))
        pen.text((x, 522), "in a slot, as small as the game shows it", fill="white", font=_font(14))
        if before:
            put(enlarge(frame(before), 8), (1280, 592), "before", (120, 120, 126, 255))
    y = 600
    pen.text((16, y), "measured:", fill="white", font=_font(16))
    for text in notes or ["no fault measured (this says clean, not beautiful)"]:
        for part in textwrap.wrap(text, 78 if kind == "item" else 36):
            y += 20
            pen.text((16, y), part, fill=(255, 150, 120) if notes else (150, 230, 150), font=_font(14))
    return out.convert("RGB")
