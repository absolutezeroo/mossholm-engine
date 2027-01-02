"""What a script that makes sounds needs (ADR 0084): filters, fades, and the file written as Ogg Vorbis.

Needs ffmpeg (libvorbis) and numpy.
"""

import pathlib
import subprocess

import numpy as np

RATE = 44100
ROOT = pathlib.Path(__file__).resolve().parents[2] / "content"
GAME = "mossholm_survival"


def passed(x, low=None, high=None):
    """Without what is above `low` or under `high`, softly, a whole recording at once."""
    if low is None and high is None:
        return x
    pad = min(len(x), RATE // 2)
    n = len(x) + 2 * pad
    freq = np.fft.rfftfreq(n, 1 / RATE)
    gain = np.ones_like(freq)
    if low:
        gain /= np.sqrt(1 + (freq / low) ** 4)
    if high:
        gain *= 1 / np.sqrt(1 + (high / np.maximum(freq, 1e-3)) ** 4)
    padded = np.concatenate([x[:pad][::-1], x, x[-pad:][::-1]])
    return np.fft.irfft(np.fft.rfft(padded, axis=0) * gain[:, None], n, axis=0)[pad : pad + len(x)]


def faded(x, start, end):
    x = x.copy()
    n, m = min(len(x), int(start * RATE)), min(len(x), int(end * RATE))
    if n:
        x[:n] *= np.sin(np.linspace(0, np.pi / 2, n))[:, None] ** 2
    if m:
        x[-m:] *= np.cos(np.linspace(0, np.pi / 2, m))[:, None] ** 2
    return x


def write(path, x):
    path.parent.mkdir(parents=True, exist_ok=True)
    channels = x.shape[1]
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ac", str(channels), "-ar", str(RATE), "-i", "-",
         "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact",
         "-c:a", "libvorbis", "-q:a", "2", str(path)],
        input=x.astype(np.float32).tobytes(), check=True,
    )
