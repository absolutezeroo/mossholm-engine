"""Makes the sounds of a body (ADR 0084, ADR 0086): out of breath, its heart, its empty stomach.

    python3 tools/sounds/body.py

Computed from noise and sines, from no recording: ours, under the repository's own licence. Needs ffmpeg
(libvorbis) and numpy. The packs play other recordings since 2026-12-28: a file
written here is only kept with the sound that names it.
"""

import numpy as np

from build import GAME, RATE, ROOT, faded, loudness, write

DICE = np.random.default_rng(86)


def noise(seconds, bands):
    """Noise through `bands`: (middle, width, gain) each, in Hz."""
    count = int(seconds * RATE)
    spectrum = np.fft.rfft(DICE.standard_normal(count))
    at = np.fft.rfftfreq(count, 1 / RATE)
    shape = sum(gain * np.exp(-(((at - middle) / width) ** 2)) for middle, width, gain in bands)
    x = np.fft.irfft(spectrum * shape, count)
    return x / np.abs(x).max()


def swell(count, top, sharp=1.6):
    """From nothing to 1 at the part `top` of the way, and back."""
    t = np.linspace(0, 1, count)
    return np.where(t < top, t / top, (1 - t) / (1 - top)) ** sharp


def breath(turn):
    """A gulp of air in, then out, lower and longer."""
    shift = 1 + 0.06 * (turn - 1)
    into = noise(0.26, [(1900 * shift, 500, 1.0), (3400 * shift, 700, 0.5)])
    out = noise(0.4, [(650 * shift, 230, 1.0), (1500 * shift, 380, 0.55), (2700 * shift, 600, 0.2)])
    into, out = into * swell(len(into), 0.6) * 0.55, out * swell(len(out), 0.25)
    return np.concatenate([into, np.zeros(int(0.07 * RATE)), out])


def beat(turn):
    """The two knocks of a heart."""
    def knock(high, low, seconds):
        t = np.arange(int(seconds * RATE)) / RATE
        pitch = low + (high - low) * np.exp(-t / 0.03)
        return np.sin(2 * np.pi * np.cumsum(pitch) / RATE) * np.exp(-t / 0.055) * np.minimum(1, t / 0.004)

    x = np.zeros(int(0.62 * RATE))
    for at, one in ((0.0, knock(110, 58 + turn, 0.3)), (0.27, 0.65 * knock(130, 72 + turn, 0.3))):
        start = int(at * RATE)
        x[start:start + len(one)] += one
    return x


def growl(turn):
    """Bubbles that rise and fall in something hollow."""
    count = int(1.5 * RATE)
    t = np.arange(count) / RATE
    steps = np.interp(t, np.linspace(0, 1.5, 9), DICE.uniform(0, 1, 9))
    pitch = 75 + 55 * steps + 12 * np.sin(2 * np.pi * (2.2 + 0.4 * turn) * t)
    pulses = np.sin(2 * np.pi * np.cumsum(pitch) / RATE)
    gurgle = 0.55 + 0.45 * np.sign(np.sin(2 * np.pi * np.cumsum(9 + 14 * steps) / RATE))
    smooth = np.convolve(gurgle, np.hanning(900) / np.hanning(900).sum(), "same")
    hollow = noise(1.5, [(170, 60, 1.0), (320, 90, 0.4)])
    return (0.7 * pulses + 0.6 * hollow) * smooth * swell(count, 0.4, 0.8)


def main():
    for name, make, turns in (("breath", breath, 3), ("heart", beat, 2), ("belly", growl, 3)):
        for turn in range(turns):
            x = make(turn)[:, None]
            x = faded(x, 0.003, 0.03)
            loud = np.sqrt(loudness(x, 0.1).max())
            x = x * min(0.8 / np.abs(x).max(), 0.22 / loud)
            path = ROOT / GAME / "assets" / "audio" / f"{name}_{turn + 1}.ogg"
            write(path, x)
            print(f"{path.name:12} {len(x) / RATE:.2f} s  peak {np.abs(x).max():.2f}  {path.stat().st_size // 1024} KiB")


if __name__ == "__main__":
    main()
