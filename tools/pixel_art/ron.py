"""Reads the packs' RON files, as far as they go: structs, maps, lists, tuples, names with or without arguments, texts.

`(a: 1)` and `{ "a": 1 }` are dicts, `[1]` and `(1, 2)` lists, `all("stone")` is `("all", ["stone"])`, a bare name its text."""
import re

TOKEN = re.compile(r'\s+|//[^\n]*|/\*.*?\*/|(?P<raw>r(?P<h>#*)".*?"(?P=h))|(?P<text>"(?:\\.|[^"\\])*")'
                   r"|(?P<char>'(?:\\.|[^'\\])')|(?P<number>[-+]?(?:\d[\d_]*\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)"
                   r'|(?P<name>[A-Za-z_][\w]*)|(?P<sign>[()\[\]{}:,])|(?P<attribute>#!\[[^\]]*\])', re.S)
WORDS = {"true": True, "false": False, "None": None}


def tokens(text):
    at, out = 0, []
    while at < len(text):
        found = TOKEN.match(text, at)
        if not found:
            raise ValueError(f"line {text.count(chr(10), 0, at) + 1}: {text[at:at + 20]!r} is not read")
        at, kind = found.end(), found.lastgroup
        if kind == "h" or found["raw"]:
            fence = len(found["h"]) + 1
            out.append(("text", found["raw"][fence + 1:-fence]))
        elif kind == "text" or kind == "char":
            out.append(("text", re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m[1], m[1]), found[0][1:-1])))
        elif kind == "number":
            bare = found[0].replace("_", "")
            out.append(("number", float(bare) if re.search(r"[.eE]", bare) else int(bare)))
        elif kind in ("name", "sign"):
            out.append((kind, found[0]))
    return [*out, ("end", "")]


class _Reader:
    def __init__(self, text):
        self.all, self.at = tokens(text), 0

    def next(self):
        self.at += 1
        return self.all[self.at - 1]

    def sees(self, sign, ahead=0):
        return self.all[self.at + ahead] == ("sign", sign)

    def until(self, end, one):
        out = []
        while not self.sees(end):
            out.append(one())
            if not self.sees(end) and self.next() != ("sign", ","):
                raise ValueError(f"a comma is missing before {self.all[self.at - 1][1]!r}")
        self.next()
        return out

    def pair(self):
        key = self.value()
        if self.next() != ("sign", ":"):
            raise ValueError(f"{key!r}: a colon is missing")
        return key, self.value()

    def round(self):
        """What is in parentheses, the first one read."""
        if self.all[self.at][0] == "name" and self.sees(":", 1):
            return dict(self.until(")", self.pair))
        return self.until(")", self.value)

    def value(self):
        kind, what = self.next()
        if kind in ("text", "number"):
            return what
        if kind == "name":
            if self.sees("("):
                self.next()
                inside = self.round()
                return inside[0] if what == "Some" else (what, inside)
            return WORDS.get(what, what)
        if what == "(":
            return self.round()
        if what == "[":
            return self.until("]", self.value)
        if what == "{":
            return dict(self.until("}", self.pair))
        raise ValueError(f"{what!r} is not a value")


def read(text):
    reader = _Reader(text)
    found = reader.value()
    if reader.next()[0] != "end":
        raise ValueError("something follows the value")
    return found
