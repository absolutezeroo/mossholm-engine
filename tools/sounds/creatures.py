"""Makes the voices of the animals (ADR 0084, ADR 0097).

    python3 tools/sounds/creatures.py [name ...]

A voice is a buzz whose overtones a mouth lets through or not, as a throat does it. Computed, from no recording: ours,
under the repository's own licence. Needs ffmpeg (libvorbis) and numpy. The packs play other recordings since
2026-12-28: a file written here is only kept with the sound that names it.
"""

import sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np

from build import GAME, RATE, ROOT, faded, passed, write

DICE = np.random.default_rng(97)


def along(points, count):
    """The curve through `points`, (part of the way, value) each, over `count` samples, without a corner."""
    at, value = zip(*points)
    # Smoothed on few points, then drawn on all: the same curve, hundreds of times sooner.
    x = np.interp(np.linspace(0, 1, 480), at, value)
    pad = np.pad(x, (20, 20), "edge")
    smooth = np.convolve(pad, np.hanning(21) / np.hanning(21).sum(), "same")[20:-20]
    return np.interp(np.linspace(0, 1, count), np.linspace(0, 1, 480), smooth)


def slow(count, hz):
    """Noise that turns about `hz` times a second, about -1 to 1."""
    knots = max(4, int(count / RATE * hz * 2) + 2)
    return np.interp(np.linspace(0, 1, count), np.linspace(0, 1, knots), DICE.uniform(-1, 1, knots))


def voice(seconds, pitch, mouths, rough=0.0, breath=0.05, shakes=(0, 0), tilt=1.1, top=9000):
    """`pitch` and `mouths` along the way: (part, Hz), and (part, [(middle, width, gain), ...]), as many each time."""
    count = int(seconds * RATE)
    t = np.arange(count) / RATE
    rate, deep = shakes
    shake = np.sin(2 * np.pi * rate * t + slow(count, 3)) if rate else np.zeros(count)
    hz = along(pitch, count) * (1 + 0.012 * slow(count, 18) + 0.25 * deep * shake + 0.05 * rough * slow(count, 90))
    phase = np.cumsum(hz) / RATE
    bands = []
    for n in range(len(mouths[0][1])):
        bands.append([along([(at, mouth[n][k]) for at, mouth in mouths], count) for k in range(3)])

    def let_through(f):
        # Skirts wider than a bell's: a mouth is no whistle.
        return sum(gain / (1 + ((f - middle) / width) ** 2) for middle, width, gain in bands)

    x = np.zeros(count)
    for k in range(1, int(top / hz.min()) + 1):
        f = k * hz
        x += np.sin(2 * np.pi * k * phase + k * k * 0.4) * let_through(f) * np.where(f < top, 1, 0) / k**tilt
    x /= np.abs(x).max()
    air = passed(DICE.standard_normal(count)[:, None], low=6000, high=300)[:, 0]
    air /= np.abs(air).max()
    x = x * (1 + rough * slow(count, 70)) + breath * air * (0.5 + 0.5 * np.abs(x))
    return x * (1 + deep * shake)


def shape(x, points):
    return x * along(points, len(x))


def joined(*parts):
    """(seconds, sound) each, laid where they say."""
    x = np.zeros(max(int(at * RATE) + len(one) for at, one in parts))
    for at, one in parts:
        start = int(at * RATE)
        x[start:start + len(one)] += one
    return x


def tap(hz, low, seconds, hard):
    """Something hard on something hollow."""
    t = np.arange(int(seconds * RATE)) / RATE
    pitch = low + (hz - low) * np.exp(-t / 0.012)
    body = np.sin(2 * np.pi * np.cumsum(pitch) / RATE) * np.exp(-t / (seconds / 5))
    snap = DICE.standard_normal(len(t)) * np.exp(-t / 0.003) * hard
    return (body + snap) * np.minimum(1, t / 0.001)


OPEN = [(620, 160, 1.0), (1050, 200, 0.6), (2400, 420, 0.16)]
SHUT = [(230, 90, 0.9), (800, 200, 0.12), (2100, 420, 0.03)]


def moo(turn):
    up = 1 + 0.07 * (turn - 1)
    x = voice(1.5 + 0.25 * turn, [(0, 92 * up), (0.25, 128 * up), (0.7, 122 * up), (1, 84 * up)],
              [(0, SHUT), (0.22, SHUT), (0.45, OPEN), (0.8, OPEN), (1, SHUT)], rough=0.25, breath=0.07)
    return shape(x, [(0, 0), (0.12, 0.5), (0.4, 1), (0.8, 0.8), (1, 0)])


def bleat(turn):
    up = [1, 1.18, 0.86][turn]
    mouth = [(780, 200, 1.0), (1650, 260, 0.7), (2700, 420, 0.3)]
    x = voice(0.75 + 0.14 * turn, [(0, 270 * up), (0.2, 330 * up), (1, 285 * up)],
              [(0, SHUT), (0.15, mouth), (1, mouth)], rough=0.35, breath=0.09, shakes=(9 + turn, 0.3), tilt=0.9)
    return shape(x, [(0, 0), (0.12, 1), (0.6, 0.8), (1, 0)])


def grunt(turn):
    nose = [(330, 130, 1.0), (900, 260, 0.5), (1900, 500, 0.25)]
    one = lambda s, hz: shape(voice(s, [(0, hz * 0.85), (0.4, hz), (1, hz * 0.7)], [(0, nose), (1, nose)], rough=0.95, breath=0.3, tilt=0.8),
                              [(0, 0), (0.2, 1), (0.6, 0.7), (1, 0)])
    parts = [(0, one(0.2, 88 + 6 * turn))]
    if turn % 2:
        parts.append((0.26, 0.8 * one(0.16, 96 + 5 * turn)))
    if turn == 3:
        parts.append((0.48, 0.7 * one(0.24, 84)))
    return joined(*parts)


def squeal(turn):
    mouth = [(1300, 300, 1.0), (2600, 500, 0.7), (4200, 700, 0.3)]
    x = voice(0.6 + 0.2 * turn, [(0, 620), (0.2, 1050 + 90 * turn), (0.7, 980), (1, 560)], [(0, mouth), (1, mouth)],
              rough=0.6, breath=0.12, shakes=(23, 0.12), tilt=0.7)
    return shape(x, [(0, 0), (0.1, 1), (0.75, 0.9), (1, 0)])


CLUCK = [(900, 230, 1.0), (1700, 320, 0.6), (3100, 600, 0.2)]


def peep(seconds, start, end, loud=1.0):
    x = voice(seconds, [(0, start), (0.35, end), (1, start * 0.8)], [(0, CLUCK), (1, CLUCK)], rough=0.5, breath=0.12, tilt=0.8)
    return loud * shape(x, [(0, 0), (0.15, 1), (0.5, 0.6), (1, 0)])


def cluck(turn):
    at, parts = 0.0, []
    for k in range(1 + turn):
        parts.append((at, peep(0.07 + 0.015 * DICE.random(), 340 + 25 * turn, 470 + 40 * DICE.random(), 1 - 0.12 * k)))
        at += 0.17 + 0.09 * DICE.random()
    return joined(*parts)


def cackle(turn):
    parts = [(0.15 * k, peep(0.08, 420, 560, 0.75)) for k in range(3 + turn)]
    parts.append((0.15 * (3 + turn), peep(0.42, 480, 900 + 60 * turn)))
    return joined(*parts)


def cockcrow(turn):
    """Two short notes, a high one, then the long one that falls."""
    x = [(0, peep(0.16, 430, 620, 0.7)), (0.2, peep(0.13, 560, 700, 0.8)), (0.36, peep(0.24, 640, 900 + 40 * turn, 0.95))]
    long = voice(1.0 + 0.12 * turn, [(0, 760), (0.18, 930 + 30 * turn), (0.6, 820), (1, 470)], [(0, CLUCK), (1, CLUCK)], rough=0.55, breath=0.1, shakes=(9, 0.05),
                 tilt=0.8)
    x.append((0.62, shape(long, [(0, 0), (0.06, 1), (0.65, 0.8), (1, 0)])))
    return joined(*x)


def howl(turn):
    round_ = [(480, 170, 1.0), (950, 240, 0.35), (2300, 400, 0.05)]
    up = [1, 1.15, 0.88][turn]
    x = voice(3.0 + 0.45 * turn, [(0, 250 * up), (0.14, 410 * up), (0.3, 470 * up), (0.62, 450 * up), (0.8, 400 * up), (1, 270 * up)],
              [(0, SHUT), (0.16, round_), (0.85, round_), (1, SHUT)], rough=0.06, breath=0.03, shakes=(5, 0.03), tilt=1.7)
    return shape(x, [(0, 0), (0.12, 0.7), (0.35, 1), (0.7, 0.8), (1, 0)])


def snarl(turn):
    mouth = [(420, 170, 1.0), (1150, 300, 0.6), (2600, 600, 0.3)]
    x = voice(1.1 + 0.3 * turn, [(0, 62), (0.5, 78 + 6 * turn), (1, 58)], [(0, mouth), (1, mouth)], rough=0.95, breath=0.35, tilt=0.7)
    return shape(x, [(0, 0), (0.25, 0.8), (0.6, 1), (1, 0)])


def bark(turn):
    """A deer's: short and hoarse."""
    mouth = [(850, 260, 1.0), (1600, 380, 0.7), (2900, 600, 0.35)]
    up = [1, 1.12, 0.92][turn]
    x = voice(0.34, [(0, 420 * up), (0.2, 560 * up), (1, 310 * up)], [(0, mouth), (1, SHUT)], rough=0.8, breath=0.35, tilt=0.7)
    return shape(x, [(0, 0), (0.08, 1), (0.4, 0.6), (1, 0)])


def bellow(turn):
    """A stag's, in the evening."""
    x = voice(2.1 + 0.4 * turn, [(0, 105), (0.25, 168 + 12 * turn), (0.7, 150), (1, 88)], [(0, SHUT), (0.2, OPEN), (0.8, OPEN), (1, SHUT)],
              rough=0.7, breath=0.18, shakes=(17, 0.08), tilt=0.85)
    return shape(x, [(0, 0), (0.15, 0.9), (0.6, 1), (1, 0)])


def yap(turn):
    """A fox's: thin, two or three in a row, the last one drawn out."""
    mouth = [(1050, 260, 1.0), (2100, 420, 0.6), (3400, 700, 0.25)]
    def one(seconds, up, loud):
        x = voice(seconds, [(0, 520 * up), (0.3, 830 * up), (1, 480 * up)], [(0, mouth), (1, mouth)], rough=0.55, breath=0.22, tilt=0.75)
        return loud * shape(x, [(0, 0), (0.1, 1), (0.5, 0.6), (1, 0)])
    parts = [(0.24 * k, one(0.15, 1 + 0.05 * k, 0.8)) for k in range(1 + turn)]
    return joined(*parts, (0.24 * (1 + turn), one(0.42, 1.12, 1)))


def yowl(turn):
    """A large cat's, at night: it opens, holds and closes."""
    wide = [(760, 200, 1.0), (1500, 280, 0.55), (2700, 500, 0.2)]
    x = voice(1.1 + 0.25 * turn, [(0, 210), (0.3, 390 + 25 * turn), (0.6, 360), (1, 190)], [(0, SHUT), (0.35, wide), (0.65, wide), (1, SHUT)],
              rough=0.5, breath=0.14, shakes=(13, 0.05), tilt=0.95)
    return shape(x, [(0, 0), (0.2, 0.6), (0.45, 1), (0.8, 0.5), (1, 0)])


def neigh(turn):
    """High at first, then down in a long shake."""
    mouth = [(980, 260, 1.0), (1900, 380, 0.65), (3000, 600, 0.3)]
    x = voice(1.5 + 0.2 * turn, [(0, 480), (0.1, 880 + 50 * turn), (0.35, 760), (0.75, 460), (1, 260)], [(0, mouth), (0.7, mouth), (1, OPEN)],
              rough=0.4, breath=0.16, shakes=(11 + turn, 0.28), tilt=0.85)
    return shape(x, [(0, 0), (0.06, 1), (0.5, 0.85), (0.85, 0.4), (1, 0)])


def snort(turn):
    """Air through a large nose, in a flutter."""
    count = int((0.42 + 0.08 * turn) * RATE)
    air = passed(DICE.standard_normal(count)[:, None], low=2600, high=180)[:, 0]
    t = np.arange(count) / RATE
    flutter = 0.55 + 0.45 * np.sin(2 * np.pi * np.cumsum(np.linspace(34, 19, count)) / RATE)
    return shape(air / np.abs(air).max() * np.where(t < 0.1, 1, flutter), [(0, 0), (0.1, 1), (0.5, 0.7), (1, 0)])


def bray(turn):
    """In and out, a squeak then a honk, slower and slower."""
    high, low = [(1150, 300, 1.0), (2300, 500, 0.4)], [(560, 180, 1.0), (1150, 260, 0.8), (2400, 480, 0.3)]
    at, parts = 0.0, []
    for k in range(3 + turn):
        up = shape(voice(0.3, [(0, 560), (1, 700)], [(0, high), (1, high)], rough=0.8, breath=0.5, tilt=0.8), [(0, 0), (0.3, 0.5), (1, 0)])
        out = shape(voice(0.46 + 0.03 * k, [(0, 300), (0.3, 268), (1, 215)], [(0, low), (1, low)], rough=0.85, breath=0.2, tilt=0.65), [(0, 0), (0.1, 1), (0.7, 0.8), (1, 0)])
        parts += [(at, 0.8 * up), (at + 0.27, (1 - 0.1 * k) * out)]
        at += 0.76 + 0.05 * k
    return joined(*parts)


def whistle(turn):
    """Sharp and short, as a small one of the mountains warns the others."""
    def one(loud):
        t = np.linspace(0, 1, int(0.17 * RATE))
        hz = 2500 + 90 * turn + 950 * np.sin(np.pi * np.minimum(1, 1.25 * t))
        phase = 2 * np.pi * np.cumsum(hz) / RATE
        return loud * (np.sin(phase) + 0.18 * np.sin(2 * phase) + 0.03 * DICE.standard_normal(len(t))) * np.sin(np.pi * t) ** 0.6
    return joined(*[(0.33 * k, one(1 - 0.12 * k)) for k in range(1 + turn)])


def squeak(turn):
    """A mouse's: short, high, up then down."""
    def one(seconds, low):
        t = np.linspace(0, 1, int(seconds * RATE))
        phase = 2 * np.pi * np.cumsum(low + 1900 * np.sin(np.pi * t) + 120 * slow(len(t), 60)) / RATE
        return (np.sin(phase) + 0.25 * np.sin(2 * phase)) * np.sin(np.pi * t)
    return joined(*[(0.12 * k, (1 - 0.15 * k) * one(0.07 + 0.02 * DICE.random(), 3100 + 250 * DICE.random())) for k in range(1 + turn)])


def chitter(turn):
    """A raccoon's: a fast rattle in the throat, that rises and falls."""
    mouth = [(900, 260, 1.0), (1900, 420, 0.6), (3200, 600, 0.25)]
    count, parts = 9 + 3 * turn, []
    for k in range(count):
        up = 1 + 0.35 * np.sin(np.pi * k / count)
        x = voice(0.055, [(0, 330 * up), (0.5, 430 * up), (1, 310 * up)], [(0, mouth), (1, mouth)], rough=0.6, breath=0.2, tilt=0.8)
        parts.append((0.072 * k, (0.6 + 0.4 * np.sin(np.pi * k / count)) * shape(x, [(0, 0), (0.25, 1), (1, 0)])))
    return joined(*parts)


def thump(turn):
    """The hind feet of a rabbit on the ground."""
    parts = [(0, tap(170, 72 + 6 * turn, 0.16, 0.12))]
    if turn:
        parts.append((0.19, 0.8 * tap(160, 70, 0.16, 0.1)))
    return joined(*parts)


def claws(turn):
    count = 2 + turn
    return joined(*[(0.055 * k + 0.02 * DICE.random(), (1 - 0.15 * k) * tap(2600 + 500 * DICE.random(), 1700, 0.03, 0.5)) for k in range(count)])


def tick(turn):
    """A small bird that saw something."""
    def one(loud):
        t = np.linspace(0, 1, int(0.035 * RATE))
        hz = 5200 + 260 * turn - 2300 * t
        return loud * np.sin(2 * np.pi * np.cumsum(hz) / RATE) * np.sin(np.pi * t) ** 1.5
    return joined(*[(0.11 * k, one(1 - 0.1 * k)) for k in range(2 + turn)])


def chew(turn):
    """Teeth in something green."""
    def one(seconds, high):
        x = passed(DICE.standard_normal(int(seconds * RATE))[:, None], low=high, high=700)[:, 0]
        return shape(x / np.abs(x).max() * (0.6 + 0.4 * slow(len(x), 45)), [(0, 0), (0.3, 1), (1, 0)])
    return joined((0, one(0.12, 3800)), (0.2 + 0.02 * turn, 0.75 * one(0.15, 2600 + 300 * turn)))


def hoot(turn):
    """An eagle owl's, deep and round; the last ones are those of a white owl, hoarse and closer together."""
    hoarse = turn >= 3
    def one(seconds, hz, loud):
        t = np.linspace(0, 1, int(seconds * RATE))
        phase = 2 * np.pi * np.cumsum(hz * (1 + 0.07 * np.sin(np.pi * t) - 0.05 * t)) / RATE
        air = passed(DICE.standard_normal(len(t))[:, None], low=900, high=200)[:, 0]
        x = np.sin(phase) + 0.22 * np.sin(2 * phase) + 0.07 * np.sin(3 * phase) + (0.5 if hoarse else 0.14) * air / np.abs(air).max()
        return loud * x * np.sin(np.pi * t) ** 0.7
    if hoarse:
        return joined(*[(0.42 * k, one(0.22, 265 + 10 * turn, 0.7 + 0.1 * k)) for k in range(turn - 1)])
    low = 335 - 14 * turn
    return joined((0, one(0.34, low, 1)), *([(0.62, one(0.16, low * 0.97, 0.6)), (0.86, one(0.42, low * 0.94, 0.95))] if turn else []))


def caw(turn):
    """A crow's: from the throat, torn, one to three in a row."""
    mouth = [(1150, 260, 1.0), (1750, 330, 0.8), (3100, 700, 0.4)]
    def one(seconds, up, loud):
        x = voice(seconds, [(0, 430 * up), (0.2, 560 * up), (0.7, 520 * up), (1, 400 * up)], [(0, mouth), (1, mouth)], rough=1.5, breath=0.35, tilt=0.55, shakes=(62, 0.25))
        return loud * shape(x, [(0, 0), (0.08, 1), (0.7, 0.85), (1, 0)])
    return joined(*[(0.42 * k, one(0.27 + 0.03 * DICE.random(), 1 - 0.03 * k + 0.05 * (turn - 1), 1 - 0.1 * k)) for k in range(1 + turn)])


def croak(turn):
    """A heron's as it leaves: one harsh bark."""
    mouth = [(720, 230, 1.0), (1500, 380, 0.7), (2700, 600, 0.3)]
    x = voice(0.36 + 0.08 * turn, [(0, 230), (0.15, 300 - 15 * turn), (1, 190)], [(0, mouth), (1, mouth)], rough=1.7, breath=0.5, tilt=0.5, shakes=(48, 0.35))
    return shape(x, [(0, 0), (0.06, 1), (0.55, 0.8), (1, 0)])


def scream(turn):
    """An eagle's: thin notes that fall, one after the other."""
    def one(seconds, hz, loud):
        t = np.linspace(0, 1, int(seconds * RATE))
        line = hz * (1 + 0.16 * np.sin(np.pi * np.minimum(1, 2.6 * t)) - 0.24 * t) * (1 + 0.012 * slow(len(t), 40))
        phase = 2 * np.pi * np.cumsum(line) / RATE
        air = passed(DICE.standard_normal(len(t))[:, None], low=6500, high=1800)[:, 0]
        x = np.sin(phase) + 0.45 * np.sin(2 * phase) + 0.16 * np.sin(3 * phase) + 0.18 * air / np.abs(air).max()
        return loud * x * along([(0, 0), (0.08, 1), (0.6, 0.7), (1, 0)], len(t))
    notes = [(0, 0.5, 1.0)] if turn == 0 else [(0.24 * k, 0.17, 0.7 + 0.1 * min(k, 3)) for k in range(3 + turn)]
    return joined(*[(at, one(seconds, 2050 - 70 * k + 60 * turn, loud)) for k, (at, seconds, loud) in enumerate(notes)])


def drum(turn):
    """A beak on dry wood, too fast to count: it dies away as it goes."""
    count = 14 + 3 * turn
    parts, at = [], 0.0
    for k in range(count):
        parts.append((at, (0.55 + 0.45 * np.exp(-2.2 * k / count)) * tap(1500 + 90 * turn, 620 + 40 * turn, 0.055, 0.35)))
        at += 0.052 - 0.012 * k / count
    return joined(*parts)


def pik(turn):
    """A woodpecker that saw something: short, sharp."""
    def one(loud):
        t = np.linspace(0, 1, int(0.05 * RATE))
        phase = 2 * np.pi * np.cumsum(2300 + 1500 * np.sin(np.pi * t ** 0.6)) / RATE
        return loud * (np.sin(phase) + 0.3 * np.sin(2 * phase)) * np.sin(np.pi * t) ** 0.8
    return joined(*[(0.34 * k + 0.05 * DICE.random(), one(1 - 0.12 * k)) for k in range(1 + turn)])


def twitter(turn):
    """A bat's, lowered to where it is heard: dry ticks that hurry."""
    def one(loud):
        t = np.linspace(0, 1, int(0.012 * RATE))
        return loud * np.sin(2 * np.pi * np.cumsum(8800 - 4200 * t) / RATE) * np.sin(np.pi * t) ** 1.2
    parts, at, gap = [], 0.0, 0.1
    for k in range(6 + 3 * turn):
        parts.append((at, one(0.6 + 0.4 * DICE.random())))
        at, gap = at + gap, max(0.022, gap * (0.86 if turn else 0.97))
    return joined(*parts)


def buzz(turn):
    """Several bees at once, each at her own note, coming and going."""
    seconds = 1.5
    count = int(seconds * RATE)
    x = np.zeros(count)
    for k in range(4):
        line = (205 + 14 * k + 9 * turn) * (1 + 0.035 * slow(count, 2.5) + 0.01 * slow(count, 30))
        phase = np.cumsum(line) / RATE
        one = sum(np.sin(2 * np.pi * n * phase + n * n) / n ** 0.75 for n in range(1, 15))
        x += one * (0.6 + 0.4 * slow(count, 1.6))
    # In and out over a third of a second: one lies over the end of the last.
    return x * along([(0, 0), (0.22, 1), (0.78, 1), (1, 0)], count)


def flap(turn):
    """Feathers on the air, one beat."""
    count = int((0.16 + 0.02 * turn) * RATE)
    x = passed(DICE.standard_normal(count)[:, None], low=1100 + 200 * turn, high=140)[:, 0]
    return x / np.abs(x).max() * along([(0, 0), (0.3, 1), (0.55, 0.5), (1, 0)], count)


def quack(turn):
    """A duck's: through the nose, the first the loudest, each lower than the one before."""
    mouth = [(1250, 210, 1.0), (2350, 330, 0.75), (3500, 600, 0.35)]
    def one(seconds, up, loud):
        x = voice(seconds, [(0, 330 * up), (0.2, 390 * up), (1, 285 * up)], [(0, mouth), (0.5, [(1050, 210, 1.0), (2100, 330, 0.8), (3300, 600, 0.3)]), (1, mouth)], rough=0.9, breath=0.18, tilt=0.45, shakes=(75, 0.18))
        return loud * shape(x, [(0, 0), (0.07, 1), (0.55, 0.8), (1, 0)])
    return joined(*[(0.27 * k, one(0.2 - 0.012 * k, 1 - 0.045 * k + 0.04 * (turn % 2), 1 - 0.16 * k)) for k in range((1, 3, 5, 2)[turn])])


def arf(turn):
    """A seal's: hollow, from deep in the throat, one to three."""
    mouth = [(420, 130, 1.0), (900, 220, 0.75), (2300, 500, 0.25)]
    def one(seconds, up, loud):
        x = voice(seconds, [(0, 150 * up), (0.25, 235 * up), (1, 135 * up)], [(0, [(300, 120, 1.0), (700, 200, 0.5), (2300, 500, 0.1)]), (0.35, mouth), (1, [(320, 120, 1.0), (760, 200, 0.5), (2200, 500, 0.1)])], rough=1.3, breath=0.3, tilt=0.5, shakes=(38, 0.3))
        return loud * shape(x, [(0, 0), (0.12, 1), (0.6, 0.8), (1, 0)])
    return joined(*[(0.46 * k, one(0.32 + 0.05 * turn, 1 + 0.06 * k - 0.05 * turn, 1 - 0.12 * k)) for k in range(1 + turn)])


def chirp(turn):
    """An otter's: a thin whistle that jumps up, again and again."""
    def one(seconds, hz, loud):
        t = np.linspace(0, 1, int(seconds * RATE))
        line = hz * (1 + 0.42 * np.minimum(1, 3 * t) - 0.2 * t) * (1 + 0.02 * slow(len(t), 25))
        phase = 2 * np.pi * np.cumsum(line) / RATE
        return loud * (np.sin(phase) + 0.3 * np.sin(2 * phase) + 0.1 * np.sin(3 * phase)) * np.sin(np.pi * t) ** 0.6
    return joined(*[(0.21 * k + 0.02 * DICE.random(), one(0.13, 1900 + 120 * turn - 40 * k, 1 - 0.14 * k)) for k in range(1 + turn)])


def slap(turn):
    """A flat tail on the water: a crack, then what it threw up falls back."""
    count = int(0.75 * RATE)
    crack = passed(DICE.standard_normal(count)[:, None], low=2600 - 200 * turn, high=90)[:, 0]
    crack *= np.exp(-np.arange(count) / RATE * 34)
    thud = np.sin(2 * np.pi * np.cumsum(120 * np.exp(-np.arange(count) / RATE * 9) + 45) / RATE) * np.exp(-np.arange(count) / RATE * 20)
    rain = passed(DICE.standard_normal(count)[:, None], low=6500, high=1200)[:, 0] * along([(0, 0), (0.12, 0.6), (0.3, 1), (1, 0)], count) * (0.5 + 0.5 * slow(count, 60))
    return crack / np.abs(crack).max() + 0.8 * thud + 0.16 * rain / np.abs(rain).max()


def chatter(turn):
    """A squirrel that scolds: hard short barks, faster and faster, and a long one to end."""
    mouth = [(1500, 300, 1.0), (3100, 500, 0.7), (5200, 800, 0.3)]
    parts, at = [], 0.0
    for k in range(5 + 2 * turn):
        x = voice(0.05, [(0, 620), (0.3, 900), (1, 480)], [(0, mouth), (1, mouth)], rough=0.7, breath=0.35, tilt=0.6)
        parts.append((at, (0.7 + 0.06 * k) * shape(x, [(0, 0), (0.12, 1), (1, 0)])))
        at += max(0.075, 0.15 - 0.014 * k) + 0.012 * DICE.random()
    x = voice(0.24, [(0, 700), (0.25, 1050), (1, 560)], [(0, mouth), (1, mouth)], rough=0.8, breath=0.4, tilt=0.6)
    return joined(*parts, (at + 0.04, shape(x, [(0, 0), (0.15, 1), (0.6, 0.6), (1, 0)])))


def hiss(turn):
    """A spider's: its legs drawn over its fangs, a dry rasp in two strokes."""
    def one(seconds, loud):
        count = int(seconds * RATE)
        x = passed(DICE.standard_normal(count)[:, None], low=8200, high=2300 + 300 * turn)[:, 0]
        teeth = 0.45 + 0.55 * np.maximum(0, np.sin(2 * np.pi * np.cumsum(along([(0, 70), (0.5, 105), (1, 62)], count)) / RATE)) ** 2
        return loud * shape(x / np.abs(x).max() * teeth, [(0, 0), (0.25, 1), (0.7, 0.7), (1, 0)])
    return joined((0, one(0.28 + 0.05 * turn, 0.8)), (0.34 + 0.05 * turn, one(0.42, 1.0)))


def whoop(turn):
    """A hyena's: low, then up in one sweep, again and again, each a little higher."""
    round_ = [(430, 170, 1.0), (900, 260, 0.45), (2300, 450, 0.08)]
    parts, at = [], 0.0
    for k in range(3 + turn):
        up = [1, 1.1, 0.92][turn] * (1 + 0.06 * k)
        x = voice(0.95, [(0, 165 * up), (0.45, 190 * up), (0.75, 470 * up), (0.9, 520 * up), (1, 400 * up)],
                  [(0, SHUT), (0.4, SHUT), (0.75, round_), (1, round_)], rough=0.16, breath=0.06, shakes=(6, 0.03), tilt=1.3)
        parts.append((at, (0.7 + 0.1 * k) * shape(x, [(0, 0), (0.15, 0.45), (0.5, 0.6), (0.8, 1), (1, 0)])))
        at += 1.1 + 0.25 * DICE.random()
    return joined(*parts)


def giggle(turn):
    """A hyena that is about to run in: short high notes that tumble over each other."""
    mouth = [(760, 220, 1.0), (1500, 320, 0.65), (2900, 600, 0.22)]
    parts, at = [], 0.0
    for k in range(7 + 2 * turn):
        high = 560 + 150 * DICE.random() + (90 if k % 3 == 0 else 0)
        x = voice(0.11 + 0.05 * DICE.random(), [(0, high * 0.8), (0.3, high), (1, high * 0.66)], [(0, mouth), (1, SHUT)], rough=0.45, breath=0.16, tilt=0.95)
        parts.append((at, (0.6 + 0.4 * DICE.random()) * shape(x, [(0, 0), (0.14, 1), (0.55, 0.6), (1, 0)])))
        at += 0.12 + 0.07 * DICE.random()
    return joined(*parts)


def rattle(turn):
    """Hollow quills that knock on each other, faster and faster."""
    parts, at = [], 0.0
    for k in range(16 + 4 * turn):
        x = tap(2100 + 900 * DICE.random(), 1300 + 300 * DICE.random(), 0.045, 0.5)
        parts.append((at, (0.35 + 0.65 * k / 20) * (0.7 + 0.3 * DICE.random()) * x))
        at += max(0.022, 0.07 - 0.003 * k) * (0.7 + 0.6 * DICE.random())
    return joined(*parts)


MADE = {"moo": (moo, 3), "bleat": (bleat, 3), "grunt": (grunt, 4), "squeal": (squeal, 2), "cluck": (cluck, 4), "cackle": (cackle, 2),
        "cockcrow": (cockcrow, 2),
        "howl": (howl, 3), "snarl": (snarl, 2), "bark": (bark, 3), "bellow": (bellow, 2), "thump": (thump, 2), "claws": (claws, 3),
        "tick": (tick, 3), "chew": (chew, 3),
        "yap": (yap, 3), "yowl": (yowl, 2), "neigh": (neigh, 3), "snort": (snort, 3), "bray": (bray, 2), "whistle": (whistle, 3),
        "squeak": (squeak, 3), "chitter": (chitter, 3),
        "hoot": (hoot, 5), "caw": (caw, 3), "croak": (croak, 3), "scream": (scream, 3), "drum": (drum, 3), "pik": (pik, 3),
        "twitter": (twitter, 3), "buzz": (buzz, 3), "flap": (flap, 3),
        "quack": (quack, 4), "arf": (arf, 3), "chirp": (chirp, 3), "slap": (slap, 3), "chatter": (chatter, 3), "hiss": (hiss, 3),
        "whoop": (whoop, 3), "giggle": (giggle, 3), "rattle": (rattle, 3)}


def ready(name):
    global DICE
    make, turns = MADE[name]
    # Its own dice: one voice made again leaves the others as they were.
    DICE = np.random.default_rng([97, *name.encode()])
    told = []
    for turn in range(turns):
        x = faded(make(turn)[:, None], 0.002, 0.02)
        # By a tenth of a second: the ear hears what lasts.
        window = np.ones(max(1, min(len(x) // 2, RATE // 10)))
        loud = np.sqrt((np.convolve((x[::8, 0]) ** 2, window[::8], "same") / len(window[::8])).max())
        x = x * min(0.8 / np.abs(x).max(), 0.22 / loud)
        path = ROOT / GAME / "assets" / "audio" / f"{name}_{turn + 1}.ogg"
        write(path, x)
        spectrum = np.abs(np.fft.rfft(x[:, 0])) ** 2
        middle = (spectrum * np.fft.rfftfreq(len(x), 1 / RATE)).sum() / spectrum.sum()
        told.append(f"{path.name:12} {len(x) / RATE:.2f} s  peak {np.abs(x).max():.2f}  about {middle:.0f} Hz  {path.stat().st_size // 1024} KiB")
    return "\n".join(told)


def main():
    with ProcessPoolExecutor(max_workers=4) as pool:
        print("\n".join(pool.map(ready, sys.argv[1:] or MADE)))


if __name__ == "__main__":
    main()
