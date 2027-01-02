"""How the described animals go: the animator's file. `goes`: the animal it goes as (`animation/behaviors.py`, `MANNERS`); `speeds`: blocks a second, walking and running, those of its body once
it has one; `strikes`: of `blows.py`. What is not said is as in its build."""

# The animal each build of `modeller.LIKE` goes as, and those whose hind legs fold at a knee, forward, and not at a hock.
GOES = {"dog": "fox", "cat": "lynx", "deer": "doe", "horse": "horse", "ox": "cow", "boar": "boar", "bear": "bear", "elephant": "elephant"}
KNEELS = {"elephant"}

WAYS = {
    "tiger": dict(strikes=("bite",)),
    "lion": dict(strikes=("bite",)),
    "hyena": dict(strikes=("bite",)),
    "bison": dict(strikes=("ram",)),
    "mammoth": dict(speeds=(1.5, 4.4), strikes=("ram", "stomp")),
    "wapiti": dict(strikes=("ram",)),
    "spinewolf": dict(strikes=("bite",)),
}
