"""Makes the recordings of the packs ready (ADR 0084): cut, levelled, faded, looped, written as Ogg Vorbis.

    python3 tools/sounds/build.py <folder of the sources, unpacked> [name ...]

Every source is CC0: `SOURCES` says where each comes from, and the packs' `CREDITS.md` repeats it. A
folder of the sources is named as in `SOURCES`. Needs ffmpeg (libvorbis) and numpy. The files written are
the ones the repository keeps: nothing runs this in a build.
"""

import pathlib
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np

RATE = 44100
ROOT = pathlib.Path(__file__).resolve().parents[2] / "content"
ENGINE, GAME = "mossholm", "mossholm_survival"

SOURCES = {
    "100-cc0-sfx-2": "rubberduck",
    "20-rustles-dry-leaves": "qubodup",
    "30-cc0-sfx-loops": "rubberduck",
    "40-cc0-water-splash-slime-sfx": "rubberduck",
    "80-cc0-rpg-sfx": "rubberduck",
    "amb-rain-loop-1": "Kresiek The Furry",
    "beach-ocean-waves": "jasinski",
    "birdcricketfrog-and-mosquito-sounds": "Aj_",
    "cave-in": "StarNinjas",
    "crickets-ambient-noise-loopable": "Wolfgang_",
    "different-steps-on-wood-stone-leaves-gravel-and-mud": "TinyWorlds",
    "dripping-water-loop": "Independent.nu",
    "fantozzis-footsteps-grasssand-stone": "qubodup",
    "fire-crackling": "AntumDeluge",
    "forest-bird-sounds": "pauliuw",
    "kenney-interface": "Kenney",
    "kenney-rpg": "Kenney",
    "loopable-dungeon-ambience": "JaggedStone",
    "park-ambiences": "Thimras",
    "rain-long-thunder": "WuxiaScrub",
    "skippy-fish-water-sound-collection": "jcpmcdonald",
    "solo-seagull-sound-effects": "Rango Mango",
    "storm-arwen-2022": "Tsorthan Grove",
    "underwater-or-space-engine-rumble": "gmason",
    "water-waves": "transitking",
}

V2, RPG, WET, LOOPS = "100-cc0-sfx-2", "80-cc0-rpg-sfx", "40-cc0-water-splash-slime-sfx", "30-cc0-sfx-loops"
KEN, UI, FAN = "kenney-rpg", "kenney-interface", "fantozzis-footsteps-grasssand-stone"
DRY, STEPS = "20-rustles-dry-leaves", "different-steps-on-wood-stone-leaves-gravel-and-mud"
GULL, ARWEN = "solo-seagull-sound-effects", "storm-arwen-2022"

# What is written: name -> (pack, options, layers). A layer is (source, file, options).
OUT = {}


def one(pack, name, *layers, **options):
    OUT[name] = (pack, options, [layer if len(layer) == 3 else (*layer, {}) for layer in layers])


def each(pack, name, layers, **options):
    """`name_1`, `name_2`...: one recording from each."""
    for i, layer in enumerate(layers, 1):
        one(pack, f"{name}_{i}", *(layer if isinstance(layer, list) else [layer]), **options)


v2 = lambda file, **o: (V2, f"sfx100v2_{file}.ogg", o)
rpg = lambda file, **o: (RPG, f"{file}.ogg", o)
wet = lambda file, **o: (WET, f"{file}.ogg", o)
ken = lambda file, **o: (KEN, f"OGG_{file}.ogg", o)
ui = lambda file, **o: (UI, f"Audio_{file}.ogg", o)
fan = lambda file, **o: (FAN, f"Fantozzi-{file}.flac", o)
dry = lambda n, **o: (DRY, f"rustle{n:02}.flac", o)
FEET = ["L1", "R1", "L2", "R2", "L3", "R3"]

# The engine pack: what any block sounds like, and the menus.
each(ENGINE, "step", [ken(f"footstep{n:02}") for n in (0, 2, 4, 5, 6, 9)], peak=0.6)
each(ENGINE, "knock", [v2("wood_04"), rpg("wood_05"), rpg("wood_02")])
each(ENGINE, "thud", [v2("hit_02"), v2("door_01", low=1500), v2("wood_hit_03", low=2500)])
each(ENGINE, "splash", [wet("splash_02"), wet("splash_05"), wet("splash_04")])
each(ENGINE, "splash_small", [wet("splash_03"), wet("splash_12"), wet("splash_14")])
each(ENGINE, "paddle", [wet("splash_11"), wet("splash_13"), wet("splash_15"), wet("splash_09")])
one(ENGINE, "ui_press", ui("click_002"), peak=0.5)
one(ENGINE, "ui_toggle", ui("toggle_002"), peak=0.5)
one(ENGINE, "ui_slide", ui("tick_001"), peak=0.35)
one(ENGINE, "ui_choose", ui("select_002"), peak=0.35)
one(ENGINE, "ui_open", ui("open_001"), peak=0.4)
one(ENGINE, "ui_close", ui("close_001"), peak=0.4)
one(ENGINE, "ui_refused", ui("error_004"), peak=0.5)

# Materials.
each(GAME, "stone_step", [fan(f"Stone{foot}") for foot in FEET], peak=0.6)
each(GAME, "stone_hit", [rpg("stones_04"), rpg("item_stone_02"), rpg("item_stone_04"), v2("stones_02", cut=(0, 0.22))])
each(GAME, "stone_break", [[rpg("stones_01"), v2("hit_02", gain=0.5)], [rpg("stones_02"), v2("hit_02", gain=0.5)], [rpg("stones_03", cut=(0, 0.75)), v2("hit_02", gain=0.5)]])
each(GAME, "stone_place", [v2("stones_01"), v2("stones_02"), rpg("item_stone_03")])
each(GAME, "wood_step", [v2(f"footstep_wood_0{n}") for n in (1, 2, 3, 4)] + [(STEPS, f"wood0{n}.ogg", {}) for n in (1, 3)], peak=0.6)
each(GAME, "wood_hit", [rpg("wood_01"), rpg("wood_02"), rpg("wood_05"), ken("chop")])
each(GAME, "wood_break", [[v2("wood_01"), v2("wood_hit_01", gain=0.6)], [v2("wood_02"), v2("wood_hit_02", gain=0.6)], [rpg("wood_04"), rpg("wood_03", gain=0.8)]])
each(GAME, "wood_place", [rpg("item_wood_02"), rpg("item_wood_03"), rpg("wood_03")])
each(GAME, "sand_step", [fan(f"Sand{foot}") for foot in FEET], peak=0.5)
each(GAME, "sand_break", [[fan("SandL1"), fan("SandR3", at=0.09, gain=0.7), v2("hit_02", gain=0.25)], [fan("SandR1"), fan("SandL3", at=0.1, gain=0.7), v2("hit_02", gain=0.25)], [fan("SandL2"), fan("SandR2", at=0.08, gain=0.8), v2("hit_02", gain=0.25)]])
each(GAME, "soil_step", [[ken(f"footstep{n:02}"), fan(f"Sand{foot}", gain=0.3, low=3500)] for n, foot in ((0, "L1"), (2, "R1"), (4, "L2"), (5, "R2"), (6, "L3"))], peak=0.5)
each(GAME, "soil_break", [[ken("footstep08"), fan("SandL1", gain=0.7, low=4000)], [ken("footstep01"), fan("SandR1", gain=0.7, low=4000)], [ken("footstep03"), fan("SandR3", gain=0.7, low=4000)]])
each(GAME, "grass_step", [[dry(n, cut=(0, 0.28), low=6000), ken(f"footstep{m:02}", gain=0.3)] for n, m in ((2, 0), (9, 2), (10, 4), (12, 5), (20, 6))], peak=0.4)
each(GAME, "leaves_rustle", [dry(n, cut=(0, 0.45)) for n in (2, 9, 10, 12, 18)], peak=0.45)
each(GAME, "leaves_break", [dry(n, cut=(0, 0.75)) for n in (14, 16, 18, 11)], peak=0.6)
each(GAME, "leaves_stir", [dry(n, low=5000, fade=0.6) for n in (1, 5, 8, 13)], peak=0.35)
each(GAME, "gravel_step", [(STEPS, "gravel.ogg", {"cut": (0, 0.32)}), (STEPS, "gravel.ogg", {"cut": (0.3, 0.62)}), [fan("SandL1", gain=0.8), v2("stones_03", gain=0.5, cut=(0, 0.25))], [fan("SandR1", gain=0.8), v2("stones_01", gain=0.5, cut=(0, 0.25))]], peak=0.5)
each(GAME, "gravel_break", [[rpg("stones_02"), fan("SandL1", gain=0.7)], [rpg("stones_01"), fan("SandR1", gain=0.7)]])
each(GAME, "snow_step", [[fan(f"Sand{foot}", low=2200), fan(f"Sand{other}", low=1500, at=0.05, gain=0.7)] for foot, other in (("L1", "R3"), ("R1", "L3"), ("L2", "R2"), ("R2", "L2"))], peak=0.5)
each(GAME, "glass_tap", [ui("glass_002"), ui("glass_005"), ui("glass_006"), v2("glass_04")], peak=0.5)
each(GAME, "glass_break", [v2("glass_02"), v2("glass_03"), v2("glass_05")])
each(GAME, "crystal_chime", [ui("glass_001"), ui("glass_003"), ui("glass_004")], peak=0.4)
each(GAME, "metal_step", [[fan(f"Stone{foot}"), v2(f"metal_0{n}", gain=0.25)] for foot, n in (("L1", 2), ("R1", 3), ("L2", 6), ("R2", 2))], peak=0.6)
each(GAME, "metal_hit", [v2("metal_02"), v2("metal_03"), v2("metal_06")])
each(GAME, "metal_break", [v2("metal_01"), v2("metal_04"), rpg("metal_03")])
each(GAME, "cloth", [ken("cloth1"), ken("cloth2"), ken("cloth3"), ken("cloth4")], peak=0.5)
each(GAME, "mud_step", [v2("footstep_wet_01"), v2("footstep_wet_02"), v2("footstep_wet_03"), (STEPS, "mud02.ogg", {})], peak=0.5)
each(GAME, "slime", [wet("slime_02"), wet("slime_08"), wet("slime_12"), wet("slime_04"), wet("slime_16")], peak=0.6)
each(GAME, "vine_step", [dry(9, cut=(0, 0.3), low=4000), dry(10, cut=(0, 0.3), low=4000), dry(12, cut=(0, 0.3), low=4000)], peak=0.35)

# What blocks do.
one(GAME, "door_open_1", ken("doorOpen_1"))
one(GAME, "door_open_2", ken("doorOpen_2", cut=(0, 0.9)))
one(GAME, "door_close_1", ken("doorClose_4"))
one(GAME, "door_close_2", ken("doorClose_1"))
each(GAME, "gate_creak", [ken("creak1"), ken("creak2")], peak=0.6)
one(GAME, "gate_shut", ken("creak3", gain=0.5), rpg("wood_03"))
each(GAME, "switch", [v2("switch_01"), v2("switch_02")], peak=0.6)
one(GAME, "latch", ken("metalLatch"), peak=0.5)
one(GAME, "lamp_tick", ui("tick_002"), peak=0.3)
one(GAME, "piston_out", v2("air_03", low=2500, gain=0.8), v2("door_05", at=0.08), v2("hit_02", at=0.06, gain=0.7))
one(GAME, "piston_in", v2("air_03", low=1800, gain=0.7), v2("door_04", at=0.02), v2("hit_02", at=0.0, gain=0.5))
each(GAME, "wood_crack", [[ken("creak1"), v2("wood_01", at=0.3)], [ken("creak2"), v2("wood_02", at=0.45)]])
each(GAME, "tree_crash", [[v2("wood_hit_01"), v2("wood_hit_02", at=0.12), dry(3, gain=0.8), v2("wood_01", at=0.2, gain=0.6)], [v2("wood_hit_02"), v2("wood_hit_01", at=0.17), dry(13, gain=0.8, at=0.05), v2("wood_02", at=0.1, gain=0.6)]])
one(GAME, "rock_crash", ("cave-in", "cave_in_-_starninjas_0.ogg", {}), fade=1.0)

# What goes on.
one(GAME, "water_runs", wet("loop_water_02", high=150), loop=0.6, level=-26)
one(GAME, "water_falls", ("park-ambiences", "park_ambience_river.wav", {"cut": (20, 33), "high": 100}), loop=1.0, level=-22)
one(GAME, "lava_churns", (LOOPS, "water_boiling.ogg", {"low": 500, "speed": 0.6}), loop=0.8, level=-24)
each(GAME, "lava_pop", [wet("bubble_01", speed=0.6, low=1200), wet("bubble_02", speed=0.55, low=1200)], peak=0.6)
one(GAME, "flame", ("fire-crackling", "fire-1_0.ogg", {"high": 250}), loop=0.5, level=-28)
one(GAME, "belt", (LOOPS, "rolling.ogg", {"low": 900}), loop=0.15, level=-26)
one(GAME, "blades", (LOOPS, "noise_01.ogg", {"low": 700}), loop=0.8, level=-26)
each(GAME, "drip", [("dripping-water-loop", "atmosbasement.mp3_.flac", {"loudest": n, "for": 0.9, "high": 400}) for n in range(4)], peak=0.4, fade=0.5)
each(GAME, "bubbles", [wet("bubble_01"), wet("bubble_02"), wet("bubble_03"), ("skippy-fish-water-sound-collection", "bubbles.wav", {})], peak=0.5)

# Places.
one(GAME, "rain", ("amb-rain-loop-1", "amb_rain_loop_1.ogg", {"cut": (8, 34)}), loop=2.0, level=-22, stereo=True)
one(GAME, "rain_on_roof", ("amb-rain-loop-1", "amb_rain_loop_1.ogg", {"cut": (34, 56), "low": 650}), loop=2.0, level=-24, stereo=True)
one(GAME, "wind_soft", (ARWEN, "storm_arwen_2022.flac", {"cut": (2, 30), "low": 900, "high": 60}), loop=3.0, level=-28, stereo=True)
one(GAME, "wind_strong", (ARWEN, "storm_arwen_2022.flac", {"cut": (38, 66), "high": 60}), loop=3.0, level=-22, stereo=True)
one(GAME, "thunder_near", ("rain-long-thunder", "rain-thunder.ogg", {"cut": (21, 37), "high": 30}), fade=5.0, start=0.02)
one(GAME, "thunder_rolls", v2("thunder_01", speed=0.8), fade=1.5)
one(GAME, "thunder_far", ("rain-long-thunder", "rain-thunder.ogg", {"cut": (21.3, 38), "low": 220, "speed": 0.85}), fade=6.0, start=0.4)
one(GAME, "cave_drone", ("loopable-dungeon-ambience", "dungeon_ambient_1_0.ogg", {"cut": (6, 20.5), "low": 300}), loop=3.0, level=-28, stereo=True)
one(GAME, "deep_rumble", ("underwater-or-space-engine-rumble", "deep_rumble.ogg", {"cut": (5, 27)}), loop=2.0, level=-26, stereo=True)
one(GAME, "under_water", ("underwater-or-space-engine-rumble", "underwater_or_space_engine_0.ogg", {"cut": (5, 27), "low": 400}), loop=2.0, level=-24, stereo=True)
one(GAME, "crickets", ("crickets-ambient-noise-loopable", "crickets_1.mp3", {"high": 1500}), loop=0.8, level=-30, stereo=True)
each(GAME, "cricket", [("birdcricketfrog-and-mosquito-sounds", "birdsCrickets_cricket.wav", {"low": 7000})], peak=0.3)
one(GAME, "frog", ("birdcricketfrog-and-mosquito-sounds", "birdsCrickets_frog.wav", {}), peak=0.4)
each(GAME, "bird", [("forest-bird-sounds", f"Forest Birds {n}.wav", {"high": 1200}) for n in range(1, 11)], peak=0.35, fade=0.25)
each(GAME, "gull", [(GULL, f"Seagull_Ambient_{n}.wav", {"high": 500}) for n in (3, 4, 5, 6, 7)] + [(GULL, "Seagull_Big_Ambient_2.wav", {"high": 500})], peak=0.35, fade=0.2)
each(GAME, "wave", [("beach-ocean-waves", f"wave_0{n}_cc0-18363__jasinski__alkaibeach.flac", {"high": 60}) for n in (1, 2, 3, 4)] + [("water-waves", f"wave_0{n}_cc0-11505__transitking__wavesound.flac", {"high": 80}) for n in (2, 3, 4)], peak=0.5, start=0.25, fade=0.7)


def read(folder, source, file, channels):
    path = next((folder / source).rglob(file), None)
    if path is None:
        raise FileNotFoundError(f"{file} of {source}")
    ran = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", str(path), "-f", "f32le", "-ac", str(channels), "-ar", str(RATE), "-"],
        capture_output=True,
    )
    whole = len(ran.stdout) // (4 * channels) * 4 * channels
    if not whole:
        raise ValueError(f"{path}: {ran.stderr.decode()}")
    return np.frombuffer(ran.stdout[:whole], np.float32).reshape(-1, channels).astype(np.float64)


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


def loudness(x, window=0.01):
    k = max(1, int(RATE * window))
    power = (x**2).mean(axis=1)
    return np.convolve(power, np.ones(k) / k, "same")


def layer(folder, spec, channels):
    source, file, o = spec
    x = read(folder, source, file, channels)
    if "loudest" in o:
        # The hits of a long recording, the loudest first.
        loud = loudness(passed(x, high=o.get("high")))
        for _ in range(o["loudest"] + 1):
            at = int(np.argmax(loud))
            loud[max(0, at - RATE) : at + RATE] = 0
        x = x[max(0, at - RATE // 50) : at + int(o["for"] * RATE)]
    if "cut" in o:
        # From where it begins to be heard for a short one, so that a cut never starts in silence.
        start = heard(x)[0] if o["cut"][1] <= 1 else 0
        x = x[start + int(o["cut"][0] * RATE) : start + int(o["cut"][1] * RATE)]
    x = passed(x, o.get("low"), o.get("high"))
    if "speed" in o:
        at = np.arange(0, len(x) - 1, o["speed"])
        x = np.stack([np.interp(at, np.arange(len(x)), x[:, c]) for c in range(x.shape[1])], axis=1)
    return x


def heard(x, share=0.004):
    loud = loudness(x)
    over = np.nonzero(loud > loud.max() * share)[0]
    return max(0, over[0] - RATE // 300), min(len(x), over[-1] + RATE // 100)


def faded(x, start, end):
    x = x.copy()
    n, m = min(len(x), int(start * RATE)), min(len(x), int(end * RATE))
    if n:
        x[:n] *= np.sin(np.linspace(0, np.pi / 2, n))[:, None] ** 2
    if m:
        x[-m:] *= np.cos(np.linspace(0, np.pi / 2, m))[:, None] ** 2
    return x


def looped(x, over):
    """Its end laid over its start, so that it goes round without a seam."""
    n = min(len(x) // 3, int(over * RATE))
    turn = np.linspace(0, np.pi / 2, n)[:, None]
    head = x[:n] * np.sin(turn) + x[-n:] * np.cos(turn)
    return np.concatenate([head, x[n:-n]])


def made(folder, options, layers):
    channels = 2 if options.get("stereo") else 1
    parts = []
    for spec in layers:
        x = layer(folder, spec, channels)
        if "loop" not in options:
            start, end = heard(x)
            x = x[start:end]
        x = x / np.abs(x).max() * spec[2].get("gain", 1.0)
        at = int(spec[2].get("at", 0) * RATE)
        parts.append(np.concatenate([np.zeros((at, channels)), x]))
    long = max(map(len, parts))
    x = sum(np.concatenate([p, np.zeros((long - len(p), channels))]) for p in parts)
    if "loop" in options:
        x = looped(x, options["loop"])
        x *= 10 ** (options["level"] / 20) / np.sqrt((x**2).mean())
        return x * min(1.0, 0.95 / np.abs(x).max())
    x = faded(x, options.get("start", 0.002), min(options.get("fade", 0.04), len(x) / RATE / 2))
    # As loud as the others to the ear: by its loudest tenth of a second, never past its peak.
    loud = np.sqrt(loudness(x, 0.1).max())
    return x * min(options.get("peak", 0.8) / np.abs(x).max(), 0.22 / loud)


def write(path, x):
    path.parent.mkdir(parents=True, exist_ok=True)
    channels = x.shape[1]
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ac", str(channels), "-ar", str(RATE), "-i", "-",
         "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact",
         "-c:a", "libvorbis", "-q:a", "2", str(path)],
        input=x.astype(np.float32).tobytes(), check=True,
    )


def ready(job):
    folder, name = job
    pack, options, layers = OUT[name]
    x = made(folder, options, layers)
    path = ROOT / pack / "assets" / "audio" / f"{name}.ogg"
    write(path, x)
    size = path.stat().st_size
    if size > 1 << 20:
        raise ValueError(f"{name}: past 1 MiB")
    peak, level = np.abs(x).max(), 10 * np.log10((x**2).mean())
    print(f"{name:18} {len(x) / RATE:6.2f} s  peak {peak:.2f}  {level:6.1f} dB  {size // 1024:4} KiB")
    return size


def main():
    folder = pathlib.Path(sys.argv[1])
    wanted = sys.argv[2:] or list(OUT)
    with ProcessPoolExecutor(max_workers=6) as pool:
        total = sum(pool.map(ready, [(folder, name) for name in wanted]))
    print(f"{total // 1024} KiB in all")


if __name__ == "__main__":
    main()
