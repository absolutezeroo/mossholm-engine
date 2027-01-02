"""The sheet one looks at before a picture enters a pack. Never an interpolation: a pixel stays a square.

Its code is written in the picture alone. Whoever installs must give it, so must have opened the sheet of this very
picture: another pixel, another code."""
import hashlib
import textwrap

from PIL import Image, ImageDraw, ImageFont

BACK, DARK, PALE, SLOT = (74, 76, 82, 255), (32, 34, 40, 255), (214, 206, 186, 255), (139, 139, 139, 255)
LETTERS = "ACDEFHJKLMNPRTUVWXY34679"


def code(image, sheet_of, shown=""):
    """Four letters of the picture, of its name, and of how it is `shown`: another light, another tint, another sheet."""
    digest = hashlib.sha256((sheet_of + shown).encode() + repr(image.size).encode() + image.convert("RGBA").tobytes()).digest()
    return "".join(LETTERS[b % len(LETTERS)] for b in digest[:4])


def enlarge(image, times):
    return image.resize((image.width * times, image.height * times), Image.Resampling.NEAREST)


def frame(image):
    """The first frame of a strip."""
    return image.crop((0, 0, image.width, image.width)) if image.height > image.width else image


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


def sheet(name, image, kind, notes, before=None, neighbours=(), shown=""):
    """The sheet of an item, 1560 x 860: the texture at 512, then what it is judged by. Blocks have theirs: `block_sheet.py`."""
    out = Image.new("RGBA", (1560, 860), BACK)
    pen = ImageDraw.Draw(out)

    def put(what, at, title, ground=None):
        pen.text((at[0], at[1] - 18), title, fill="white", font=_font(14))
        if ground:
            pen.rectangle((*at, at[0] + what.width - 1, at[1] + what.height - 1), fill=ground)
        out.alpha_composite(what, at)

    one = frame(image.convert("RGBA"))
    pen.text((16, 10), f"{name} ({kind})", fill="white", font=_font(20))
    pen.text((560, 4), f"code {code(image, name, shown)}", fill=(255, 220, 90), font=_font(28))
    put(enlarge(one, 512 // one.width), (16, 64), "512, no interpolation", (120, 120, 126, 255))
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
        for part in textwrap.wrap(text, 78):
            y += 20
            pen.text((16, y), part, fill=(255, 150, 120) if notes else (150, 230, 150), font=_font(14))
    return out.convert("RGB")


def together(all_, letters):
    """Several items of one family, five a line: what the pack had, ours, its silhouette, without colour, and in a slot.
    `all_`: (name, image, kind, what is measured, before or None, neighbours) each."""
    wide, high = 396, 268
    out = Image.new("RGBA", (16 + 5 * wide, 56 + -(-len(all_) // 5) * high), BACK)
    pen = ImageDraw.Draw(out)
    pen.text((16, 12), f"{len(all_)} items: what the pack had, then ours", fill="white", font=_font(20))
    pen.text((620, 8), f"code {letters}", fill=(255, 214, 92), font=_font(26))
    for k, (name, image, _, told, before, _) in enumerate(all_):
        x, y, image = 16 + k % 5 * wide, 56 + k // 5 * high, frame(image)
        pen.text((x, y), name, fill="white", font=_font(15))
        for at, drawn in ((x, before), (x + 166, image)):
            pen.rectangle((at, y + 22, at + 159, y + 181), fill=(139, 139, 139, 255))
            if drawn is not None:
                out.alpha_composite(enlarge(frame(drawn), 5), (at, y + 22))
        for i, seen in enumerate((_flat(image, (255, 255, 255, 255)), _grey(image))):
            out.alpha_composite(enlarge(seen, 2), (x + i * 70, y + 188))
        out.alpha_composite(_slot(image, 1), (x + 150, y + 200))
        out.alpha_composite(_slot(frame(before), 1) if before is not None else Image.new("RGBA", (1, 1)), (x + 192, y + 200))
        pen.text((x + 236, y + 210), "; ".join(fault.rule for fault in told) or "no fault", fill=(244, 190, 90) if told else (150, 225, 150), font=_font(12))
    return out.convert("RGB")


def compared(name, drawn, mosaic=False):
    """The rounds of a picture side by side, `drawn` a list of (what it is, the picture): large, then as it is seen."""
    out = Image.new("RGBA", (16 + 272 * len(drawn), 610), BACK)
    pen = ImageDraw.Draw(out)
    pen.text((16, 8), f"{name}: what was drawn, one after the other", fill="white", font=_font(18))
    for k, (text, image) in enumerate(drawn):
        x = 16 + 272 * k
        pen.text((x, 40), text, fill="white", font=_font(14))
        pen.rectangle((x, 60, x + 255, 315), fill=(120, 120, 126, 255))
        out.alpha_composite(enlarge(image, max(1, 256 // image.width)), (x, 60))
        if mosaic:
            for i in range(64):
                out.alpha_composite(image, (x + 32 * (i % 8), 332 + 32 * (i // 8)))
        else:
            out.alpha_composite(_slot(image, 3), (x, 332))
    return out.convert("RGB")


def layered(name, steps):
    """What a picture is made of: `steps`, [(the layer, the picture once it is laid, that layer alone)]."""
    out = Image.new("RGBA", (16 + 272 * len(steps), 610), BACK)
    pen = ImageDraw.Draw(out)
    pen.text((16, 8), f"{name}: each layer alone, and the picture once it is laid", fill="white", font=_font(18))
    for k, (layer, laid, alone) in enumerate(steps):
        x = 16 + 272 * k
        pen.text((x, 36), layer, fill="white", font=_font(14))
        for y, image in ((56, alone), (332, laid)):
            pen.rectangle((x, y, x + 255, y + 255), fill=(120, 120, 126, 255))
            out.alpha_composite(enlarge(image, max(1, 256 // image.width)), (x, y))
    return out.convert("RGB")
