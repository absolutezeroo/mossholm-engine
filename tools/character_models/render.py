"""Software preview of Blockbench free-format mesh models: flat-shaded, nearest-sampled textures.

render(models, view) -> PIL image. Used to review prototypes without Blockbench.
Lighting is a plain approximation (soft key light + cool ambient), not the game's toon shader.
"""
import base64, io, json, math
import numpy as np
from PIL import Image


def load(path, prefix=None, center=True):
    m = json.load(open(path, encoding="utf-8"))
    tex = m["textures"][0]
    img = np.asarray(Image.open(io.BytesIO(base64.b64decode(tex["source"].split(",", 1)[1]))).convert("RGBA"))
    sx = img.shape[1] / tex.get("uv_width", m["resolution"]["width"])
    sy = img.shape[0] / tex.get("uv_height", m["resolution"]["height"])
    tris = []
    for e in m["elements"]:
        if e.get("type") != "mesh" or (prefix and not e["name"].startswith(prefix)):
            continue
        o = np.array(e["origin"], float)
        for f in e["faces"].values():
            ks = f["vertices"]
            P = [o + np.array(e["vertices"][k], float) for k in ks]
            UV = [np.array(f["uv"][k], float) * (sx, sy) for k in ks]
            for i in range(1, len(ks) - 1):
                tris.append((P[0], P[i], P[i + 1], UV[0], UV[i], UV[i + 1]))
    P = np.array([[t[0], t[1], t[2]] for t in tris])
    UV = np.array([[t[3], t[4], t[5]] for t in tris])
    if center:
        mn, mx = P.reshape(-1, 3).min(0), P.reshape(-1, 3).max(0)
        P[..., 0] -= (mn[0] + mx[0]) / 2
        P[..., 2] -= (mn[2] + mx[2]) / 2
        P[..., 1] -= mn[1]
    return {"P": P, "UV": UV, "tex": img}


def camera(yaw_deg, pitch_deg, dist, target):
    a, p = math.radians(yaw_deg), math.radians(pitch_deg)
    # yaw 0 = in front of the character (it faces -Z); positive yaw moves toward its right (+X)
    pos = np.array(target) + dist * np.array([math.sin(a) * math.cos(p), math.sin(p), -math.cos(a) * math.cos(p)])
    f = np.array(target) - pos; f /= np.linalg.norm(f)
    r = np.cross(f, [0, 1.0, 0]); r /= np.linalg.norm(r)
    u = np.cross(r, f)
    return pos, f, r, u


def render(model, W, H, yaw=0, pitch=8, dist=110, fov=24, target=(0, 14.5, 0), bg=(58, 61, 66), ss=1,
           light=(-0.45, 0.75, -0.55), deep=False):
    """`model`: `P`, its triangles, `UV` and `tex`; `N`, if there, the way each looks, as its file says, and not as its corners are. `deep`: also how far each pixel is."""
    W2, H2 = W * ss, H * ss
    pos, f, r, u = camera(yaw, pitch, dist, target)
    focal = (H2 / 2) / math.tan(math.radians(fov) / 2)
    color = np.zeros((H2, W2, 3)); color[:] = bg
    depth = np.full((H2, W2), np.inf)
    L = np.array(light, float); L /= np.linalg.norm(L)
    tex = model["tex"]
    th, tw = tex.shape[:2]
    told = model.get("N", [None] * len(model["P"]))
    for P, UV, flat, says in zip(model["P"], model["UV"], model.get("flat", [False] * len(model["P"])), told):
        nrm = np.cross(P[1] - P[0], P[2] - P[0])
        ln = np.linalg.norm(nrm)
        if ln < 1e-9:
            continue
        nrm /= ln
        if np.dot(nrm, pos - P[0]) <= 0:
            continue
        d = P - pos
        z = d @ f
        if (z <= 0.1).any():
            continue
        sx = W2 / 2 + focal * (d @ r) / z
        sy = H2 / 2 - focal * (d @ u) / z
        x0, x1 = max(int(math.floor(sx.min())), 0), min(int(math.ceil(sx.max())), W2 - 1)
        y0, y1 = max(int(math.floor(sy.min())), 0), min(int(math.ceil(sy.max())), H2 - 1)
        if x0 > x1 or y0 > y1:
            continue
        xs, ys = np.meshgrid(np.arange(x0, x1 + 1) + 0.5, np.arange(y0, y1 + 1) + 0.5)
        area = (sx[1] - sx[0]) * (sy[2] - sy[0]) - (sx[2] - sx[0]) * (sy[1] - sy[0])
        if abs(area) < 1e-12:
            continue
        w0 = ((sx[1] - xs) * (sy[2] - ys) - (sx[2] - xs) * (sy[1] - ys)) / area
        w1 = ((sx[2] - xs) * (sy[0] - ys) - (sx[0] - xs) * (sy[2] - ys)) / area
        w2 = 1 - w0 - w1
        inside = (w0 >= -1e-6) & (w1 >= -1e-6) & (w2 >= -1e-6)
        if not inside.any():
            continue
        iz = w0 / z[0] + w1 / z[1] + w2 / z[2]
        zz = 1 / iz
        uu = (w0 * UV[0, 0] / z[0] + w1 * UV[1, 0] / z[1] + w2 * UV[2, 0] / z[2]) * zz
        vv = (w0 * UV[0, 1] / z[0] + w1 * UV[1, 1] / z[1] + w2 * UV[2, 1] / z[2]) * zz
        sub = depth[y0:y1 + 1, x0:x1 + 1]
        ok = inside & (zz < sub)
        if not ok.any():
            continue
        ti = np.clip(np.floor(uu).astype(int), 0, tw - 1)
        tj = np.clip(np.floor(vv).astype(int), 0, th - 1)
        c = tex[tj, ti]
        ok &= c[..., 3] > 8
        if says is not None:
            nrm = says
        ndl = max(float(np.dot(nrm, L)), 0.0)
        sky = max(nrm[1], 0.0)
        shade = np.array([0.60, 0.62, 0.68]) + np.array([0.46, 0.43, 0.38]) * ndl + 0.06 * sky
        col = c[..., :3] * (1.0 if flat else shade)  # what the game never shades
        sub[ok] = zz[ok]
        color[y0:y1 + 1, x0:x1 + 1][ok] = col[ok]
    img = Image.fromarray(np.clip(color, 0, 255).astype(np.uint8))
    img = img.resize((W, H), Image.BOX) if ss > 1 else img
    return (img, depth) if deep else img


def label(img, text):
    from PIL import ImageDraw
    d = ImageDraw.Draw(img)
    d.text((8, 6), text, fill=(220, 220, 220))
    return img


def row(images, gap=6, bg=(40, 42, 46)):
    W = sum(i.width for i in images) + gap * (len(images) - 1)
    H = max(i.height for i in images)
    out = Image.new("RGB", (W, H), bg)
    x = 0
    for i in images:
        out.paste(i, (x, 0)); x += i.width + gap
    return out


def column(images, gap=6, bg=(40, 42, 46)):
    W = max(i.width for i in images)
    H = sum(i.height for i in images) + gap * (len(images) - 1)
    out = Image.new("RGB", (W, H), bg)
    y = 0
    for i in images:
        out.paste(i, (0, y)); y += i.height + gap
    return out
