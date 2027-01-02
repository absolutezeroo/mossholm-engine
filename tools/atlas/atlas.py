"""Loopback host for Mossholm Atlas. All terrain comes from the Rust worker."""
import argparse
import functools
import json
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import threading
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
ASSETS = {"/": ("index.html", "text/html"), "/atlas.css": ("atlas.css", "text/css"),
          **{f"/{name}.js": (f"{name}.js", "text/javascript")
             for name in ("atlas", "cut", "regions", "sheds", "change", "finds", "lives")}}
# Only expose the named menu assets. Never turn a URL into a filesystem path.
GUI = ROOT / "content/mossholm_survival/assets/textures/gui"
FONT = ROOT / "crates/game_client/assets/fonts/FiraMono-Medium.ttf"
ART = ("mh_lake", "mh_shell", "mh_page", "mh_logo", "mh_solo", "mh_options",
       "mh_play", "mh_flourish", "lm_pause")
BUTTONS = tuple(f"mh_{kind}{state}" for kind in ("action", "soft")
                for state in ("", "_hover", "_pressed", "_disabled"))


def pack_assets(gui, font):
    assets = {f"/gui/{name}.png": (gui / f"{name}.png", "image/png")
              for name in ART + BUTTONS}
    assets["/gui/FiraMono-Medium.ttf"] = (font, "font/ttf")
    return assets


ASSETS.update(pack_assets(GUI, FONT))
# The first word of a worker that speaks as this host does. Another one is to be built again.
FORMAT = "atlas4"
LIMIT = 16_000_000
SIDE = 64
TILE_BYTES = (SIDE + 2) ** 2 * 13
SPOT_BYTES = 12
# Its x and z, its open columns, and whether the edge of the scan cuts it.
MOUTH = struct.Struct("<iiIB")
# Of 5 x 5 chunks, where no two mouths touch by a side.
MOST_MOUTHS = (5 * 32) ** 2 // 2
# Microseconds, then what was counted.
COST = struct.Struct("<6I")
CUT_CELLS = 32 * 32 * 2
MOST_CUT = 1 << 20
# A piece of watercourse: its two ends, and its width.
REACH = struct.Struct("<4if")
MOST_SHEDS = 1 << 27
# Lines of text: a few for each thing looked for, and one for each biome seen nowhere.
MOST_FINDS = 1 << 20
# What is known of the places, and how many biomes; then these, a byte each, and the places.
LIVES = struct.Struct("<BH")
PLACE = struct.Struct("<ii")
# One for each piece of 64 x 64 blocks.
MOST_PLACES = 1024 ** 2
# What may be asked, and how many numbers each takes after the seed.
KINDS = {"tile": 3, "spot": 2, "mouths": 2, "cut": 4, "region": 2, "sheds": 0,
         "finds": 0, "lives": 1}


def parse(path):
    """Which land, then what is asked of its worker."""
    _, api, land, kind, seed, *numbers = path.split("/")
    if api != "map" or land not in ("0", "1"):
        raise ValueError
    if not re.fullmatch("[0-9]{1,20}", seed) or int(seed) >= 2**64:
        raise ValueError
    if len(numbers) != KINDS.get(kind) or not all(re.fullmatch("-?[0-9]{1,8}", n) for n in numbers):
        raise ValueError
    numbers = [int(n) for n in numbers]
    if any(abs(n) > LIMIT for n in numbers):
        raise ValueError
    if kind == "cut" and numbers[3] not in (0, 1):
        raise ValueError
    if kind == "lives" and numbers[0] < 0:
        raise ValueError
    if kind == "tile":
        x, z, step = numbers
        if not 1 <= step <= 1024 or step & (step - 1) or x % (SIDE * step) or z % (SIDE * step):
            raise ValueError
    return int(land), (kind, int(seed), *numbers)


def living(told):
    """Of a file of creatures, its name, how many a region is meant for, the blocks a side that has, and how
    many come to one place at least."""
    name, *numbers = told.split("|")
    most, region, least = map(int, numbers)
    return dict(name=name, most=most, region=region, least=least)


class Engine:
    def __init__(self, process, packs, name=""):
        self.process = process
        self.lock = threading.Lock()
        line = process.stdout.readline(1 << 20).decode().rstrip("\r\n").split("\t")
        if line == [""]:
            raise RuntimeError("Nothing from the Atlas worker. See its error above.")
        if line[0] != FORMAT or len(line) != 9:
            raise RuntimeError("This Atlas worker is of another version. Build it again.")
        version, sea, low, high = map(int, line[1:5])
        biomes, provinces, ores, creatures = (
            [name for name in names.split(",") if name] for names in line[5:])
        self.region_bytes = COST.size + len(ores) * (high - low) // 32 * 4
        self.meta = dict(version=version, sea=sea, low=low, high=high, biomes=biomes,
                         provinces=provinces, ores=ores, creatures=[living(told) for told in creatures],
                         packs=packs, name=name)

    @functools.lru_cache(maxsize=768)
    def fetch(self, *request):
        return self.ask(*request)

    def is_whole(self, kind, size):
        if kind == "mouths":
            return size <= MOST_MOUTHS * MOUTH.size and size % MOUTH.size == 0
        if kind == "cut":
            return CUT_CELLS < size <= MOST_CUT
        if kind == "sheds":
            return 8 <= size <= MOST_SHEDS and size % 4 == 0
        if kind == "finds":
            return size <= MOST_FINDS
        if kind == "lives":
            return LIVES.size <= size <= LIVES.size + 256 + MOST_PLACES * PLACE.size
        return size == {"tile": TILE_BYTES, "spot": SPOT_BYTES, "region": self.region_bytes}[kind]

    def ask(self, kind, *numbers):
        with self.lock:
            self.process.stdin.write(" ".join(map(str, (kind, *numbers))).encode() + b"\n")
            self.process.stdin.flush()
            stream = self.process.stdout
            size, = struct.unpack("<I", stream.read(4))
            if not self.is_whole(kind, size):
                raise RuntimeError("Atlas worker protocol mismatch")
            data = stream.read(size)
            if len(data) != size:
                raise EOFError
            if kind == "lives" and (size - LIVES.size - LIVES.unpack_from(data)[1]) % PLACE.size:
                raise RuntimeError("Atlas worker protocol mismatch")
            return data

    def has(self, kind, *numbers):
        """Whether the worker can answer: what it has no answer to stops it."""
        return kind != "lives" or numbers[1] < len(self.meta["creatures"])


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}":
            return self.send_error(403)
        if self.headers.get("Sec-Fetch-Site") not in (None, "same-origin", "none"):
            return self.send_error(403)
        path = urlsplit(self.path).path
        engines = self.server.engines
        try:
            if path in ASSETS:
                name, mime = ASSETS[path]
                data = (HERE / name).read_bytes()
            elif path == "/meta":
                mime, data = "application/json", json.dumps([of.meta for of in engines]).encode()
            elif path.startswith("/map/"):
                land, request = parse(path)
                if land >= len(engines) or not engines[land].has(*request):
                    return self.send_error(404)
                # A region is measured anew each time it is asked.
                answer = engines[land].ask if request[0] == "region" else engines[land].fetch
                mime, data = "application/octet-stream", answer(*request)
            else:
                return self.send_error(404)
        except ValueError:
            return self.send_error(400)
        except (OSError, EOFError, struct.error, RuntimeError):
            return self.send_error(503, "Restart the atlas host")
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "private, max-age=300" if path.startswith("/gui/")
                         else "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Content-Security-Policy",
                         "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'")
        self.end_headers()
        try:
            self.wfile.write(data)
        except ConnectionError:
            pass


def build(root):
    """The Atlas worker of a checkout of the repository."""
    # Checkouts may share the folder of what is built: without this, Cargo takes another one's for its own.
    (root / "crates/game_worldgen/examples/atlas.rs").touch()
    result = subprocess.run(
        ["cargo", "build", "--release", "--locked", "-p", "game_worldgen",
         "--example", "atlas", "--message-format=json-render-diagnostics"],
        cwd=root, stdout=subprocess.PIPE, check=True)
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if item.get("target", {}).get("name") == "atlas" and item.get("executable"):
            return Path(item["executable"])
    raise RuntimeError("Cargo did not report the atlas executable")


def workers(args, folder):
    """Of each land, its name, its worker's command and the folder it runs in."""
    lands = []
    if args.against and args.against.is_dir():
        # Built first and put aside: the build of this tree may write over it.
        binary = args.against_binary or shutil.copy2(build(args.against), folder)
        lands = [(args.against.name, [binary, *args.packs], args.against)]
    binary = args.binary or build(ROOT)
    if args.against and not lands:
        other = [args.against_binary or binary, "--worldgen", args.against, *args.packs]
        lands = [(args.against.name, other, ROOT)]
    elif args.against_binary and not lands:
        lands = [(args.against_binary.name, [args.against_binary, *args.packs], ROOT)]
    return [("This land", [binary, *args.packs], ROOT), *lands]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    path = lambda text: Path(text).resolve()
    parser.add_argument("--with", dest="packs", action="append", default=[])
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--no-browser", action="store_true")
    parser.add_argument("--binary", type=path, help="Reuse a previously built atlas example")
    parser.add_argument("--against", type=path,
                        help="Compare with this: another worldgen.ron, or another checkout of the repository")
    parser.add_argument("--against-binary", type=path, help="The other land's worker, already built")
    args = parser.parse_args()
    missing = [str(file) for file, _ in pack_assets(GUI, FONT).values() if not file.is_file()]
    if missing:
        parser.error("Missing Mossholm pack files. Check the repository root and branch.\n"
                     + "\n".join(missing))
    if args.against and not args.against.exists():
        parser.error(f"No such file or folder: {args.against}")
    with tempfile.TemporaryDirectory() as folder, \
            ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as server:
        running = []
        try:
            lands = workers(args, folder)
            for _, command, cwd in lands:
                running.append(subprocess.Popen(command, cwd=cwd, stdin=subprocess.PIPE,
                                                stdout=subprocess.PIPE))
            server.engines = [Engine(worker, args.packs, name)
                              for worker, (name, _, _) in zip(running, lands)]
            url = f"http://127.0.0.1:{server.server_port}/"
            print(url, "  Ctrl+C to stop", flush=True)
            if not args.no_browser:
                webbrowser.open(url)
            server.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            for worker in running:
                worker.terminate()
                worker.wait()


if __name__ == "__main__":
    main()
