"""The bodies described to the modeller (`modeller.py`): **shape alone**. How each goes is in `ways.py`, what it wears in `worn.py`; `creations.py` puts the three together and refuses a
body that says either. None of them is in a pack: they are studies, until the owner chose one."""
from modeller import Creature, Ears, Head, Horns, Hump, Mane, Muzzle, Neck, Proboscis, Spines, Tail, Tusks, but

BODIES = (
    Creature("tiger", "cat", 18, trunk=but("cat", "trunk", long=1.2, wide=0.45, legs=0.48), neck=Neck(-0.02, 0.1, 0.5, 0.88), head=Head(0.5, 0.42, 0.34, eyes="front", cheeks=0.3),
             muzzle=Muzzle(0.52, 0.5, 0.5), ears=Ears("round", 0.12, 0.16, 14, 0.7), legs=but("cat", "legs", wide=0.2, deep=0.22)),
    Creature("lion", "cat", 19, trunk=but("cat", "trunk", long=1.1, wide=0.44, legs=0.5), neck=Neck(0.04, 0.1, 0.84, 1.36, 0.24), head=Head(0.46, 0.42, 0.34, eyes="front"),
             muzzle=Muzzle(0.55, 0.5, 0.52), ears=Ears("round", 0.12, 0.14, 14, 0.7), legs=but("cat", "legs", wide=0.2, deep=0.22), tail=Tail("rope", 0.72, 0.07, 76)),
    Creature("hyena", "dog", 16, trunk=but("dog", "trunk", rump=0.82, wide=0.42), neck=Neck(0.06, 0.14, 0.5, 0.95), mane=Mane(0.1, 0.1),
             head=but("dog", "head", wide=0.4, high=0.36, long=0.32), muzzle=Muzzle(0.56, 0.5, 0.72), ears=Ears("round", 0.2, 0.17, 16, 0.72), tail=Tail("brush", 0.4, 0.14, 66)),
    Creature("bison", "ox", 26, trunk=but("ox", "trunk", rump=0.8, legs=0.4, wide=0.48, hips=0.76, long=1.0), neck=Neck(-0.24, 0.04, 0.6, 0.84), head=Head(0.34, 0.4, 0.27, 12),
             muzzle=Muzzle(0.68, 0.48, 0.5), humps=(Hump(0.24, 0.56, 0.16, 0.7, "withers"),), horns=Horns(0.24, 0.07, (-6, -14), 62, -48, 0.9, 0.35, 0.86), beard=0.18,
             tail=Tail("rope", 0.4, 0.05, 82)),
    Creature("mammoth", "elephant", 46, trunk=but("elephant", "trunk", long=0.98, rump=0.82, legs=0.47), legs=but("elephant", "legs", wide=0.24, deep=0.25),
             neck=Neck(-0.12, 0.0, 0.46, 0.8, 0.06), head=Head(0.42, 0.52, 0.36, dome=0.1), muzzle=Muzzle(0.54, 0.4, 0.24, 0.1), ears=Ears("leaf", 0.24, 0.16, 168, 0.94, 0.3, 66),
             tusks=Tusks(0.84, 0.08, (140, 112, 84, 56, 26), 36, -18), proboscis=Proboscis(0.66, 0.17), humps=(Hump(0.3, 0.72, 0.1, 0.84, "withers"),)),
    Creature("camel", "horse", 30, trunk=but("horse", "trunk", legs=0.6, rump=0.96, waist=0.05, long=0.88), neck=Neck(0.26, 0.34, 0.2, 0.52), head=Head(0.2, 0.2, 0.24, 6),
             muzzle=Muzzle(0.8, 0.74, 0.8), ears=Ears("round", 0.07, 0.07, 20, 0.7), humps=(Hump(0.28, 0.34, 0.2, 0.62), Hump(0.7, 0.34, 0.2, 0.62)), mane=Mane(0.04, 0.08),
             tail=Tail("rope", 0.34, 0.05, 82), legs=but("horse", "legs", foot="pad")),
    Creature("gazelle", "deer", 17, horns=Horns(0.55, 0.07, (4, 16, 30, 12), 8, 1.5, 0.45)),
    Creature("wapiti", "deer", 27, trunk=but("deer", "trunk", wide=0.34, legs=0.57), neck=Neck(0.24, 0.08, 0.28, 0.66), horns=Horns(0.95, 0.06, (28, 46, 34, 8, -14), 26, 3, 0.5, tines=0.3)),
    Creature("zebra", "horse", 24, mane=Mane(0.1, 0.07, 0.12)),
    Creature("spinewolf", "dog", 20, trunk=but("dog", "trunk", rump=0.84, wide=0.44), head=but("dog", "head", wide=0.36, high=0.34, long=0.32), neck=Neck(0.02, 0.18, 0.5, 1.0),
             horns=Horns(0.4, 0.09, (40, 62, 84), 24, 6, 0.7), spines=Spines(7, 0.26, 0.08, 40), tail=Tail("whip", 0.9, 0.11, 50, 40), ears=but("dog", "ears", long=0.16)),
)
