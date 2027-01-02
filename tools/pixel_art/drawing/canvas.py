"""The parts one over another, each on its layer, until the picture is asked for.

A layer is of one matter: a ramp of colours, and for each of its pixels a tone of it. Shade and shine move a tone along its ramp instead of mixing colours, so
that whatever is done the picture has the colours of its ramps and no other. A layer that is a `veil` has no matter: it moves the tones of all that is under it."""
import numpy as np
from PIL import Image

from .shape import Shape, Sheet


def _rgb(ramp):
    return np.array([[int(tone[k:k + 2], 16) for k in (1, 3, 5)] for tone in ramp], np.uint8)


class Layer:
    def __init__(self, sheet, name, ramp=None, within=None):
        self.sheet, self.name, self.ramp, self.within = sheet, name, ramp, within
        self.tone = np.full((sheet.high, sheet.wide), np.nan)
        self.held, self.shown = sheet.none(), True

    @property
    def shape(self):
        """Its pixels."""
        mask = ~np.isnan(self.tone)
        return Shape(mask & self.within.shape.mask) if self.within else Shape(mask)

    def _free(self, shape):
        return shape.mask & ~self.held.mask

    def paint(self, shape, tone):
        """These pixels in this tone: one for all, or a grid of them."""
        here = self._free(shape)
        self.tone[here] = np.broadcast_to(np.asarray(tone, float), self.tone.shape)[here]
        return self

    def shift(self, shape, by):
        """Darker (`by` under 0) or lighter, where it is painted already; on a veil, where anything is."""
        here = self._free(shape)
        if self.ramp is None:
            self.tone[here & np.isnan(self.tone)] = 0
        self.tone[here] += np.broadcast_to(np.asarray(by, float), self.tone.shape)[here]
        return self

    def clear(self, shape):
        """Rubbed out."""
        self.tone[self._free(shape)] = np.nan
        return self

    def hold(self, shape):
        """Nothing changes these pixels from here on."""
        self.held = self.held | shape
        return self

    def letters(self, rows, tones, at=(0, 0)):
        """Gone over by hand: a grid, each letter a tone (`tones`), `.` left as it is, `x` rubbed out."""
        for letter, tone in {**tones, "x": np.nan}.items():
            self.paint(self.sheet.drawn(rows, at, letter), tone)
        return self

    def outlined(self, dark=0, lit=1, but=None):
        """Its own edge in its two darkest tones, as the pack's items have: `lit` where the light comes from, `dark` elsewhere. `but`: where it has none."""
        shape = self.shape
        edge = shape.rim() - but if but else shape.rim()
        away = (shape.edge(1, 0) | shape.edge(0, 1)) & edge
        return self.paint(edge, lit).paint(away, dark)


class Canvas(Sheet):
    """A sheet with layers, the first at the back."""

    def __init__(self, wide=32, high=None):
        super().__init__(wide, high)
        self.layers = []

    def _add(self, layer, under):
        if any(one.name == layer.name for one in self.layers):
            raise ValueError(f"two layers named {layer.name}")
        self.layers.insert(self.layers.index(self[under]) if under else len(self.layers), layer)
        return layer

    def layer(self, name, ramp, within=None, under=None):
        """A new layer, in front, or right behind the one named `under`. `within`: a layer out of whose pixels nothing of it shows."""
        return self._add(Layer(self, name, tuple(ramp), within and self[within]), under)

    def veil(self, name, within=None, under=None):
        """A layer of shade and light alone: `shift` it."""
        return self._add(Layer(self, name, None, within and self[within]), under)

    def __getitem__(self, name):
        if isinstance(name, Layer):
            return name
        for layer in self.layers:
            if layer.name == name:
                return layer
        raise KeyError(f"no layer {name}: {', '.join(layer.name for layer in self.layers)}")

    def shaded_by(self, name, by=-2, far=1):
        """The shadow a layer throws on all that is under it, away from the light: without it parts look glued on. It goes by its full shape, so lay it last."""
        over = self[name].shape
        fallen = over
        for k in range(1, far + 1):
            fallen = fallen | over.moved(k, k) | over.moved(k - 1, k) | over.moved(k, k - 1)
        for layer in self.layers[:self.layers.index(self[name])]:
            if layer.ramp is not None:
                here = (fallen - over) & layer.shape
                layer.tone[here.mask] = np.maximum(layer.tone[here.mask] + by, 0)
        return self

    def image(self, until=None, only=None):
        """The picture; `until`: as it is once that layer is laid; `only`: of these layers alone."""
        which, tone = np.full((self.high, self.wide), -1), np.zeros((self.high, self.wide))
        for k, layer in enumerate(self.layers):
            if layer.shown and (only is None or layer.name in only):
                here = layer.shape.mask
                if layer.ramp is None:
                    tone[here] += layer.tone[here]
                else:
                    which[here], tone[here] = k, layer.tone[here]
            if layer.name == until:
                break
        out = np.zeros((self.high, self.wide, 4), np.uint8)
        for k, layer in enumerate(self.layers):
            here = which == k
            if here.any():
                # Half a tone goes up, on every machine.
                tones = np.clip(np.floor(tone[here] + 0.5), 0, len(layer.ramp) - 1).astype(int)
                out[here] = np.concatenate([_rgb(layer.ramp)[tones], np.full((len(tones), 1), 255, np.uint8)], 1)
        return Image.fromarray(out)

    def steps(self):
        """[(name, the picture once that layer is laid, that layer alone)]."""
        return [(layer.name, self.image(until=layer.name), self.image(only={layer.name})) for layer in self.layers]
