import sys; sys.path.insert(0,'.')
from flow import *
import random, math
def gen(rng,rule,ramp,straight):
    N=48; p=(0.0,rng.uniform(12,36)); a=rng.uniform(-.5,.5); pts=[p]
    while p[0]<N:
        a=max(-1.4,min(1.4,a+rng.uniform(-.5,.5))); p=(p[0]+5*math.cos(a),p[1]+5*math.sin(a)); pts.append(p)
    half=rng.uniform(1.2,5); lev=30; L=[lev]
    for _ in pts[1:]:
        lev-=rng.choice([0,0,0,1,1,2,3,6]); L.append(max(8,lev))
    ch={}
    for x in range(N):
        for z in range(-20,70):
            best=None
            for i in range(len(pts)-1):
                (ax,az),(bx,bz)=pts[i],pts[i+1]; dx,dz=bx-ax,bz-az
                t=max(0,min(1,((x-ax)*dx+(z-az)*dz)/(dx*dx+dz*dz))); d=math.hypot(x-ax-t*dx,z-az-t*dz)
                if best is None or d<best[0]: best=(d,i,t)
            if best[0]<=half:
                i=best[1]
                if straight: # cut on the dominant axis through the node starting segment i
                    ax,az=pts[i]; bx,bz=pts[i+1]
                    dx,dz=bx-ax,bz-az
                    past=(x-ax)*(1 if dx>0 else -1)>=0 if abs(dx)>=abs(dz) else (z-az)*(1 if dz>0 else -1)>=0
                    ch[(x,z)]=L[i] if past else L[max(0,i-1)]
                else: ch[(x,z)]=L[i]
    S4=[(-1,0),(1,0),(0,-1),(0,1)]
    def nb(c): return [(c[0]+d[0],c[1]+d[1]) for d in S4]
    plugs=0; opens=0
    drops={c for c in ch if any(ch.get(n,-99)>ch[c] for n in nb(c))}
    rn=rule.renew
    pl={}
    if rn:
        for c in drops:
            l=ch[c]
            tops=sorted({ch[n] for n in nb(c) if ch.get(n,-99)>l})
            for y in tops:
                k=sum(ch.get(n,-99)==y for n in nb(c)) # lips leave only the top cell of each neighbour open
                if k>=rn[0] and (not rn[1] or y==l+1): pl[c]=max(tops)
    lo=min(ch.values())-5; hi=36
    w=W(((0,lo,-22),(N-1,hi,72)),rule)
    solid=lambda c: c in pl or c not in ch
    for x in range(N):
        for z in range(-22,73):
            c=(x,z)
            if c in ch and c not in pl:
                l=ch[c]; lipto=min([ch[n] for n in nb(c) if n in ch and n not in pl and ch[n]<l],default=None)
                for y in range(lo,l+1):
                    w.c[(x,y,z)]=ROCK if y<=l-2 or (lipto is not None and lipto<y<l) else S
                H=max([ch[n] for n in nb(c) if n in ch and n not in pl],default=l)
                if H>l:
                    opens+=1
                    w.c[(x,H,z)]=rule.drop
                    for y in range(l+1,H): w.c[(x,y,z)]=FALL
            else:
                m=max([ch[n] for n in nb(c) if n in ch],default=None)
                m=max(m if m is not None else lo+1, pl.get(c,lo))
                for y in range(lo,m+1): w.c[(x,y,z)]=ROCK
    if ramp>1:
        fr=[p for p,v in w.c.items() if v==rule.drop and v!='F' and w.g(add(p,(0,-1,0)))==S]
        lev=rule.drop
        for _ in range(ramp-1):
            lev+=rule.drop
            if lev>7: break
            nx=[]
            for p in fr:
                for d in SIDES:
                    q=add(p,d)
                    if w.g(q) is None and w.fluid(add(q,(0,-1,0)))==S: w.c[q]=lev; nx.append(q)
            fr=nx
        ramped=[p for p,v in w.c.items() if v not in ('#','F',0) and w.g(add(p,(0,-1,0)))==S]
        while True:
            ch2=False
            for p in ramped:
                if p not in w.c: continue
                i=w.implied(p,w.c[p])
                if i!=w.c[p]:
                    ch2=True
                    if i is None: del w.c[p]
                    else: w.c[p]=i
            if not ch2: break
    return w,len(pl),opens
for name,rule in [('water',WATER),('lava',LAVA)]:
    for straight in (False,True):
        bad=0;src=0
        for sd in range(250):
            w,p,o=gen(random.Random(sd),rule,7,straight); a=w.count(); bad+=bool(w.rest())
        print(name,straight,f'{250-bad}/250 at rest',flush=True)
