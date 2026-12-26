"""Paints the textures of the preview screen (`assets/textures/gui/`): our own, no third-party
pixels.

A bevelled panel and button to nine-slice (their borders are the `slice` of the look), and an
arrow drawn twice, empty and full, that a gauge reveals. Run from the repository root:
`python tools/screen_textures/build.py`.
"""

from pathlib import Path

from PIL import Image

OUT = Path("content/mossholm_survival/assets/textures/gui")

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
        "panel": bevelled(16, (255, 215, 168, 255), (183, 91, 95, 255), (156, 67, 81, 255), 3),
        "button": bevelled(12, (250, 229, 184, 255), (255, 243, 212, 255), (199, 137, 93, 255), 2),
        "button_hover": bevelled(12, (255, 243, 212, 255), (255, 250, 236, 255), (199, 137, 93, 255), 2),
        "button_pressed": bevelled(12, (229, 182, 127, 255), (199, 137, 93, 255), (250, 229, 184, 255), 2),
        "button_disabled": bevelled(12, (217, 195, 160, 255), (229, 212, 182, 255), (176, 152, 120, 255), 2),
        "arrow_empty": arrow((229, 182, 127, 255)),
        "arrow": arrow((183, 91, 95, 255)),
    }
    for name, image in textures.items():
        image.save(OUT / f"{name}.png", optimize=True)


if __name__ == "__main__":
    main()
