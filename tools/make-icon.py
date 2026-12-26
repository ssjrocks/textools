#!/usr/bin/env python3
"""Draw the program icon (needs Pillow). Lines of text, the last one being turned into order."""
from PIL import Image, ImageDraw
import os
S = 1024
im = Image.new('RGBA', (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(im)
d.rounded_rectangle((48, 48, S - 48, S - 48), 210, fill='#1f6f8b')
# ragged lines above, sorted ones below
y = 226
for w, c in [(470, '#a9d3e0'), (250, '#a9d3e0'), (380, '#a9d3e0')]:
    d.rounded_rectangle((212, y, 212 + w, y + 62), 31, fill=c)
    y += 108
y += 28
for w in (240, 420, 600):
    d.rounded_rectangle((212, y, 212 + w, y + 62), 31, fill='#ffffff')
    y += 108
root = os.path.join(os.path.dirname(__file__), '..', 'app', 'res')
im.resize((256, 256), Image.LANCZOS).save(os.path.join(root, 'textools.png'))
im.save(os.path.join(root, 'textools.ico'), sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])


def small(name, colour, *lines):
    """A little line drawing on a 16 grid, in normal and double size."""
    for scale, tail in ((1, ''), (2, '@2x')):
        k = 16 * scale
        big = Image.new('RGBA', (k * 8, k * 8), (0, 0, 0, 0))
        g = ImageDraw.Draw(big)
        u = scale * 8
        for line in lines:
            pts = [(x * u, y * u) for x, y in line]
            g.line(pts, fill=colour, width=int(1.7 * u), joint='curve')
            for x, y in (pts[0], pts[-1]):
                r = 0.85 * u
                g.ellipse((x - r, y - r, x + r, y + r), fill=colour)
        big.resize((k, k), Image.LANCZOS).save(os.path.join(root, name + tail + '.png'))


grey = '#7a8894'
small('down', grey, [(4, 6), (8, 10), (12, 6)])
small('up', grey, [(4, 10), (8, 6), (12, 10)])
small('close', grey, [(4.5, 4.5), (11.5, 11.5)], [(11.5, 4.5), (4.5, 11.5)])
small('check-light', '#ffffff', [(3.5, 8.5), (6.7, 11.5), (12.5, 4.8)])
small('check-dark', '#0b1418', [(3.5, 8.5), (6.7, 11.5), (12.5, 4.8)])
