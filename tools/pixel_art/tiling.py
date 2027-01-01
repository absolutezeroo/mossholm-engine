"""Blocks side by side: the mosaic, the seam between two, and what the eye would count."""
from PIL import Image

from palette import rgba, to_oklch


def mosaic(image, times=8):
    out = Image.new("RGBA", (image.width * times, image.height * times))
    for y in range(times):
        for x in range(times):
            out.paste(image, (x * image.width, y * image.height))
    return out


def lightness(image):
    known = {}

    def of(pixel):
        if pixel not in known:
            known[pixel] = to_oklch("#%02x%02x%02x" % pixel[:3])[0]
        return known[pixel]
    rows = [[image.getpixel((x, y)) for x in range(image.width)] for y in range(image.height)]
    seen = [of(pixel) for row in rows for pixel in row if len(pixel) < 4 or pixel[3]]
    # A hole has no tone of its own: it is neither a dark stain nor a pale one.
    hole = sum(seen) / max(len(seen), 1)
    return [[of(pixel) if len(pixel) < 4 or pixel[3] else hole for pixel in row] for row in rows]


def seam(image):
    """How much the edge shows, against the line inside that shows most: 1 or less is a seam no one finds. Joints of
    planks or bricks are lines too, so a joint on the edge is no fault."""
    rows, n, m = lightness(image), image.width, image.height
    upright = [sum(abs(row[x] - row[(x + 1) % n]) for row in rows) / m for x in range(n)]
    level = [sum(abs(rows[y][x] - rows[(y + 1) % m][x]) for x in range(n)) / n for y in range(m)]
    return max(steps[-1] / max(max(steps[:-1]), 1e-4) for steps in (upright, level))


def standing_out(image, patch=8):
    """How far the patch that differs most is from the whole: a stain one counts from block to block."""
    rows = lightness(image)
    whole = sum(map(sum, rows)) / (image.width * image.height)
    return max(abs(sum(rows[(y + j) % image.height][(x + i) % image.width] for j in range(patch) for i in range(patch))
                   / patch ** 2 - whole)
               for y in range(0, image.height, 4) for x in range(0, image.width, 4))


class Tile:
    """A block's face as numbers of tones, 0 the darkest. What runs off one side comes back on the other."""

    def __init__(self, tones, fill=0, side=32):
        self.tones, self.side = tones, side
        self.cells = [[fill] * side for _ in range(side)]

    def get(self, x, y):
        return self.cells[y % self.side][x % self.side]

    def put(self, x, y, tone):
        self.cells[y % self.side][x % self.side] = max(0, min(len(self.tones) - 1, tone))

    def near(self, x, y, cx, cy):
        """How far the pixel is from a place, the short way round."""
        half = self.side / 2
        return (x + 0.5 - cx + half) % self.side - half, (y + 0.5 - cy + half) % self.side - half

    def image(self):
        out = Image.new("RGBA", (self.side, self.side))
        for y in range(self.side):
            for x in range(self.side):
                out.putpixel((x, y), rgba(self.tones[self.cells[y][x]]))
        return out
