"""The animals described to the modeller (`modeller.py`). None of them is in a pack: they are studies, until the owner chose one."""
from coats import Coat, Saddle, Skirt, Spots, Stripes
from fur import Lay, pelt
from modeller import LIKE, Creature, Ears, Head, Horns, Hump, Mane, Muzzle, Neck, Proboscis, Spines, Tail, Tusks, but, modelled
from pelts import SHAGGY

CREATIONS = {c.name: c for c in (
    Creature("tiger", "cat", 18, trunk=but("cat", "trunk", long=1.2, wide=0.45, legs=0.48), neck=Neck(-0.02, 0.1, 0.5, 0.88), head=Head(0.5, 0.42, 0.34, eyes="front", cheeks=0.3), muzzle=Muzzle(0.52, 0.5, 0.5),
             ears=Ears("round", 0.12, 0.16, 14, 0.7), legs=but("cat", "legs", wide=0.2, deep=0.22), strikes=("bite",),
             coat=Coat("#c97c35", belly="#efe4d0", belly_up=0.2, muzzle="#efe4d0", tail_end="#2a211d", iris="#d8b04a", marks=(Stripes("#2f241f", 3.2, 1.3, 1.0),), others={"white": dict(coat="#e6e1d6", face="#e6e1d6")})),
    Creature("lion", "cat", 19, trunk=but("cat", "trunk", long=1.1, wide=0.44, legs=0.5), neck=Neck(0.04, 0.1, 0.84, 1.36, 0.24), head=Head(0.46, 0.42, 0.34, eyes="front"), muzzle=Muzzle(0.55, 0.5, 0.52),
             ears=Ears("round", 0.12, 0.14, 14, 0.7), legs=but("cat", "legs", wide=0.2, deep=0.22), tail=Tail("rope", 0.72, 0.07, 76), strikes=("bite",),
             coat=Coat("#c39a5f", back="#a97f49", belly="#dcc59a", muzzle="#e6d5b2", mane="#6b4326", tail_end="#4c3120", iris="#c98d2e")),
    Creature("hyena", "dog", 16, trunk=but("dog", "trunk", rump=0.82, wide=0.42), neck=Neck(0.06, 0.14, 0.5, 0.95), mane=Mane(0.1, 0.1), head=but("dog", "head", wide=0.4, high=0.36, long=0.32), muzzle=Muzzle(0.56, 0.5, 0.72),
             ears=Ears("round", 0.2, 0.17, 16, 0.72), tail=Tail("brush", 0.4, 0.14, 66), strikes=("bite",),
             coat=Coat("#a58c68", back="#5d4a38", muzzle="#4a3c32", feet="#6e5946", feet_up=0.4, tail_end="#3a2e26", iris="#8a5a2c", marks=(Spots("#5b4535", 3.0, 1.9),))),
    Creature("bison", "ox", 26, trunk=but("ox", "trunk", rump=0.8, legs=0.4, wide=0.48, hips=0.76, long=1.0), neck=Neck(-0.24, 0.04, 0.6, 0.84), head=Head(0.34, 0.4, 0.27, 12), muzzle=Muzzle(0.68, 0.48, 0.5),
             humps=(Hump(0.24, 0.56, 0.16, 0.7, "withers"),), horns=Horns(0.24, 0.07, (-6, -14), 62, -48, 0.9, 0.35, 0.86), beard=0.18, tail=Tail("rope", 0.4, 0.05, 82), grain=LIKE["bear"].grain, strikes=("ram",),
             coat=Coat("#7c5638", mane="#4b3323", face="#4b3323", muzzle="#3a2a20", feet="#3f2c20", feet_up=0.6, tail_end="#33241a", horn="#5d5247", horn_tip="#2e2823", marks=(Saddle("#4b3323", 1.2, -0.2, 0.42),))),
    Creature("mammoth", "elephant", 46, trunk=but("elephant", "trunk", long=0.98, rump=0.82, legs=0.47), legs=but("elephant", "legs", wide=0.24, deep=0.25), neck=Neck(-0.12, 0.0, 0.46, 0.8, 0.06), head=Head(0.42, 0.52, 0.36, dome=0.1), muzzle=Muzzle(0.54, 0.4, 0.24, 0.1),
             ears=Ears("leaf", 0.24, 0.16, 168, 0.94, 0.3, 66), tusks=Tusks(0.84, 0.08, (140, 112, 84, 56, 26), 36, -18), proboscis=Proboscis(0.66, 0.17), humps=(Hump(0.3, 0.72, 0.1, 0.84, "withers"),),
             speeds=(1.5, 4.4), strikes=("ram", "stomp"), grain=pelt({**SHAGGY, "trunk": Lay(5.0, 1.05, 0.55, 0.3, 0.2, 0.15), "leg": Lay(2.2, 0.8, 0.12, 0.1, 0.05, 0.2)}, 20),
             coat=Coat("#8a6242", back="#7c573a", face="#86664d", muzzle="#6b4c39", mane="#6e482e", mane_hair=Lay(6.0, 1.3, 0.4, 0.15, 0.05, 0.35), mane_back=0.42, crown=0.22, ears="#4a3226", feet="#775940", feet_up=0.72,
                       tail_end="#3f2a1e", marks=(Skirt("#573b29", down=0.42),))),
    Creature("camel", "horse", 30, trunk=but("horse", "trunk", legs=0.6, rump=0.96, waist=0.05, long=0.88), neck=Neck(0.26, 0.34, 0.2, 0.52), head=Head(0.2, 0.2, 0.24, 6), muzzle=Muzzle(0.8, 0.74, 0.8),
             ears=Ears("round", 0.07, 0.07, 20, 0.7), humps=(Hump(0.28, 0.34, 0.2, 0.62), Hump(0.7, 0.34, 0.2, 0.62)), mane=Mane(0.04, 0.08), tail=Tail("rope", 0.34, 0.05, 82), legs=but("horse", "legs", foot="pad"),
             coat=Coat("#c19a69", mane="#a47d50", feet="#b08a5c", tail_end="#7c5c3a")),
    Creature("gazelle", "deer", 17, horns=Horns(0.55, 0.07, (4, 16, 30, 12), 8, 1.5, 0.45),
             coat=Coat("#c08a55", belly="#f0e6d2", belly_up=0.34, face="#c59465", muzzle="#efe4cf", tail_end="#2b211b", marks=(Saddle("#b57d49", 0.3),))),
    Creature("wapiti", "deer", 27, trunk=but("deer", "trunk", wide=0.34, legs=0.57), neck=Neck(0.24, 0.08, 0.28, 0.66), horns=Horns(0.95, 0.06, (28, 46, 34, 8, -14), 26, 3, 0.5, tines=0.3), strikes=("ram",),
             coat=Coat("#a3835c", mane="#54402f", face="#6a503a", muzzle="#54402f", belly="#8d6f4e", feet="#54402f", feet_up=0.5, tail_end="#d8c39c", horn="#a58963", horn_tip="#e0cfa9")),
    Creature("zebra", "horse", 24, mane=Mane(0.1, 0.07, 0.12), coat=Coat("#ece6da", back="#2b2726", muzzle="#3a3331", feet="#ece6da", tail_end="#2b2726", marks=(Stripes("#2b2726", 3.0, 1.5, 1.2),))),
    Creature("spinewolf", "dog", 20, trunk=but("dog", "trunk", rump=0.84, wide=0.44), head=but("dog", "head", wide=0.36, high=0.34, long=0.32), neck=Neck(0.02, 0.18, 0.5, 1.0), horns=Horns(0.4, 0.09, (40, 62, 84), 24, 6, 0.7), spines=Spines(7, 0.26, 0.08, 40),
             tail=Tail("whip", 0.9, 0.11, 50, 40), ears=but("dog", "ears", long=0.16), strikes=("bite",),
             coat=Coat("#56606b", back="#2b3037", feet="#2b3037", feet_up=0.45, iris="#e2b23c", horn="#b9ad95", horn_tip="#2b3037", tail_end="#2b3037", marks=(Saddle("#3c444e", 0.45),)))) }


def created():
    """{name: its `Beast`}, as the modeller makes it."""
    return {name: modelled(one) for name, one in CREATIONS.items()}
