"""Drawing by parts: say what a thing is made of, and change one part without drawing the others again.

`shape`: which pixels a part covers, and what can be done with that. `paths`: curves, limbs that taper and fork, and where each pixel is on them.
`light`: how light each pixel of a part is. `matter`: what it is made of. `canvas`: the parts one over another, touched up by hand, made a picture.
`tidy`: what looks careless at this size, told and mended only when asked.

Places are pixels: (4, 29) is the middle of the fifth column and of the thirtieth row, y goes down. Tones are places in a ramp, 0 the darkest. Nothing is
blended: a pixel is in a part or is not, and has one of the colours of its ramp. The same script gives the same pixels."""
