"""Small independent models. Run with python3 verifications.py [path-to-repo]."""
from itertools import permutations, product
from collections import deque
from pathlib import Path
from fractions import Fraction as F
import json,sys,re
if not __debug__:
    raise RuntimeError("Run without -O")
directions=[(ax,sign) for ax in range(3) for sign in (-1,1)]
start=(0,0,0)
def step(pos,face):
    ax,sg=face
    return tuple(n+(sg if j==ax else 0) for j,n in enumerate(pos))
def walk(first,second,separate):
    # All other known space is solid, and blocks further propagation.
    a,b=step(start,first),step(start,second)
    d=step(a,second)
    end=step(d,first)
    seen={start}
    q=deque([(start,None,frozenset())])
    entries=set()
    while q:
        pos,entry,used=q.popleft()
        if pos not in (start,a,b,d): continue
        for axis,sign in directions:
            if (axis,-sign) in used: continue
            if pos==d and (entry[0]!=first[0] or axis!=first[0]):continue
            nxt=step(pos,(axis,sign))
            key=(nxt,(axis,-sign))
            enqueue=key not in entries if separate else nxt not in seen
            if enqueue:
                seen.add(nxt)
                entries.add(key)
                q.append((nxt,(axis,-sign),used|{(axis,sign)}))
    return end in seen
cases=[]
for f,g in permutations(directions,2):
    if f[0]==g[0]: continue
    a,b=walk(f,g,False),walk(f,g,True)
    cases.append((f,g,a,b))
assert len(cases)==24 and sum(not a for _,_,a,b in cases)==12 and all(b for _,_,a,b in cases)
assert not walk((0,1),(2,1),False)
# The ray starts at (8.5,16.5,28.5). Its z at x=32..64 lies strictly
# inside the aperture [33,45), y inside [14,19). It crosses z=32 at x=22.5.
def z(x): return F(57,2)+(x-F(17,2))/4
assert z(F(45,2))==32 and 33<z(32)<z(64)<45
# Build the actual tunnel with a 6-connected component that touches only X sides.
air=set(product(range(32),range(14,19),range(1,13)))
q=[next(iter(air))]
region=set(q)
touch=set()
while q:
    p=q.pop()
    for face in directions:
        n=step(p,face)
        if any(c<0 or c>=32 for c in n): touch.add(face)
        if n in air and n not in region:
            q.append(n);region.add(n)
assert region==air and touch=={(0,-1),(0,1)}
# Missing categories stay absent in the resolver. Model a previous pack whose
# known category set differs, then apply the shipped defaults as the fallback.
defaults=['base','face','legs','feet','torso','hair']
def remaining(legacy):
    merged=list(legacy)
    for k in sorted(defaults):
        if len(merged)>=8:break
        if k not in merged:merged.append(k)
    return [k for k in defaults if k in merged]
layers=[remaining(['former_'+str(j) for j in range(n)]) for n in range(9)]
assert layers[-1]==[] and set(layers[0])==set(defaults)
# Layout arithmetic, decimal MB. Not a VRAM profiler.
n=32600000
report=dict(orientations=len(cases),missed_by_position_only=sum(not a for _,_,a,b in cases),
 missed_by_entry_face=sum(not b for _,_,a,b in cases),tunnel_air_cells=len(region),
 z_at_32_64=[float(z(x)) for x in (32,64)],remaining_layers_by_old_category_count=layers,
 bytes_before_including_indices=(28+6)*n,bytes_after_including_indices=(12+6)*n,
 max_chunk_message=1+15+5+65829+65830+161)
if len(sys.argv)>1:
    root=Path(sys.argv[1])
    def read(name):return (root/name).read_text(encoding="utf-8")
    ray=read('crates/game_voxel/src/spatial/raycast.rs').split('pub const ALL: [Self; 6] = [',1)[1].split('];',1)[0]
    assert re.findall('Self::([A-Za-z]+)',ray)==['NegX','PosX','NegY','PosY','NegZ','PosZ']
    assert 'if seen.insert(next)' in read('crates/game_client/src/terrain/sight.rs')
    assert 'let mut layers = settings.layers.clone()' in read('crates/game_client/src/character/looks.rs')
    ron=read('content/mossholm_survival/characters/player.ron')
    assert json.loads(ron.split('categories: ',1)[1].split(']',1)[0]+']')==defaults
    assert '1 + 32 * 5' in read('crates/game_protocol/tests/world_to_client.rs')
    assert 'Uint32x3' in read('crates/game_client/src/terrain/chunks.rs')
print(json.dumps(report,indent=2))
