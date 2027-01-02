"""Animals whose bodies are made of square sections (`bodies.py`), beside those of boxes that the packs have. Studies: none is in a pack before the owner chose it.

Each keeps the joints, the names and the ways of the animal it is a study of, so that `tools/animation/` moves it as it is."""
from beasts import PELTS, Beast, ragged
from bodies import Ring, Station, along, eye, leaf, level, mirror, spike, standing, tail
from modelling import forms

same = lambda mesh: mesh


def upper(said):
    """What a coat says of a thigh or a shoulder: the colours of the belly stop at the trunk."""
    return said if said[0] in ("coat", "deep", "rump") else ("coat", 0.56)


def wolf():
    a = Beast("wolf", {"coat": "#8d8780", "deep": "#4b4745", "pale": "#ddd3c2", "tan": "#a88d70", "nose": "#1c1819", "dark": "#2c2828", "eye": "#1a1412", "iris": "#e0a53a",
                       "glint": "#fbe9b8", "ear": "#7c6455"}, PELTS["wolf"])
    a.bone("body", "root", (0, 12, 0)), a.bone("pelvis", "body", (0, 14, 3)), a.bone("neck", "body", (0, 15, -7)), a.bone("head", "neck", (0, 17, -10))
    a.bone("tail", "pelvis", (0, 16, 9)), a.bone("tail_end", "tail", (0, 12, 13))

    def coat(t):
        """A dark saddle over the back, ragged down the flank; grey; a warm line; pale below."""
        if t.strip == "bottom" or t.bone == "neck" and t.y < 14.8 + ragged(t, 1.6) or t.y < 10.9 + ragged(t, 1.5):
            return "pale", 0.55
        if t.strip == "top" or t.y > 15.6 - ragged(t, 2.6) + max(0.0, t.z - 5) * 0.2 + max(0.0, -6.5 - t.z) * 0.5:
            return "deep", 0.58
        if t.y < 12.3 + ragged(t, 1.3):
            return "tan", 0.56
        return "coat", 0.56
    a.form("trunk", along([
        # The neck, inside the head at its front, thick with the ruff that hangs to the breast.
        Station(-11.4, 20.2, 15.0, 2.5, "neck"),
        Station(-9.4, 20.5, 11.8, 3.6, "neck", ridge=0.8, keel=0.8),
        Station(-6.8, 19.6, 8.8, 4.0, {"neck": 0.35, "body": 0.65}, ridge=0.8, keel=0.8),
        # The withers and the chest, as deep as the elbows; the waist drawn up; the hips.
        Station(-3.2, 18.6, 8.0, 3.7, "body", ridge=0.85, keel=0.8),
        Station(1.0, 17.5, 9.0, 3.3, "body", ridge=0.9, keel=0.85),
        Station(4.6, 17.2, 11.2, 2.7, {"body": 0.5, "pelvis": 0.5}, ridge=0.95, keel=0.9),
        Station(7.6, 17.5, 11.0, 3.0, "pelvis", ridge=0.9, keel=0.9),
        Station(9.8, 16.6, 12.2, 2.1, "pelvis", ridge=0.9, keel=0.9),
    ]), coat)

    def head(t):
        if t.z < -19.0 and t.y > 17.0:
            return "nose", 0.62 if t.n[1] > 0.5 else 0.45
        if level(t, 15.9) and t.z < -14.6:
            return "dark", 0.35   # the mouth
        if t.y < 17.2 + 0.4 * ragged(t, 1.0) + max(0.0, t.z + 13) * 0.4:
            return "pale", 0.58
        if t.z < -14.8:
            return ("deep" if abs(t.x) < 0.8 else "coat"), 0.62
        if t.z < -13.3 and 0.9 < abs(t.x) < 2.3 and 19.5 < t.y < 20.5:
            return "tan", 0.66   # the spot over each eye
        if t.strip == "top" or t.y > 19.8 - ragged(t, 0.8) or abs(t.x) < 0.9:
            return "deep", 0.64
        return ("tan" if t.z > -11.6 + ragged(t, 1) else "coat"), 0.56
    face = along([
        Station(-20.0, 18.0, 15.0, 1.25, "head", ridge=0.85, keel=0.9),
        Station(-15.0, 18.6, 14.6, 1.75, "head", ridge=0.85),
        # The stop: the brow stands over the muzzle, and the cheeks beside it.
        Station(-13.7, 20.8, 14.6, 3.0, "head", ridge=0.9, keel=0.85),
        Station(-10.8, 21.2, 14.4, 3.5, "head", ridge=0.85, keel=0.85),
        Station(-9.0, 20.4, 15.0, 3.0, "head", ridge=0.85, keel=0.85)])
    a.form("head", face, head)
    eye(a, "gaze", face, (18.95, -14.3), ((".nnn", "niei", "nnii"), {"n": ("dark", 0.3), "i": ("iris", 0.6), "e": ("eye", 0.25), ".": ("deep", 0.6)}))
    flap = lambda t: ("ear", 0.5) if t.strip == "inner" and abs(t.across - 0.5) < 0.3 and t.along < 0.9 else ("deep", 0.58)
    ear = leaf((2.0, 20.4, -10.9), (2.9, 24.9, -10.6), 2.7, 1.2, face=(0.25, 0, -1), belly=0.3)
    a.form("ear_r", ear, flap), a.form("ear_l", mirror(ear), flap)
    # The long hair of the cheeks, that points back and down.
    cheek = leaf((3.05, 17.6, -11.2), (3.9, 13.9, -9.0), 3.0, 0.9, face=(1, 0.1, -0.2), belly=0.35, blunt=0.3, foot_wide=0.9)
    a.form("cheek_r", cheek, lambda t: ("pale", 0.54)), a.form("cheek_l", mirror(cheek), lambda t: ("pale", 0.54))

    def leg(t):
        if t.y < 0.6 and t.strip == "front" and t.fcol % 2:
            return "dark", 0.4   # the claws
        if t.y < 6.2 + ragged(t, 1.6) or t.strip == "inner" and t.y < 11:
            return "pale", 0.54
        return upper(coat(t)) if t.y > 12.4 - ragged(t, 1.4) else ("coat", 0.46 if t.strip == "back" else 0.54)
    fore = standing((2.3, -4.6), [
        Ring(13.4, 0.9, 1.5, 1.5, {"body": 0.75, "front_r": 0.25}, 0.3), Ring(10.4, 1.3, 1.8, 2.0, {"body": 0.3, "front_r": 0.7}, 0.3), Ring(8.0, 1.2, 1.4, 1.6, "front_r", 0.1),
        Ring(6.0, 1.0, 1.1, 1.1, "front_r"), Ring(5.0, 1.0, 1.15, 1.05, "front_bend_r"), Ring(4.0, 0.95, 1.0, 1.0, "front_low_r"), Ring(1.8, 0.9, 0.9, 1.0, "front_low_r"),
        Ring(1.5, 1.15, 1.75, 1.0, "foot_front_r"), Ring(0.0, 1.25, 2.0, 1.1, "foot_front_r")])
    hind = standing((2.2, 7.0), [
        Ring(15.0, 0.9, 1.6, 1.4, {"pelvis": 0.9, "hind_r": 0.1}, -0.2), Ring(11.8, 1.25, 2.6, 2.3, {"pelvis": 0.4, "hind_r": 0.6}, 0.1), Ring(9.0, 1.2, 2.3, 1.5, "hind_r", 0.1),
        Ring(7.0, 1.0, 1.0, 1.8, "hind_r"), Ring(5.6, 0.9, -0.3, 2.3, "hind_bend_r"), Ring(4.6, 0.85, -0.3, 2.0, "hind_low_r"), Ring(1.8, 0.85, 0.0, 1.65, "hind_low_r"),
        Ring(1.5, 1.1, 1.0, 1.5, "foot_hind_r"), Ring(0.0, 1.2, 1.25, 1.6, "foot_hind_r")])
    for side, sign, one in (("r", 1, same), ("l", -1, mirror)):
        a.limb("front", side, one(fore), ((2.3 * sign, 10, -4.6), (2.3 * sign, 5, -4.6), (2.3 * sign, 2, -4.6)), (1.0, 1.1), leg)
        a.limb("hind", side, one(hind), ((2.2 * sign, 10.5, 7), (2.2 * sign, 5.6, 8.1), (2.2 * sign, 2, 7.85)), (0.9, 1.15), leg, back=True, parent="pelvis")

    def brush(t):
        if t.y < 7.6 + ragged(t, 1.6):
            return "dark", 0.55
        return ("deep" if t.strip == "top" else "pale" if t.strip == "bottom" else "coat"), 0.56
    a.form("tail", tail([(0, 15.9, 9.0), (0, 14.2, 11.6), (0, 10.9, 13.5), (0, 7.2, 14.7), (0, 4.6, 15.2)], [1.5, 2.0, 2.3, 1.7, 0.5], ("pelvis", "tail", "tail", "tail_end", "tail_end"),
                        tip=False), brush)
    a.gait = dict(walk=26, run=48, bob=0.5)
    return a


def stag():
    a = Beast("stag", {"coat": "#946540", "deep": "#5b3b28", "belly": "#d8c4a4", "rump": "#f3ebdc", "nose": "#241b18", "hoof": "#2b2220", "dark": "#4a2f20", "eye": "#150f0e",
                       "glint": "#f3ead8", "antler": "#7b5f43", "tip": "#e2d3b2", "ear": "#e2c6ae"}, PELTS["stag"])
    a.bone("body", "root", (0, 17, 0)), a.bone("pelvis", "body", (0, 20, 3)), a.bone("neck", "body", (0, 21, -8)), a.bone("head", "neck", (0, 29, -11))
    a.bone("tail", "pelvis", (0, 21.6, 9.6))

    def coat(t):
        if t.z < -6.0 + ragged(t, 2) and t.y > 15.5:
            # The mane, lighter at the throat.
            return "deep", 0.7 if t.strip == "bottom" and t.y > 24 - ragged(t, 2) else 0.58
        if t.z > 8.4 - ragged(t, 0.8) and t.y < 21.6 and t.strip != "top":
            return "rump", 0.58
        if t.y < 16.0 + ragged(t, 1.5) or t.strip == "bottom":
            return "belly", 0.5
        if t.strip == "top" and abs(t.x) < 1.6 - ragged(t, 0.6):
            return "deep", 0.68
        return "coat", 0.56
    a.form("trunk", along([
        # The neck goes up from the breast in one bend, and carries a mane.
        Station(-11.2, 31.0, 28.0, 1.35, "neck", lean=58),
        Station(-11.5, 28.5, 24.3, 1.6, "neck", lean=56),
        Station(-10.7, 26.4, 19.8, 2.05, {"neck": 0.85, "body": 0.15}, keel=0.85, lean=48),
        Station(-8.1, 24.7, 15.2, 2.7, {"neck": 0.3, "body": 0.7}, ridge=0.8, keel=0.8, lean=22),
        Station(-4.4, 23.5, 14.0, 3.2, "body", ridge=0.82, keel=0.85),
        Station(0.6, 22.6, 14.6, 3.25, "body", ridge=0.9, keel=0.88),
        Station(4.8, 22.6, 16.0, 2.85, {"body": 0.5, "pelvis": 0.5}, ridge=0.92, keel=0.9),
        Station(8.0, 23.0, 15.9, 3.05, "pelvis", ridge=0.88, keel=0.9),
        Station(10.0, 21.9, 17.4, 2.1, "pelvis", ridge=0.9, keel=0.9),
    ]), coat)

    def head(t):
        if t.z < -18.7 and t.y > 27.9:
            return "nose", 0.7 if t.n[1] > 0.5 else 0.5
        if level(t, 27.5) and t.z < -14.6:
            return "dark", 0.4   # the mouth
        if t.y < 28.4 + 0.3 * ragged(t, 1) or -18.7 <= t.z < -17.8:
            return "belly", 0.56   # its chin, and the pale ring behind its nose
        if t.strip == "top" and abs(t.x) < 1.2 or t.y > 31.3:
            return "deep", 0.66
        return "coat", 0.58
    face = along([
        Station(-19.5, 29.4, 26.9, 1.15, "head", ridge=0.9, keel=0.9),
        Station(-15.4, 30.4, 26.7, 1.4, "head", ridge=0.9, keel=0.9),
        Station(-13.8, 31.8, 26.7, 2.1, "head", ridge=0.85, keel=0.8),
        Station(-11.2, 32.2, 27.0, 2.3, "head", ridge=0.85, keel=0.8),
        Station(-9.6, 31.4, 27.8, 1.9, "head", ridge=0.85, keel=0.8)])
    a.form("head", face, head)
    eye(a, "gaze", face, (30.15, -13.2), (("nnnn", ".een", ".eg."), {"n": ("dark", 0.3), "e": ("eye", 0.25), "g": ("glint", 0.9), ".": ("coat", 0.56)}))
    flap = lambda t: ("ear", 0.5) if t.strip == "inner" and abs(t.across - 0.5) < 0.36 else ("dark", 0.6) if abs(t.x) > 5.8 else ("coat", 0.55)
    ear = leaf((1.8, 31.0, -10.6), (6.7, 33.3, -10.0), 2.3, 1.0, face=(0.15, -0.25, -1), belly=0.45, foot_wide=0.55)
    a.form("ear_r", ear, flap), a.form("ear_l", mirror(ear), flap)
    horn = lambda t: ("tip", 0.6) if t.along > (0.7 if t.strip.split(".")[0] != "beam" else 0.9) else ("antler", 0.52 + 0.1 * (t.fcol % 2) - 0.08 * (t.frow % 5 == 0))
    tine = lambda *points: forms.Branch(points, (0.55, 0.48, 0.16), steps=1)
    beam = forms.branched(forms.Branch(
        ((0, 0, 0), (1.3, 3.6, 1.9), (3.9, 7.6, 2.6), (5.2, 11.2, 0.6)), (0.9, 0.78, 0.7, 0.55, 0.18), (
            (0.07, tine((0, 0, 0), (0.7, 0.6, -2.4), (0.9, 2.8, -3.7))),
            (0.45, tine((0, 0, 0), (0.5, 0.8, -2.3), (0.3, 3.0, -3.4))),
            (0.72, tine((0, 0, 0), (2.0, 1.5, 0.7), (3.0, 4.0, 0.3)))), steps=1), holds="head", foot=(1.1, 31.6, -11.2))
    a.form("antler_r", beam, horn), a.form("antler_l", mirror(beam), horn)

    def leg(t):
        if t.y < 1.55:
            return "hoof", 0.34 if t.strip == "front" and abs(abs(t.x) - 2.3) < 0.3 else 0.52
        if t.y > 16.6 - ragged(t, 1.4):
            return upper(coat(t))
        if t.strip == "inner" or t.y < 4.0 + ragged(t, 1.6):
            return "belly", 0.5
        return "coat", 0.46 if t.strip == "back" else 0.54
    fore = standing((2.3, -6.0), [
        Ring(19.2, 0.9, 1.4, 1.5, {"body": 0.8, "front_r": 0.2}), Ring(15.6, 1.1, 1.75, 1.95, {"body": 0.35, "front_r": 0.65}, 0.1), Ring(12.6, 1.0, 1.3, 1.4, "front_r"),
        Ring(8.6, 0.78, 0.9, 0.9, "front_r"), Ring(7.2, 0.85, 1.1, 0.9, "front_bend_r"), Ring(6.0, 0.72, 0.8, 0.8, "front_low_r"), Ring(2.4, 0.68, 0.7, 0.85, "front_low_r"),
        Ring(1.55, 0.8, 1.0, 0.85, "foot_front_r"), Ring(0.0, 0.95, 1.45, 0.95, "foot_front_r")])
    hind = standing((2.3, 7.0), [
        Ring(20.4, 0.7, 1.5, 1.4, {"pelvis": 0.9, "hind_r": 0.1}, -0.3), Ring(17.0, 1.15, 2.6, 2.3, {"pelvis": 0.4, "hind_r": 0.6}), Ring(13.6, 1.1, 2.2, 1.7, "hind_r"),
        Ring(10.4, 0.88, 0.95, 1.8, "hind_r"), Ring(8.1, 0.8, -0.3, 2.45, "hind_bend_r"), Ring(6.8, 0.7, -0.35, 2.0, "hind_low_r"), Ring(2.4, 0.68, 0.0, 1.65, "hind_low_r"),
        Ring(1.55, 0.78, 0.4, 1.55, "foot_hind_r"), Ring(0.0, 0.92, 0.9, 1.6, "foot_hind_r")])
    for side, sign, one in (("r", 1, same), ("l", -1, mirror)):
        a.limb("front", side, one(fore), ((2.3 * sign, 15, -6), (2.3 * sign, 7.2, -6), (2.3 * sign, 2, -6)), (0.85, 1.0), leg)
        a.limb("hind", side, one(hind), ((2.3 * sign, 15, 7), (2.3 * sign, 8.1, 8.1), (2.3 * sign, 2, 7.8)), (0.8, 1.05), leg, back=True, parent="pelvis")
    a.form("scut", leaf((0, 21.7, 9.4), (0, 17.4, 11.0), 2.1, 1.1, face=(0, 0.3, 1), belly=0.5, blunt=0.6, hold="tail"), lambda t: ("rump" if t.strip == "back" or t.y < 18.6 else "deep", 0.6))
    a.gait = dict(walk=24, run=46, bob=0.6)
    return a


def bear():
    a = Beast("bear", {"coat": "#7b5338", "deep": "#543522", "pale": "#ac8459", "claw": "#cdbb99", "ear": "#5d4030", "eye": "#17110f", "glint": "#f6eee0", "nose": "#211a19",
                       "dark": "#332925"}, PELTS["bear"])
    a.bone("body", "root", (0, 13, 0)), a.bone("pelvis", "body", (0, 13, 4)), a.bone("neck", "body", (0, 16, -9)), a.bone("head", "neck", (0, 17, -13)), a.bone("tail", "pelvis", (0, 16, 12))

    def coat(t):
        if t.y < 9.8 + ragged(t, 2) or t.strip == "bottom":
            return "deep", 0.56
        if -13 < t.z < 1 - ragged(t, 2) and t.y > 19.8 + ragged(t, 1.8):
            return "pale", 0.46   # the sun on the hump
        if t.strip == "top" and abs(t.x) < 2.6 - ragged(t, 1):
            return "deep", 0.7
        return "coat", 0.55
    a.form("trunk", along([
        # Hardly a neck; the hump of the shoulders, the highest of it; a wide belly; a round rump.
        Station(-15.2, 20.2, 12.0, 4.0, "neck", ridge=0.9, keel=0.9),
        Station(-12.0, 21.4, 9.2, 5.2, {"neck": 0.55, "body": 0.45}, ridge=0.85, keel=0.85),
        Station(-8.8, 22.6, 7.6, 6.0, "body", ridge=0.78, keel=0.88),
        Station(-4.6, 22.4, 7.2, 6.1, "body", ridge=0.8, keel=0.9),
        Station(0.8, 20.6, 7.0, 6.2, {"body": 0.75, "pelvis": 0.25}, ridge=0.88, keel=0.92),
        Station(6.8, 20.3, 7.3, 6.3, "pelvis", ridge=0.85, keel=0.92),
        Station(10.8, 19.0, 8.2, 5.6, "pelvis", ridge=0.85, keel=0.9),
        Station(13.0, 16.4, 10.2, 4.0, "pelvis", ridge=0.9, keel=0.9),
    ]), coat)

    def head(t):
        if t.z < -22.4 and t.y > 15.1 and abs(t.x) < 1.3:
            return "nose", 0.66 if t.n[1] > 0.5 else 0.45
        if level(t, 13.5) and t.z < -18.6:
            return "dark", 0.4
        if t.z < -18.7 + ragged(t, 0.6) and t.y < 18.4:
            return "pale", 0.55
        return ("deep" if t.y < 13.8 + ragged(t, 1.4) else "coat"), 0.58
    face = along([
        Station(-23.4, 16.9, 12.9, 1.7, "head", ridge=0.85, keel=0.9),
        Station(-19.4, 17.5, 12.3, 2.3, "head", ridge=0.9),
        # A wide flat brow over a short face, the cheeks the widest of all.
        Station(-18.2, 20.6, 12.1, 3.7, "head", ridge=0.9, keel=0.9),
        Station(-15.4, 21.8, 11.8, 4.5, "head", ridge=0.85, keel=0.9),
        Station(-12.4, 21.4, 12.2, 4.2, "head", ridge=0.85, keel=0.9)])
    a.form("head", face, head)
    eye(a, "gaze", face, (18.3, -18.75), (("nnnn", ".eg.", ".ee."), {"n": ("deep", 0.35), "e": ("eye", 0.25), "g": ("glint", 0.9), ".": ("coat", 0.56)}))
    flap = lambda t: ("ear", 0.42) if t.strip == "inner" and abs(t.across - 0.5) < 0.34 and t.along < 0.85 else ("coat", 0.55)
    ear = leaf((3.4, 20.8, -14.4), (4.7, 23.6, -14.2), 3.0, 1.4, face=(0.25, 0, -1), belly=0.5, blunt=0.75, foot_wide=0.9)
    a.form("ear_r", ear, flap), a.form("ear_l", mirror(ear), flap)

    def leg(t):
        if "claw" in t.strip:
            return "claw", 0.6
        return coat(t) if t.y > 12.0 - ragged(t, 1.6) else ("deep", 0.62 if t.y > 1.6 else 0.5)
    fore = standing((3.6, -7.0), [
        Ring(16.6, 1.0, 1.7, 1.7, {"body": 0.85, "front_r": 0.15}, 0.2), Ring(11.4, 2.25, 2.9, 2.8, {"body": 0.35, "front_r": 0.65}, 0.3), Ring(8.0, 2.2, 2.5, 2.5, "front_r", 0.1),
        Ring(5.9, 2.0, 2.2, 2.1, "front_r"), Ring(5.0, 2.0, 2.25, 2.1, "front_bend_r"), Ring(4.1, 1.95, 2.15, 2.1, "front_low_r"), Ring(2.2, 2.0, 2.1, 2.1, "front_low_r"),
        Ring(1.8, 2.25, 3.0, 2.1, "foot_front_r"), Ring(0.0, 2.4, 3.4, 2.3, "foot_front_r")])
    hind = standing((3.7, 7.6), [
        Ring(16.6, 1.0, 1.8, 1.8, {"pelvis": 0.9, "hind_r": 0.1}, 0.2), Ring(11.4, 2.3, 3.4, 3.1, {"pelvis": 0.4, "hind_r": 0.6}, 0.25), Ring(8.0, 2.2, 2.8, 2.5, "hind_r", 0.1),
        Ring(5.9, 1.95, 1.9, 2.4, "hind_r"), Ring(5.0, 1.95, 1.7, 2.5, "hind_bend_r"), Ring(4.1, 1.9, 1.7, 2.4, "hind_low_r"), Ring(2.2, 1.95, 1.85, 2.4, "hind_low_r"),
        Ring(1.8, 2.2, 3.1, 2.5, "foot_hind_r"), Ring(0.0, 2.35, 3.5, 2.6, "foot_hind_r")])
    for k, x in enumerate((-1.65, -0.55, 0.55, 1.65)):
        fore += spike((3.6 + x, 0.9, -10.0), (3.6 + x, 0.02, -11.3), 0.7, 0.9, out=(0, 1, -0.4), hold="foot_front_r").named(f"claw{k}.")
    for side, sign, one in (("r", 1, same), ("l", -1, mirror)):
        a.limb("front", side, one(fore), ((3.6 * sign, 10, -7), (3.6 * sign, 5, -7), (3.6 * sign, 2, -7)), (2.0, 2.2), leg)
        a.limb("hind", side, one(hind), ((3.7 * sign, 10, 7.6), (3.7 * sign, 5, 7.9), (3.7 * sign, 2, 7.8)), (1.95, 2.2), leg, back=True, parent="pelvis")
    a.form("stub", leaf((0, 16.4, 12.2), (0, 13.8, 14.2), 2.6, 1.4, face=(0, 0.6, 1), blunt=0.7, hold="tail"), lambda t: ("deep", 0.56))
    a.gait = dict(walk=22, run=36, bob=0.6, rears=62)
    return a


def all_sculpted():
    return [wolf(), stag(), bear()]
