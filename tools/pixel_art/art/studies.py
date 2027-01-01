"""Studies: one face of each material, kept to be looked at and started from. They go in no pack."""
import crystal
import organic
import stone
from picture import Picture

COBBLES = [(5, 3.5, 4.9, 3.9, 15), (15, 5, 5.6, 4.5, -20), (25.5, 3, 4.6, 4.0, 10), (1, 12.5, 4.6, 3.7, -30), (10,
    13.5, 4.6, 4.3, 25), (20.5, 14.5, 5.2, 4.0, -10), (28.5, 12, 3.4, 4.6, 20), (5.5, 22, 5.3, 4.1, -15), (15.5,
    23.5, 4.8, 4.3, 30), (26, 21.5, 5.3, 4.2, -25), (1, 30, 3.6, 3.4, 0), (10.5, 31, 4.4, 3.2, -10), (20.5,
    30.5, 4.4, 3.3, 15), (31, 27.5, 2.6, 2.6, 0)]
POINTS = [(6, 6, 11, 9, 10, 11, 0), (22, 4, 10, 11, 9, 10, 0), (14, 15, 10, 12, 11, 9, 0), (30, 16, 11, 9, 10, 11,
    0), (6, 24, 10, 10, 9, 10, 0), (22, 26, 11, 10, 11, 9, 0), (3, 12, 5, 6, 8, 5, 1), (13, 8, 7, 5, 6, 7, 1),
    (25, 11, 6, 7, 8, 5, 1), (19, 20, 7, 5, 7, 6, 1), (31, 25, 6, 6, 7, 6, 1), (10, 29, 7, 6, 8, 5, 1), (8, 3,
    4, 3, 5, 3, 2), (18, 2, 3, 4, 4, 3, 1), (29, 7, 4, 3, 5, 4, 2), (7, 17, 4, 4, 6, 3, 2), (22, 15, 3, 3, 4, 3,
    1), (26, 20, 3, 4, 5, 3, 2), (15, 24, 4, 3, 5, 4, 2), (2, 28, 3, 3, 4, 3, 1), (25, 30, 4, 4, 5, 3, 2)]


def strata():
    return stone.strata(("#62666b", "#6f7378", "#7c8085", "#8a8e92"), seed=5).image()


def cobbles():
    return stone.cobbles(("#565452", "#64625f", "#74716d", "#85827d", "#98958f", "#adaaa3"), COBBLES).image()


def crystals():
    return crystal.bed(("#2f6072", "#37707f", "#40818e", "#4c949d", "#63adaf", "#93d0c8", "#d2f5e8"), POINTS).image()


def moss():
    return organic.clumps(("#45521f", "#465c29", "#566626", "#53702f", "#6a7a2e", "#7c912f"), seed=3).image()


PLATES = [(4, 4, 0), (15, 2, 1), (26, 6, 0), (10, 13, 1), (21, 14, 0), (1, 20, 1), (13, 25, 0), (25, 24, 1)]
OPEN = [(2, 7)]
MINOR = [((17, 0), ((1, 1), (0, 1), (1, 1), (1, 0))), ((5, 12), ((1, 0), (1, 1), (1, 0), (1, 1), (1, 0))), ((28, 23), ((-1, 1), (0, 1), (-1, 1), (-1, 0))),
         ((12, 27), ((1, 0), (1, -1), (1, 0))), ((30, 15), ((1, 0), (1, 1), (1, 0)))]
PITS = [(20, 12, ("oo.", "..o")), (24, 15, ("oo",)), (19, 16, ("o",)), (2, 22, ("oo",)), (6, 3, ("oo",)), (3, 6, ("o",)), (9, 22, ("oo",))]


def volcanic_rock():
    """Known by its broad plates, dark and a little warm, that broke apart as they cooled, and by the holes that gas left in some."""
    return stone.plates(("#1d1a1c", "#2b2729", "#373234", "#433e3f", "#4f494a", "#5c5655", "#6b6462"), PLATES, OPEN, MINOR, PITS, flows=58, seed=11).image()


PICTURES = {f"study_{draw.__name__}": Picture(None, draw, kind="block") for draw in (strata, cobbles, crystals, moss, volcanic_rock)}
