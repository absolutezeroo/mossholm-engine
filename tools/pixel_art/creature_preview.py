"""The sheets one looks at before the coat of an animal enters a pack: on its model, from several sides, close, and moving.
Its picture laid flat says little: a seam, a comb or a flat flank only show on the body.

As on the sheets of `preview.py`, the code is in the picture alone."""
import hashlib
import textwrap

from PIL import Image, ImageDraw

from preview import BACK, LETTERS, _font, enlarge

WIDE, GAP = 2000, 8


def code(digests):
    """Four letters of all that the sheet shows."""
    digest = hashlib.sha256("".join(digests).encode()).digest()
    return "".join(LETTERS[b % len(LETTERS)] for b in digest[:4])


def rows(images, wide=WIDE):
    """The pictures one beside the other, in as many lines as they need."""
    lines, x = [[]], 0
    for image in images:
        if x + image.width > wide and lines[-1]:
            lines.append([])
            x = 0
        lines[-1].append(image)
        x += image.width + GAP
    tall = sum(max(i.height for i in line) + GAP for line in lines if line)
    out, y = Image.new("RGB", (wide, max(tall, 1)), BACK[:3]), 0
    for line in lines:
        x = 0
        for image in line:
            out.paste(image, (x, y))
            x += image.width + GAP
        y += max((i.height for i in line), default=0) + GAP
    return out


def sheet(shown, notes, letters):
    """`shown`: for each animal its name, its faults, and its pictures, two animals a line when there are several; `letters`: the
    code of the sheet."""
    columns = min(len(shown), 2)
    wide = (WIDE - GAP * (columns - 1)) // columns
    cards = []
    for name, wrong, images in shown:
        lines = [part for text in wrong or ["no fault measured (this says clean, not beautiful)"] for part in textwrap.wrap(text, wide // 8)]
        body = rows(images, wide)
        card = Image.new("RGB", (wide, 28 + 18 * len(lines) + body.height), BACK[:3])
        pen = ImageDraw.Draw(card)
        pen.text((8, 2), name, fill="white", font=_font(18))
        for k, line in enumerate(lines):
            pen.text((8, 25 + 18 * k), line, fill=(255, 150, 120) if wrong else (150, 230, 150), font=_font(13))
        card.paste(body, (0, card.height - body.height))
        cards.append(card)
    body = rows(cards)
    out = Image.new("RGB", (WIDE, 44 + body.height), (32, 34, 40))
    pen = ImageDraw.Draw(out)
    pen.text((8, 6), f"code {letters}", fill=(255, 220, 90), font=_font(28))
    pen.text((220, 14), notes, fill="white", font=_font(14))
    out.paste(body, (0, 44))
    return out


def flat(skin, most=480):
    """The picture as it is unfolded, a texel a square."""
    times = max(1, most // max(skin.size))
    out = Image.new("RGBA", skin.size, (120, 120, 126, 255))
    out.alpha_composite(skin)
    return enlarge(out, times).convert("RGB")
