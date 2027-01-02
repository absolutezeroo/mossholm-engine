"""Pictures of items: shapes placed by hand in grids of letters. What has a structure or grows is rather drawn by parts (`drawing/`).

A grid is a text of rows; a letter names a tone in a legend, `.` and a space are empty. Grids are laid over one
another to build an item of its parts. Light comes from the upper left: the outline there is tinted and lighter
(the second tone of a ramp), and nearly black at the lower right (the first)."""
from PIL import Image

from palette import rgba

SIDE = 32
EMPTY = (0, 0, 0, 0)


def blank():
    return Image.new("RGBA", (SIDE, SIDE), EMPTY)


def draw(grid, tones, at=(0, 0), onto=None):
    """The grid's letters, each of the colour `tones` gives it, laid `at` a place of a picture."""
    image = onto if onto is not None else blank()
    for y, row in enumerate(grid.strip("\n").split("\n")):
        for x, letter in enumerate(row):
            if letter in ". ":
                continue
            if letter not in tones:
                raise ValueError(f"row {y}, column {x}: no tone is named {letter!r}")
            px, py = x + at[0], y + at[1]
            if not (0 <= px < image.width and 0 <= py < image.height):
                raise ValueError(f"row {y}, column {x} falls out of the picture")
            image.putpixel((px, py), rgba(tones[letter]))
    return image


def line(image, start, runs, across, down, tone):
    """A line one pixel wide made of `runs`, the length of each: it goes `down` within a run, and one pixel `across`
    between two. Runs of one length, or that change by one, are what makes a slope look clean."""
    x, y = start
    for run in runs:
        for _ in range(run):
            image.putpixel((x, y), rgba(tone))
            x, y = x + down[0], y + down[1]
        x, y = x + across[0], y + across[1]
    return image


def rod(image, foot, length, row, broken=None):
    """A round bar at 45 degrees from its foot (lower left): `row` is its five tones across, from the lit edge to the
    dark one. `broken` is (every, at, tone): the steps where its light, the third tone, gives way to another."""
    x0, y0 = foot
    lit, _, _, shade, dark = row
    for i in range(length):
        here = list(row)
        if broken and i % broken[0] == broken[1]:
            here[2] = broken[2]
        if i == 0:
            here = [lit, shade, shade, dark, None]
        if i == length - 1:
            here = [None, lit, shade, dark, None]
        for k, tone in enumerate(here):
            if tone:
                image.putpixel((x0 + i + k, y0 - i), rgba(tone))
    for k in (1, 2):
        image.putpixel((x0 + k, y0 + 1), rgba(dark))
    return image


def bar(image, foot, steps, letters, tones):
    """A bar at 45 degrees from its foot (lower left), one text of `letters` a step, over `steps` steps in turn."""
    for i in range(steps):
        for k, letter in enumerate(letters[i % len(letters)]):
            if letter != ".":
                image.putpixel((foot[0] + i + k, foot[1] - i), rgba(tones[letter]))
    return image


def transposed(image):
    """The same picture with its rows as columns. What is lit from the upper left still is."""
    return image.transpose(Image.Transpose.TRANSPOSE)


def recolour(image, swaps):
    """The same picture of other tones: a tone not named in `swaps` stays."""
    table = {rgba(a): rgba(b) for a, b in swaps.items()}
    out = image.copy()
    for y in range(out.height):
        for x in range(out.width):
            here = out.getpixel((x, y))
            out.putpixel((x, y), table.get(here, here))
    return out
