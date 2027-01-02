"""What the described animals wear: the painter's file. `coat`: its colours and its marks (`coats.py`); `grain`: the matter that covers it, when it is not that of its build (`coats.GRAINS`)."""
from coats import GRAINS, Coat, Saddle, Skirt, Spots, Stripes
from fur import Lay, pelt
from pelts import SHAGGY

WEARS = {
    "tiger": dict(coat=Coat("#c97c35", belly="#efe4d0", belly_up=0.2, muzzle="#efe4d0", tail_end="#2a211d", iris="#d8b04a", marks=(Stripes("#2f241f", 3.2, 1.3, 1.0),),
                   others={"white": dict(coat="#e6e1d6", face="#e6e1d6")})),
    "lion": dict(coat=Coat("#c39a5f", back="#a97f49", belly="#dcc59a", muzzle="#e6d5b2", mane="#6b4326", tail_end="#4c3120", iris="#c98d2e")),
    "hyena": dict(coat=Coat("#a58c68", back="#5d4a38", muzzle="#4a3c32", feet="#6e5946", feet_up=0.4, tail_end="#3a2e26", iris="#8a5a2c", marks=(Spots("#5b4535", 3.0, 1.9),))),
    "bison": dict(grain=GRAINS["bear"],
         coat=Coat("#7c5638", mane="#4b3323", face="#4b3323", muzzle="#3a2a20", feet="#3f2c20", feet_up=0.6, tail_end="#33241a", horn="#5d5247", horn_tip="#2e2823",
                   marks=(Saddle("#4b3323", 1.2, -0.2, 0.42),))),
    "mammoth": dict(grain=pelt({**SHAGGY, "trunk": Lay(5.0, 1.05, 0.55, 0.3, 0.2, 0.15), "leg": Lay(2.2, 0.8, 0.12, 0.1, 0.05, 0.2)}, 20),
         coat=Coat("#8a6242", back="#7c573a", face="#86664d", muzzle="#6b4c39", mane="#6e482e", mane_hair=Lay(6.0, 1.3, 0.4, 0.15, 0.05, 0.35), mane_back=0.42, crown=0.22, ears="#4a3226",
                   feet="#775940", feet_up=0.72, tail_end="#3f2a1e", marks=(Skirt("#573b29", down=0.42),))),
    "camel": dict(coat=Coat("#c19a69", mane="#a47d50", feet="#b08a5c", tail_end="#7c5c3a")),
    "gazelle": dict(coat=Coat("#c08a55", belly="#f0e6d2", belly_up=0.34, face="#c59465", muzzle="#efe4cf", tail_end="#2b211b", marks=(Saddle("#b57d49", 0.3),))),
    "wapiti": dict(coat=Coat("#a3835c", mane="#54402f", face="#6a503a", muzzle="#54402f", belly="#8d6f4e", feet="#54402f", feet_up=0.5, tail_end="#d8c39c", horn="#a58963", horn_tip="#e0cfa9")),
    "zebra": dict(coat=Coat("#ece6da", back="#2b2726", muzzle="#3a3331", feet="#ece6da", tail_end="#2b2726", marks=(Stripes("#2b2726", 3.0, 1.5, 1.2),))),
    "spinewolf": dict(coat=Coat("#56606b", back="#2b3037", feet="#2b3037", feet_up=0.45, iris="#e2b23c", horn="#b9ad95", horn_tip="#2b3037", tail_end="#2b3037", marks=(Saddle("#3c444e", 0.45),))),
}
