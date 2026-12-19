"""Checks the exported .glb models of the core pack against their .bbmodel sources.

Usage: python -I tools/voxel_models/check_glb.py
Exit code 1 if any check fails. Checks, per .glb:
  - the embedded texture equals the .bbmodel texture on every opaque texel (catches an export
    made before Blockbench finished decoding the image: it then embeds an empty 16x16 texture);
  - humanoid parts: every mesh node is named after a region (humanoid.ron) and sits under that
    region's bone, and only body.glb has animation clips;
  - every other Blockbench model: no animation clips;
  - the sampler is NEAREST (9728);
  - the triangle count matches the .bbmodel;
  - the clips have the .bbmodel's names and lengths;
  - the .glb is not older than its .bbmodel (the builder rewrites a .bbmodel only when its
    content changes, so an older .glb is a stale export).
"""
import base64, io, json, os, re, struct, sys
from PIL import Image

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ROOT = os.path.join(REPO, "content", "mossholm_survival", "models")
RON = os.path.join(REPO, "content", "mossholm_survival", "characters", "humanoid.ron")


def regions():
    text = open(RON, encoding="utf-8").read()
    block = re.search(r"regions:\s*\{([^}]*)\}", text).group(1)
    return dict(re.findall(r'"(\w+)":\s*"(\w+)"', block))


def pixels(img):
    img = img.convert("RGBA")
    return img.get_flattened_data() if hasattr(img, "get_flattened_data") else list(img.getdata())


def check(path, region_bone):
    errors = []
    data = open(path, "rb").read()
    if data[:4] != b"glTF":
        return ["not a binary glTF"]
    n = struct.unpack_from("<I", data, 12)[0]
    gltf = json.loads(data[20:20 + n])
    bin_start = 20 + n + 8
    src = json.load(open(path[:-4] + ".bbmodel", encoding="utf-8"))

    view = gltf["bufferViews"][gltf["images"][0]["bufferView"]]
    start = bin_start + view.get("byteOffset", 0)
    embedded = Image.open(io.BytesIO(data[start:start + view["byteLength"]]))
    source = Image.open(io.BytesIO(base64.b64decode(src["textures"][0]["source"].split(",", 1)[1])))
    if embedded.size != source.size:
        errors.append(f"texture {embedded.size} != source {source.size} (exported before it loaded?)")
    else:
        bad = sum(1 for a, b in zip(pixels(embedded), pixels(source)) if b[3] >= 128 and a[:3] != b[:3])
        if bad:
            errors.append(f"{bad} opaque texels differ from the source texture")

    humanoid = os.sep + "humanoid" + os.sep in path
    nodes = gltf["nodes"]
    parent = {c: i for i, nd in enumerate(nodes) for c in nd.get("children", [])}
    for i, nd in enumerate(nodes):
        if "mesh" not in nd or not humanoid:
            continue
        name, bone = nd.get("name"), nodes[parent[i]]["name"] if i in parent else None
        if name not in region_bone:
            errors.append(f"mesh {name!r} is not a region")
        elif region_bone[name] != bone:
            errors.append(f"mesh {name!r} under {bone!r}, expected {region_bone[name]!r}")

    for s in gltf.get("samplers", []):
        if s.get("magFilter") != 9728 or s.get("minFilter") not in (9728, 9984):
            errors.append(f"sampler is not NEAREST: {s}")
    clips = len(gltf.get("animations", []))
    if (humanoid and os.path.basename(path) == "body.glb") != (clips > 0):
        errors.append(f"{clips} animation clips (only the humanoid body.glb may have clips)")

    if os.path.getmtime(path) < os.path.getmtime(path[:-4] + ".bbmodel"):
        errors.append("older than its .bbmodel: export it again")

    clips = {}
    for a in gltf.get("animations", []):
        ends = [gltf["accessors"][s["input"]]["max"][0] for s in a["samplers"]]
        clips[a["name"]] = max(ends) if ends else 0.0
    expected_clips = {a["name"]: float(a["length"]) for a in src.get("animations", [])}
    if set(clips) != set(expected_clips):
        errors.append(f"clips {sorted(clips)} != source {sorted(expected_clips)}")
    for name, length in expected_clips.items():
        if name in clips and abs(clips[name] - length) > 0.05:
            errors.append(f"clip {name!r} lasts {clips[name]:.3f} s, source {length:.3f} s")

    tris = sum(gltf["accessors"][p["indices"]]["count"] // 3 for m in gltf["meshes"] for p in m["primitives"])
    expected = sum(2 * len(e["faces"]) for e in src["elements"])
    if tris != expected:
        errors.append(f"{tris} triangles, .bbmodel has {expected}")
    return errors


def main():
    region_bone = regions()
    failed = 0
    for root, _, files in os.walk(ROOT):
        for f in sorted(files):
            path = os.path.join(root, f)
            # Only Blockbench-authored models: the pack's split glbs have no .bbmodel and are
            # checked by tools/item_models/split_glb.py --check.
            if f.endswith(".glb") and os.path.exists(path[:-4] + ".bbmodel"):
                errs = check(path, region_bone)
                rel = os.path.relpath(path, ROOT)
                print(f"{'FAIL' if errs else 'ok  '} {rel}" + "".join(f"\n     - {e}" for e in errs))
                failed += bool(errs)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
