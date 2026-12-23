"""Port of flow.rs FlowRules::step for full-cube blocks and one fluid (no reactions, all chunks loaded)."""
from collections import deque
import heapq
S=0; FALL='F'; ROCK='#'
SIDES=[(-1,0,0),(1,0,0),(0,0,-1),(0,0,1)]
def add(p,d): return (p[0]+d[0],p[1]+d[1],p[2]+d[2])
class Rule:
    def __init__(s,drop=1,search=4,renew=(2,True),delay=7,drain=3): s.drop,s.search,s.renew,s.delay,s.drain=drop,search,renew,delay,drain
WATER=Rule(); LAVA=Rule(2,2,None,45,22)
class W:
    """cells: dict pos->ROCK|0..7|'F'; absent = air. outside box = ROCK"""
    def __init__(s,box,rule=WATER): s.c={}; s.box=box; s.r=rule
    def g(s,p):
        (a,b,c),(d,e,f)=s.box
        if not(a<=p[0]<=d and b<=p[1]<=e and c<=p[2]<=f): return ROCK
        return s.c.get(p)
    def fluid(s,p):
        v=s.g(p); return None if v is None or v==ROCK else v
    def rock(s,p): return s.g(p)==ROCK
    def passes(s,p,q): return not s.rock(p) and not s.rock(q)
    def enters(s,p): return s.g(p) is None
    def implied(s,p,held):
        if held==S and held is not None and held!='F': return S
        src=0; full=None
        for d in SIDES:
            v=s.fluid(add(p,d))
            if v is None: continue
            src+= v==S and v!='F'
            l=0 if v=='F' else v
            full=l if full is None else min(full,l)
        r=s.r; b=add(p,(0,-1,0))
        if r.renew and src>=r.renew[0] and (not r.renew[1] or s.fluid(b)==S or s.rock(b)): return S
        if s.fluid(add(p,(0,1,0))) is not None: return FALL
        if full is not None and full+r.drop<=7: return full+r.drop
        return None
    def drops(s,p):
        b=add(p,(0,-1,0)); return not s.rock(b)
    def way(s,start,frm):
        r=s.r.search
        if r==0: return 255
        seen={frm,start}; q=deque([(start,0)])
        while q:
            p,d=q.popleft()
            if s.drops(p): return d
            if d+1>=r: continue
            for f in SIDES:
                b=add(p,f)
                if b in seen or s.rock(b): continue
                if s.fluid(b)!=S: seen.add(b); q.append((b,d+1))
        return 255
    def step(s,p):
        v=s.fluid(p)
        if v is None: return []
        i=s.implied(p,v)
        if i!=v: return [(p,i)]
        w=[]; b=add(p,(0,-1,0))
        if s.enters(b):
            w.append((b,FALL))
            if sum(s.fluid(add(p,d))==S for d in SIDES)<3: return w
        elif v!=S and s.fluid(b) is not None: return w
        l=0 if v=='F' else v
        if l+s.r.drop>7: return w
        near=255; to=[]
        for d in SIDES:
            q=add(p,d)
            if s.rock(q) or s.fluid(q)==S: continue
            dist=s.way(q,p)
            if dist<near: near=dist; to=[]
            if dist==near: to.append(q)
        for q in to:
            if s.enters(q):
                i=s.implied(q,None)
                if i is not None: w.append((q,i))
        return w
    def rest(s): return {p:s.step(p) for p,v in s.c.items() if v!=ROCK and s.step(p)}
    def depth(s,v): return 0 if v is None else 8 if v=='F' else 9 if v==0 else 8-v
    def run(s,changed,limit=200000):
        """event loop: `changed` = cells whose block/fluid just changed"""
        due={}; h=[]; t=0; n=0; writes=0
        def tell(p,rad=False):
            for d in [(0,0,0),(0,1,0),(0,-1,0)]+SIDES: wake(add(p,d))
            if rad:
                R=s.r.search
                for x in range(-R,R+1):
                    for z in range(-R,R+1):
                        for y in (0,1): wake(add(p,(x,y,z)))
        def wake(p):
            v=s.fluid(p)
            if v is None or p in due: return
            i=s.implied(p,v); k=t+(s.r.drain if s.depth(i)<s.depth(v) else s.r.delay)
            due[p]=k; heapq.heappush(h,(k,p))
        for p in changed: tell(p,True)
        while h and n<limit:
            t,p=heapq.heappop(h)
            if due.get(p)!=t: continue
            del due[p]; n+=1
            for q,v in s.step(p):
                writes+=1
                old=s.fluid(q)
                if v is None: s.c.pop(q,None)
                else: s.c[q]=v
                tell(q, (old==S)!=(v==S))
        return dict(steps=n,writes=writes,ticks=t,settled=not h,rest=len(s.rest()))
    def count(s):
        f=[v for v in s.c.values() if v!=ROCK]
        return dict(fluid=len(f),sources=sum(v==S and v!='F' for v in f))
def side(w,z,xs,ys):
    for y in reversed(ys): print('%4d '%y+''.join('.' if (v:=w.g((x,y,z))) is None else 'S' if v==0 and v!='F' else str(v) for x in xs))
def top(w,y,xs,zs):
    for z in zs: print('     '+''.join('.' if (v:=w.g((x,y,z))) is None else 'S' if v==0 and v!='F' else str(v) for x in xs))
