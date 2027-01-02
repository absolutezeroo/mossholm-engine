"""Loopback host for Mossholm Atlas. All terrain comes from the Rust worker."""
import argparse
import functools
import json
from pathlib import Path
import re
import struct
import subprocess
import threading
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
ASSETS = {"/": ("index.html", "text/html"), "/atlas.css": ("atlas.css", "text/css"),
          "/atlas.js": ("atlas.js", "text/javascript"), "/cut.js": ("cut.js", "text/javascript"),
          "/cost.js": ("cost.js", "text/javascript")}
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
FORMAT = "atlas2"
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
# What may be asked, and how many numbers each takes after the seed.
KINDS = {"tile": 3, "spot": 2, "mouths": 2, "cut": 4, "cost": 2}


def parse(path):
    _, api, kind, seed, *numbers = path.split("/")
    if api != "map" or not re.fullmatch("[0-9]{1,20}", seed) or int(seed) >= 2**64:
        raise ValueError
    if len(numbers) != KINDS.get(kind) or not all(re.fullmatch("-?[0-9]{1,8}", n) for n in numbers):
        raise ValueError
    numbers = [int(n) for n in numbers]
    if max(map(abs, numbers)) > LIMIT:
        raise ValueError
    if kind == "cut" and numbers[3] not in (0, 1):
        raise ValueError
    if kind == "tile":
        x, z, step = numbers
        if not 1 <= step <= 1024 or step & (step - 1) or x % (SIDE * step) or z % (SIDE * step):
            raise ValueError
    return kind, int(seed), *numbers


def is_whole(kind, size):
    if kind == "mouths":
        return size <= MOST_MOUTHS * MOUTH.size and size % MOUTH.size == 0
    if kind == "cut":
        return CUT_CELLS < size <= MOST_CUT
    return size == {"tile": TILE_BYTES, "spot": SPOT_BYTES, "cost": COST.size}[kind]


class Engine:
    def __init__(self, process, packs):
        self.process = process
        self.lock = threading.Lock()
        line = process.stdout.readline(65536).decode().rstrip("\r\n").split("\t")
        if line == [""]:
            raise RuntimeError("Nothing from the Atlas worker. See its error above.")
        if line[0] != FORMAT or len(line) != 7:
            raise RuntimeError("This Atlas worker is of another version. Build it again.")
        version, sea, low, high = map(int, line[1:5])
        biomes, provinces = ([name for name in names.split(",") if name] for names in line[5:])
        self.meta = json.dumps(dict(version=version, sea=sea, low=low, high=high, biomes=biomes,
                                    provinces=provinces, packs=packs)).encode()

    @functools.lru_cache(maxsize=768)
    def fetch(self, *request):
        return self.ask(*request)

    def ask(self, kind, *numbers):
        with self.lock:
            self.process.stdin.write(" ".join(map(str, (kind, *numbers))).encode() + b"\n")
            self.process.stdin.flush()
            stream = self.process.stdout
            size, = struct.unpack("<I", stream.read(4))
            if not is_whole(kind, size):
                raise RuntimeError("Atlas worker protocol mismatch")
            data = stream.read(size)
            if len(data) != size:
                raise EOFError
            return data


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}":
            return self.send_error(403)
        if self.headers.get("Sec-Fetch-Site") not in (None, "same-origin", "none"):
            return self.send_error(403)
        path = urlsplit(self.path).path
        engine = self.server.engine
        try:
            if path in ASSETS:
                name, mime = ASSETS[path]
                data = (HERE / name).read_bytes()
            elif path == "/meta":
                mime, data = "application/json", engine.meta
            elif path.startswith("/map/"):
                request = parse(path)
                # A cost is measured anew each time it is asked.
                answer = engine.ask if request[0] == "cost" else engine.fetch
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


def build():
    result = subprocess.run(
        ["cargo", "build", "--release", "--locked", "-p", "game_worldgen",
         "--example", "atlas", "--message-format=json-render-diagnostics"],
        cwd=ROOT, stdout=subprocess.PIPE, check=True)
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if item.get("target", {}).get("name") == "atlas" and item.get("executable"):
            return item["executable"]
    raise RuntimeError("Cargo did not report the atlas executable")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--with", dest="packs", action="append", default=[])
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--no-browser", action="store_true")
    parser.add_argument("--binary", type=Path, help="Reuse a previously built atlas example")
    args = parser.parse_args()
    missing = [str(file) for file, _ in pack_assets(GUI, FONT).values() if not file.is_file()]
    if missing:
        parser.error("Missing Mossholm pack files. Check the repository root and branch.\n"
                     + "\n".join(missing))
    binary = args.binary.resolve() if args.binary else build()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as server:
        with subprocess.Popen([binary, *args.packs], cwd=ROOT, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as worker:
            try:
                server.engine = Engine(worker, args.packs)
                url = f"http://127.0.0.1:{server.server_port}/"
                print(url, "  Ctrl+C to stop", flush=True)
                if not args.no_browser:
                    webbrowser.open(url)
                server.serve_forever()
            except KeyboardInterrupt:
                pass
            finally:
                worker.terminate()


if __name__ == "__main__":
    main()
