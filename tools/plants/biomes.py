"""Biome-tinted previews of every plant model (for Blockbench reviews): each model's atlas with
its `grass` / `foliage` parts multiplied by a biome colour, plus matching grass tops and grass
sides. Usage: python tools/plants/biomes.py  ->  target/plants/biomes/<name>_<biome>.png and
<name>.json. The colours here are review stand-ins, not the game's biome table (ADR 0019)."""
import sys, os, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import flora as F
from PIL import Image
WT = os.path.join(F.REPO, 'content', 'mossholm_survival', 'assets', 'textures', 'blocks') + os.sep
BIOMES = {'plains': {'grass': (0x8c, 0xb9, 0x50), 'foliage': (0x7a, 0xae, 0x4c)},
          'forest': {'grass': (0x5e, 0x8c, 0x48), 'foliage': (0x4f, 0x7d, 0x3e)},
          'savanna': {'grass': (0xc4, 0xb0, 0x5a), 'foliage': (0xa8, 0xa0, 0x52)},
          'taiga': {'grass': (0x6a, 0x8f, 0x5e), 'foliage': (0x5a, 0x80, 0x50)},
          'tundra': {'grass': (0x9c, 0xa8, 0x80), 'foliage': (0x8c, 0x9c, 0x70)},
          'swamp': {'grass': (0x6a, 0x7a, 0x3e), 'foliage': (0x5c, 0x6e, 0x38)},
          'jungle': {'grass': (0x5a, 0xb8, 0x3a), 'foliage': (0x48, 0xa8, 0x30)},
          'coast': {'grass': (0xa0, 0xb8, 0x6a), 'foliage': (0x90, 0xa8, 0x60)}}
out = os.path.join(F.OUT, 'biomes'); os.makedirs(out, exist_ok=True)
mul = lambda c, t: (c[0] * t[0] // 255, c[1] * t[1] // 255, c[2] * t[2] // 255)
for name, fn in sorted(F.SPECIES.items()):
    m = fn(); quads = m.trimmed()
    json.dump({'w': m.a.w, 'h': m.a.h, 'quads': quads, 'boxes': getattr(m, 'boxes', [])}, open(os.path.join(out, f'{name}.json'), 'w'))
    for b, tints in BIOMES.items():
        im = m.a.im.copy(); p = im.load()
        for q in quads:
            if not q['tint']: continue
            u0, v0, u1, v1 = q['uv']
            for y in range(v0, v1):
                for x in range(u0, u1):
                    r, g, bb, al = m.a.px[x, y]
                    if al: p[x, y] = mul((r, g, bb), tints[q['tint']]) + (al,)
        im.save(os.path.join(out, f'{name}_{b}.png'))
print('ok')

top = Image.open(WT + 'grass_top.png').convert('RGBA'); dirt = Image.open(WT + 'dirt.png').convert('RGBA')
over = Image.open(WT + 'grass_side_overlay.png').convert('RGBA')
for b, tints in BIOMES.items():
    t = top.copy(); tp = t.load()
    for y in range(32):
        for x in range(32): tp[x, y] = mul(tp[x, y], tints['grass']) + (255,)
    t.save(os.path.join(out, f'grass_top_{b}.png'))
    sd = dirt.copy(); sp = sd.load(); op = over.load()
    for y in range(32):
        for x in range(32):
            if op[x, y][3] >= 128: sp[x, y] = mul(op[x, y], tints['grass']) + (255,)
    sd.save(os.path.join(out, f'grass_side_{b}.png'))
