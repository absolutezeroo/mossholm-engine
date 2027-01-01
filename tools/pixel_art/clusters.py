"""Clusters: pixels of one colour that touch. They are what the eye sees, so they are what is measured."""


def opaque(image, x, y):
    return 0 <= x < image.width and 0 <= y < image.height and image.getpixel((x, y))[3] > 0


def clusters(image, wrap=False):
    """Every cluster, as a list of its pixels (corners touch). `wrap`: the picture goes on past its edges."""
    w, h = image.size
    seen, found = set(), []
    for start in ((x, y) for y in range(h) for x in range(w)):
        if start in seen or not opaque(image, *start):
            continue
        tone, todo, group = image.getpixel(start), [start], []
        seen.add(start)
        while todo:
            x, y = todo.pop()
            group.append((x, y))
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    near = ((x + dx) % w, (y + dy) % h) if wrap else (x + dx, y + dy)
                    if near not in seen and opaque(image, *near) and image.getpixel(near) == tone:
                        seen.add(near)
                        todo.append(near)
        found.append(group)
    return found


def lone_pixels(image, wrap=False):
    """Pixels no neighbour shares the colour of: a glint when there are a few, dirt when there are many."""
    return [group[0] for group in clusters(image, wrap) if len(group) == 1]


def doubled_corners(image):
    """Corners that thicken a line one pixel wide: what makes a slanted string look like stairs."""
    found = []
    for y in range(image.height):
        for x in range(image.width):
            if not opaque(image, x, y):
                continue
            beside = [d for d in (-1, 1) if opaque(image, x + d, y)]
            above = [d for d in (-1, 1) if opaque(image, x, y + d)]
            if len(beside) == len(above) == 1:
                dx, dy = beside[0], above[0]
                # Nothing inside the bend nor behind it: the line would still hold without this pixel.
                if not opaque(image, x + dx, y + dy) and not opaque(image, x - dx, y - dy):
                    found.append((x, y))
    return found
