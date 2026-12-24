"""Paints the textures of the preview screen (`assets/textures/gui/`): our own, no third-party
pixels.

A bevelled panel and button to nine-slice (their borders are the `slice` of the look), and an
arrow drawn twice, empty and full, that a gauge reveals. Run from the repository root:
`python tools/screen_textures/build.py`.
"""

from pathlib import Path

from PIL import Image

OUT = Path("content/mossholm_survival/assets/textures/gui")

LINE = (24, 24, 30, 255)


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


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    textures = {
        "panel": bevelled(16, (198, 198, 204, 255), (240, 240, 244, 255), (112, 112, 124, 255), 3),
        "button": bevelled(12, (74, 112, 160, 255), (124, 162, 208, 255), (44, 72, 110, 255), 2),
        "button_hover": bevelled(12, (92, 136, 188, 255), (150, 188, 230, 255), (54, 86, 128, 255), 2),
        "button_pressed": bevelled(12, (56, 88, 130, 255), (40, 66, 100, 255), (96, 130, 174, 255), 2),
        "button_disabled": bevelled(12, (96, 98, 106, 255), (132, 134, 142, 255), (66, 68, 76, 255), 2),
        "arrow_empty": arrow((120, 120, 132, 255)),
        "arrow": arrow((64, 170, 92, 255)),
    }
    for name, image in textures.items():
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
