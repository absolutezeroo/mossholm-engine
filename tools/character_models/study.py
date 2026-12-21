"""Studies Blockbench models to learn how good ones are built and painted.

Usage:
    python -I tools/character_models/study.py <dir-or-.bbmodel>... [--compare <dir>] [--out <dir>]

For every model it measures geometry, texel density, palette and colour ramps, painted
lighting (top vs side vs bottom faces, vertical gradients, edge highlights/outlines), noise,
rig and animations, and writes:
    <out>/models/<name>.json      all metrics of one model
    <out>/sheets/<name>.png       texture (nearest x4) + palette swatch + ramps
    <out>/REPORT.md               corpus distributions (all, top-rated) vs the compared models
The input files are data only: they are parsed, never executed.
"""
import argparse, base64, colorsys, csv, io, json, math, os, statistics, sys
from collections import Counter, defaultdict
from PIL import Image, ImageDraw

DIRS = {"north": (0, 0, -1), "south": (0, 0, 1), "east": (1, 0, 0), "west": (-1, 0, 0), "up": (0, 1, 0), "down": (0, -1, 0)}


# ------------------------------------------------------------------ loading
def load_textures(model, path):
    out = []
    for t in model.get("textures", []):
        img = None
        src = t.get("source") or ""
        try:
            if src.startswith("data:image"):
                img = Image.open(io.BytesIO(base64.b64decode(src.split(",", 1)[1]))).convert("RGBA")
            elif t.get("path") and os.path.isfile(t["path"]):
                img = Image.open(t["path"]).convert("RGBA")
        except Exception:
            img = None
        uw = t.get("uv_width") or model.get("resolution", {}).get("width") or (img.width if img else 16)
        uh = t.get("uv_height") or model.get("resolution", {}).get("height") or (img.height if img else 16)
        out.append({"name": t.get("name", "?"), "img": img, "uv_w": uw, "uv_h": uh})
    return out


def box_uv(el):
    """Face UVs of a box-UV cube, as Blockbench lays them out from uv_offset."""
    f, t = el["from"], el["to"]
    w, h, d = (math.floor(abs(t[i] - f[i]) + 1e-6) for i in range(3))
    u, v = el.get("uv_offset", [0, 0])
    return {
        "east": [u, v + d, u + d, v + d + h], "north": [u + d, v + d, u + d + w, v + d + h],
        "west": [u + d + w, v + d, u + 2 * d + w, v + d + h], "south": [u + 2 * d + w, v + d, u + 2 * d + 2 * w, v + d + h],
        "up": [u + d, v, u + d + w, v + d], "down": [u + d + w, v, u + d + 2 * w, v + d],
    }


def face_size(el, face):
    f, t = el["from"], el["to"]
    s = [abs(t[i] - f[i]) for i in range(3)]
    return {"north": (s[0], s[1]), "south": (s[0], s[1]), "east": (s[2], s[1]), "west": (s[2], s[1]),
            "up": (s[0], s[2]), "down": (s[0], s[2])}[face]


def face_pixels(tex, uv):
    """Texture pixels covered by a face UV rectangle (row-major, top row first)."""
    img = tex["img"]
    if img is None:
        return None
    sx, sy = img.width / tex["uv_w"], img.height / tex["uv_h"]
    x0, x1 = sorted((uv[0] * sx, uv[2] * sx))
    y0, y1 = sorted((uv[1] * sy, uv[3] * sy))
    x0, y0, x1, y1 = int(math.floor(x0)), int(math.floor(y0)), int(math.ceil(x1)), int(math.ceil(y1))
    x0, y0 = max(0, x0), max(0, y0)
    x1, y1 = min(img.width, x1), min(img.height, y1)
    if x1 <= x0 or y1 <= y0:
        return None
    return [[img.getpixel((x, y)) for x in range(x0, x1)] for y in range(y0, y1)]


def mesh_faces(el):
    """(direction, uv rect, (face width, face height), texture index) for each quad/tri of a mesh."""
    vs = el.get("vertices", {})
    for f in el.get("faces", {}).values():
        keys = [k for k in f.get("vertices", []) if k in vs]
        if len(keys) < 3 or f.get("texture") is None:
            continue
        a, b, c = (vs[k] for k in keys[:3])
        u = [b[i] - a[i] for i in range(3)]
        v = [c[i] - a[i] for i in range(3)]
        n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
        axis = max(range(3), key=lambda i: abs(n[i]))
        if n[axis] == 0:
            continue
        sign = 1 if n[axis] > 0 else -1
        d = {(0, 1): "east", (0, -1): "west", (1, 1): "up", (1, -1): "down", (2, 1): "south", (2, -1): "north"}[(axis, sign)]
        uvs = [f.get("uv", {}).get(k) for k in keys]
        if any(x is None for x in uvs):
            continue
        rect = [min(x[0] for x in uvs), min(x[1] for x in uvs), max(x[0] for x in uvs), max(x[1] for x in uvs)]
        other = [i for i in range(3) if i != axis]
        ext = [max(vs[k][i] for k in keys) - min(vs[k][i] for k in keys) for i in other]
        yield d, rect, (ext[0], ext[1]) if axis != 1 else (ext[0], ext[1]), f["texture"]


def lum(c):
    return (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) / 255


def groups_of(model):
    """name -> (origin, parent name, child element uuids, depth) for format 5 (`groups`) and older."""
    origin = {g["uuid"]: g for g in model.get("groups", []) if isinstance(g, dict) and "uuid" in g}
    out = {}

    def walk(node, parent, depth):
        if isinstance(node, str):
            return
        g = origin.get(node.get("uuid"), node)
        name = g.get("name", node.get("name", "?"))
        kids = [c for c in node.get("children", []) if isinstance(c, str)]
        out[name] = {"origin": g.get("origin", [0, 0, 0]), "parent": parent, "elements": kids, "depth": depth,
                     "rotation": g.get("rotation", [0, 0, 0])}
        for c in node.get("children", []):
            walk(c, name, depth + 1)

    for n in model.get("outliner", []):
        walk(n, None, 0)
    return out


# ------------------------------------------------------------------ colour analysis
def hsv(c):
    return colorsys.rgb_to_hsv(c[0] / 255, c[1] / 255, c[2] / 255)


def ramps(colors):
    """Groups opaque colours by hue family and reports each family's value steps and hue shift.
    colors: Counter of RGB -> pixel count."""
    fam = defaultdict(list)
    for c, n in colors.items():
        h, s, v = hsv(c)
        key = "grey" if s < 0.12 else int(((h * 360 + 15) % 360) // 30)  # 12 hue families + greys
        fam[key].append((v, h * 360, s, c, n))
    out = []
    for key, cs in fam.items():
        total = sum(n for *_, n in cs)
        if total < 8 or len(cs) < 2:
            continue
        cs.sort()
        vs = [v for v, *_ in cs]
        steps = [b - a for a, b in zip(vs, vs[1:]) if b - a > 0.02]
        dark, light = cs[0], cs[-1]
        shift = ((light[1] - dark[1] + 180) % 360) - 180 if key != "grey" else 0.0
        out.append({"family": key, "pixels": total, "shades": len(cs),
                    "value_range": [round(vs[0], 3), round(vs[-1], 3)],
                    "median_step": round(statistics.median(steps), 3) if steps else 0,
                    "hue_shift_dark_to_light": round(shift, 1),
                    "sat_dark": round(dark[2], 3), "sat_light": round(light[2], 3),
                    "colors": [("#%02x%02x%02x" % c[:3]) for *_, c, _n in cs][:16]})
    out.sort(key=lambda r: -r["pixels"])
    return out


def noise_ratio(px):
    """Share of pixels whose colour differs from all 4 neighbours: speckle / noise / dither."""
    h, w = len(px), len(px[0])
    if h < 3 or w < 3:
        return None
    odd = tot = 0
    for y in range(1, h - 1):
        for x in range(1, w - 1):
            c = px[y][x]
            if c[3] < 128:
                continue
            tot += 1
            if all(px[y + dy][x + dx][:3] != c[:3] for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))):
                odd += 1
    return odd / tot if tot else None


# ------------------------------------------------------------------ per model
def study(path):
    with open(path, encoding="utf-8") as fh:
        model = json.load(fh)
    texs = load_textures(model, path)
    els = model.get("elements", [])
    cubes = [e for e in els if e.get("type", "cube") == "cube" and "from" in e]
    meshes = [e for e in els if e.get("type") == "mesh"]
    groups = groups_of(model)
    m = {"file": os.path.basename(path), "format": model.get("meta", {}).get("model_format"),
         "resolution": model.get("resolution"), "cubes": len(cubes), "meshes": len(meshes),
         "groups": len(groups), "max_depth": max((g["depth"] for g in groups.values()), default=0),
         "textures": [{"name": t["name"], "size": [t["img"].width, t["img"].height] if t["img"] else None,
                       "uv": [t["uv_w"], t["uv_h"]]} for t in texs]}

    # geometry
    lo, hi = [1e9] * 3, [-1e9] * 3
    dims, rotated, inflates, planes = [], 0, [], 0
    for c in cubes:
        f, t = c["from"], c["to"]
        for i in range(3):
            lo[i], hi[i] = min(lo[i], f[i], t[i]), max(hi[i], f[i], t[i])
        s = sorted(abs(t[i] - f[i]) for i in range(3))
        if s[0] == 0:
            planes += 1
        dims.append(s)
        if any(abs(a) > 1e-6 for a in c.get("rotation", [0, 0, 0])):
            rotated += 1
        if c.get("inflate"):
            inflates.append(c["inflate"])
    if cubes:
        m["bbox"] = [round(hi[i] - lo[i], 2) for i in range(3)]
        nz = [d for s in dims for d in s if d > 0]
        m["min_dim"] = round(min(nz), 3) if nz else None
        m["median_min_dim"] = round(statistics.median(s[1] if s[0] == 0 else s[0] for s in dims), 3)
        m["median_max_dim"] = round(statistics.median(s[2] for s in dims), 3)
        m["rotated_share"] = round(rotated / len(cubes), 3)
        m["planes"] = planes
        m["inflate_share"] = round(len(inflates) / len(cubes), 3)
        m["inflate_values"] = sorted(Counter(round(x, 3) for x in inflates).items())[:8]
        m["box_uv_share"] = round(sum(1 for c in cubes if c.get("box_uv", model.get("meta", {}).get("box_uv"))) / len(cubes), 3)
    m["triangles_est"] = sum(12 if min(abs(c["to"][i] - c["from"][i]) for i in range(3)) > 0 else 4 for c in cubes) \
        + sum(2 * len(e.get("faces", {})) for e in meshes)

    # faces: density, lighting, edges, noise
    density, by_dir, grad, edge, noise = [], defaultdict(list), [], [], []
    colors = Counter()
    def all_faces():
        for c in cubes:
            fuv = c.get("faces", {})
            auto = box_uv(c) if c.get("box_uv", model.get("meta", {}).get("box_uv")) else {}
            for face in DIRS:
                fd = fuv.get(face)
                if fd is None or fd.get("texture") is None:
                    continue
                uv = fd.get("uv") or auto.get(face)
                if uv is not None:
                    yield face, uv, face_size(c, face), fd.get("texture")
        for e in meshes:
            yield from mesh_faces(e)

    for face, uv, (fw, fh), tex_i in all_faces():
            if not isinstance(tex_i, int) or tex_i >= len(texs):
                continue
            tex = texs[tex_i]
            px = face_pixels(tex, uv)
            if tex["img"] is not None and fw > 0:
                d = abs(uv[2] - uv[0]) * tex["img"].width / tex["uv_w"] / fw
                if d > 0:
                    density.append(d)
            if not px:
                continue
            flat = [p for row in px for p in row if p[3] >= 128]
            if not flat:
                continue
            by_dir[face].append(statistics.fmean(lum(p) for p in flat))
            if face not in ("up", "down") and len(px) >= 3:
                third = max(1, len(px) // 3)
                top = [lum(p) for row in px[:third] for p in row if p[3] >= 128]
                bot = [lum(p) for row in px[-third:] for p in row if p[3] >= 128]
                if top and bot:
                    grad.append(statistics.fmean(top) - statistics.fmean(bot))
            if len(px) >= 3 and len(px[0]) >= 3:
                border = [lum(p) for y, row in enumerate(px) for x, p in enumerate(row)
                          if (y in (0, len(px) - 1) or x in (0, len(row) - 1)) and p[3] >= 128]
                inner = [lum(p) for row in px[1:-1] for p in row[1:-1] if p[3] >= 128]
                if border and inner:
                    edge.append(statistics.fmean(border) - statistics.fmean(inner))
                nr = noise_ratio(px)
                if nr is not None:
                    noise.append(nr)
    for t in texs:
        if t["img"] is not None:
            data = t["img"].get_flattened_data() if hasattr(t["img"], "get_flattened_data") else t["img"].getdata()
            colors.update(p[:3] for p in data if p[3] >= 128)
    total = sum(colors.values())
    m["texel_density"] = {"median": round(statistics.median(density), 2), "spread_p10_p90": [
        round(sorted(density)[len(density) // 10], 2), round(sorted(density)[(9 * len(density)) // 10], 2)]} if density else None
    side = [x for f in ("north", "south", "east", "west") for x in by_dir.get(f, [])]
    if side:
        s = statistics.fmean(side)
        m["painted_light"] = {
            "up_minus_side": round(statistics.fmean(by_dir["up"]) - s, 3) if by_dir.get("up") else None,
            "down_minus_side": round(statistics.fmean(by_dir["down"]) - s, 3) if by_dir.get("down") else None,
            "side_top_minus_bottom": round(statistics.fmean(grad), 3) if grad else None,
            "edge_minus_inner": round(statistics.fmean(edge), 3) if edge else None}
    m["noise_ratio"] = round(statistics.fmean(noise), 3) if noise else None
    if total:
        common = colors.most_common()
        acc, n90 = 0, 0
        for _, n in common:
            acc += n
            n90 += 1
            if acc >= 0.9 * total:
                break
        lums = sorted(lum(c) for c, n in colors.items() for _ in range(min(n, 50)))
        sats = [hsv(c)[1] for c in colors]
        m["palette"] = {"unique": len(colors), "colors_for_90pct": n90,
                        "value_p5_p95": [round(lums[len(lums) // 20], 3), round(lums[(19 * len(lums)) // 20], 3)],
                        "median_saturation": round(statistics.median(sats), 3),
                        "pure_black": any(c == (0, 0, 0) for c in colors), "pure_white": any(c == (255, 255, 255) for c in colors)}
        m["ramps"] = ramps(colors)[:8]

    # rig: pivot position relative to the bone's own cubes (0 = min, 1 = max per axis)
    by_uuid = {c.get("uuid"): c for c in cubes}
    piv = []
    for name, g in groups.items():
        cs = [by_uuid[u] for u in g["elements"] if u in by_uuid]
        if not cs:
            continue
        b0 = [min(min(c["from"][i], c["to"][i]) for c in cs) for i in range(3)]
        b1 = [max(max(c["from"][i], c["to"][i]) for c in cs) for i in range(3)]
        rel = [round((g["origin"][i] - b0[i]) / (b1[i] - b0[i]), 2) if b1[i] > b0[i] else None for i in range(3)]
        piv.append({"bone": name, "pivot_rel": rel})
    m["pivots"] = piv[:40]
    m["bone_names"] = list(groups)[:60]

    # animations
    anims = []
    for a in model.get("animations", []):
        interp, kf, amp = Counter(), 0, {}
        loop_ok = True
        for an in a.get("animators", {}).values():
            by_ch = defaultdict(list)
            for k in an.get("keyframes", []):
                kf += 1
                interp[k.get("interpolation", "linear")] += 1
                dp = (k.get("data_points") or [{}])[0]
                try:
                    vals = [float(dp.get(ax, 0) or 0) for ax in "xyz"]
                except (TypeError, ValueError):
                    vals = None  # Molang expression
                by_ch[k.get("channel")].append((float(k.get("time", 0)), vals))
            for ch, ks in by_ch.items():
                ks.sort(key=lambda x: x[0])
                num = [v for _, v in ks if v]
                if ch == "rotation" and num:
                    span = max(max(v[i] for v in num) - min(v[i] for v in num) for i in range(3))
                    amp[an.get("name", "?")] = round(max(amp.get(an.get("name", "?"), 0), span), 1)
                if a.get("loop") == "loop" and len(ks) > 1 and ks[0][1] and ks[-1][1] \
                        and abs(ks[-1][0] - float(a.get("length", 0))) < 1e-3 and ks[0][1] != ks[-1][1]:
                    loop_ok = False
        anims.append({"name": a.get("name"), "length": a.get("length"), "loop": a.get("loop"), "keyframes": kf,
                      "interpolation": dict(interp), "rotation_amplitude_deg": dict(sorted(amp.items(), key=lambda x: -x[1])[:8]),
                      "loop_keys_match": loop_ok})
    m["animations"] = anims
    return m, texs, colors


# ------------------------------------------------------------------ sheet
def sheet(path, texs, colors, rs):
    tiles = []
    for t in texs:
        if t["img"] is None:
            continue
        frame_h = round(t["img"].width * t["uv_h"] / t["uv_w"])  # animated textures are vertical strips
        tiles.append(t["img"].crop((0, 0, t["img"].width, min(t["img"].height, frame_h))))
    if not tiles:
        return
    scale = max(1, min(16, 384 // max(max(t.width, t.height) for t in tiles)))
    tw = sum(t.width * scale + 8 for t in tiles)
    th = max(t.height * scale for t in tiles)
    rows = len(rs)
    W, H = max(tw, 16 * 24), th + 40 + rows * 26 + 20
    out = Image.new("RGB", (W, H), (40, 40, 44))
    x = 0
    for t in tiles:
        bg = Image.new("RGBA", t.size, (40, 40, 44, 255))
        bg.alpha_composite(t)
        out.paste(bg.resize((t.width * scale, t.height * scale), Image.NEAREST), (x, 0))
        x += t.width * scale + 8
    dr = ImageDraw.Draw(out)
    y = th + 10
    for i, (c, _n) in enumerate(colors.most_common(48)):
        dr.rectangle([i % 24 * 16, y + i // 24 * 16, i % 24 * 16 + 15, y + i // 24 * 16 + 15], fill=c)
    y += 40
    for r in rs:
        for i, h in enumerate(r["colors"]):
            dr.rectangle([i * 22, y, i * 22 + 20, y + 20], fill=h)
        dr.text((len(r["colors"]) * 22 + 6, y + 4), f"{r['family']}: {r['shades']} shades, hue {r['hue_shift_dark_to_light']:+}", fill=(230, 230, 230))
        y += 26
    out.save(path)


# ------------------------------------------------------------------ corpus report
def q(vals):
    vals = sorted(v for v in vals if v is not None)
    if not vals:
        return "—"
    p = lambda f: vals[min(len(vals) - 1, int(f * len(vals)))]
    return f"{p(0.5):.3g} [{p(0.25):.3g} – {p(0.75):.3g}]"


METRICS = [
    ("Elements (cubes)", lambda m: m["cubes"]),
    ("Estimated triangles", lambda m: m["triangles_est"]),
    ("Bones (groups)", lambda m: m["groups"]),
    ("Hierarchy depth", lambda m: m["max_depth"]),
    ("Smallest non-zero side (px)", lambda m: m.get("min_dim")),
    ("Rotated cube share", lambda m: m.get("rotated_share")),
    ("Inflated cube share", lambda m: m.get("inflate_share")),
    ("Planes (zero thickness)", lambda m: m.get("planes")),
    ("Texel density (texels/px, median)", lambda m: (m.get("texel_density") or {}).get("median")),
    ("Unique colours", lambda m: (m.get("palette") or {}).get("unique")),
    ("Colours covering 90% of pixels", lambda m: (m.get("palette") or {}).get("colors_for_90pct")),
    ("Median saturation", lambda m: (m.get("palette") or {}).get("median_saturation")),
    ("Value contrast (p95 - p5)", lambda m: (lambda v: v[1] - v[0] if v else None)((m.get("palette") or {}).get("value_p5_p95"))),
    ("Top - sides (luminance)", lambda m: (m.get("painted_light") or {}).get("up_minus_side")),
    ("Bottom - sides (luminance)", lambda m: (m.get("painted_light") or {}).get("down_minus_side")),
    ("Side face: top - bottom (gradient)", lambda m: (m.get("painted_light") or {}).get("side_top_minus_bottom")),
    ("Face edge - interior", lambda m: (m.get("painted_light") or {}).get("edge_minus_inner")),
    ("Noise (isolated pixels)", lambda m: m.get("noise_ratio")),
    ("Shades per hue family", lambda m: statistics.median([r["shades"] for r in m.get("ramps", [])]) if m.get("ramps") else None),
    ("Median value step in a ramp", lambda m: statistics.median([r["median_step"] for r in m.get("ramps", []) if r["median_step"]]) if m.get("ramps") else None),
    ("Hue shift dark -> light (deg)", lambda m: statistics.median([r["hue_shift_dark_to_light"] for r in m.get("ramps", []) if r["family"] != "grey"]) if [r for r in m.get("ramps", []) if r["family"] != "grey"] else None),
    ("Animation clips", lambda m: len(m["animations"])),
]


def report(out, corpus, compare, index):
    rated = [m for m in corpus if index.get(m["file"], {}).get("rating", 0) >= 4.5]
    lines = ["# Blockbench model study", "",
             f"Corpus: {len(corpus)} models; \"well rated\" = rating >= 4.5 ({len(rated)}). Values: median [quartile 1 - quartile 3].", "",
             "| Metric | Corpus | Well rated | Our models |", "|---|---|---|---|"]
    for label, f in METRICS:
        def vals(ms):
            r = []
            for m in ms:
                try:
                    r.append(f(m))
                except Exception:
                    r.append(None)
            return r
        lines.append(f"| {label} | {q(vals(corpus))} | {q(vals(rated))} | {q(vals(compare))} |")
    interp = Counter()
    for m in corpus:
        for a in m["animations"]:
            interp.update(a["interpolation"])
    lines += ["", f"Keyframe interpolations (corpus): {dict(interp.most_common())}", "",
              "Formats: " + str(Counter(m["format"] for m in corpus).most_common()), ""]
    with open(os.path.join(out, "REPORT.md"), "w", encoding="utf-8") as fh:
        fh.write("\n".join(lines))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("inputs", nargs="+")
    ap.add_argument("--compare", default=None)
    ap.add_argument("--index", default=None, help="CSV (slug;uuid;license;bytes;likes;rating;tags) for ratings")
    ap.add_argument("--out", default=os.path.join("target", "study", "out"))
    args = ap.parse_args()
    os.makedirs(os.path.join(args.out, "models"), exist_ok=True)
    os.makedirs(os.path.join(args.out, "sheets"), exist_ok=True)

    def files(p):
        if os.path.isdir(p):
            for root, _, fs in os.walk(p):
                for f in sorted(fs):
                    if f.endswith(".bbmodel"):
                        yield os.path.join(root, f)
        elif p.endswith(".bbmodel"):
            yield p

    index = {}
    if args.index:
        with open(args.index, encoding="utf-8") as fh:
            for row in csv.DictReader(fh, delimiter=";"):
                index[row["slug"].split("/")[-1] + ".bbmodel"] = {"rating": float(row["rating"] or 0), "license": row["license"]}

    def run(paths):
        res = []
        for p in paths:
            try:
                m, texs, colors = study(p)
            except Exception as e:  # a malformed file must not stop the corpus
                print(f"skip {p}: {e}", file=sys.stderr)
                continue
            m.update(index.get(m["file"], {}))
            stem = os.path.splitext(m["file"])[0]
            with open(os.path.join(args.out, "models", stem + ".json"), "w", encoding="utf-8") as fh:
                json.dump(m, fh, indent=1)
            sheet(os.path.join(args.out, "sheets", stem + ".png"), texs, colors, m.get("ramps", [])[:6])
            res.append(m)
        return res

    corpus = run([f for p in args.inputs for f in files(p)])
    compare = run(list(files(args.compare))) if args.compare else []
    report(args.out, corpus, compare, index)
    print(f"{len(corpus)} models studied, {len(compare)} compared -> {os.path.join(args.out, 'REPORT.md')}")


if __name__ == "__main__":
    main()
