"""Draws the app icon at every size macOS asks for. Needs: pip install cairocffi

Usage: draw-icon.py TuckApp/TuckApp/Assets.xcassets/AppIcon.appiconset
"""
import json, math, sys
from pathlib import Path
import cairocffi as cairo

def hexc(h): return [int(h[i:i+2], 16) / 255 for i in (1, 3, 5)]

def rrect(c, x, y, w, h, r):
    c.new_sub_path()
    for cx, cy, a in ((x+w-r, y+r, -90), (x+w-r, y+h-r, 0), (x+r, y+h-r, 90), (x+r, y+r, 180)):
        c.arc(cx, cy, r, math.radians(a), math.radians(a + 90))
    c.close_path()

def draw(px):
    s = cairo.ImageSurface(cairo.FORMAT_ARGB32, px, px)
    c = cairo.Context(s); c.scale(px / 1024, px / 1024)
    small = px <= 32
    # soft shadow under the tile
    for i in range(12):
        c.set_source_rgba(0, 0, 0, 0.022); rrect(c, 100 - i, 108 - i, 824 + 2*i, 824 + 2*i, 185 + i); c.fill()
    rrect(c, 100, 100, 824, 824, 185); c.clip()
    g = cairo.LinearGradient(0, 100, 0, 924)
    g.add_color_stop_rgb(0, *hexc('#2c5650')); g.add_color_stop_rgb(1, *hexc('#16302d'))
    c.set_source(g); c.paint()
    if not small:
        for r, col in ((400, '#2a534d'), (300, '#33605a'), (205, '#3f6f68')):
            c.arc(512, 440, r, 0, 2*math.pi); c.set_source_rgba(*hexc(col), .75); c.fill()
    # two sheets going into the pocket
    if not small:
        c.save(); c.translate(560, 420); c.rotate(math.radians(9)); rrect(c, -150, -190, 300, 480, 30)
        c.set_source_rgb(*hexc('#a9c9bf')); c.fill(); c.restore()
    x, y, w = (342, 226, 340) if not small else (312, 210, 400)
    fold = 92 if not small else 130
    c.new_path(); c.move_to(x+34, y); c.line_to(x+w-fold, y); c.line_to(x+w, y+fold); c.line_to(x+w, 760); c.line_to(x, 760); c.line_to(x, y+34)
    c.arc(x+34, y+34, 34, math.pi, 1.5*math.pi); c.close_path(); c.set_source_rgb(*hexc('#f5f1e8')); c.fill()
    c.move_to(x+w-fold, y); c.line_to(x+w-fold, y+fold-18); c.curve_to(x+w-fold, y+fold-8, x+w-fold+8, y+fold, x+w-fold+18, y+fold); c.line_to(x+w, y+fold); c.close_path()
    c.set_source_rgb(*hexc('#cfc8b8')); c.fill()
    if not small:
        c.set_source_rgb(*hexc('#c3cfc9')); c.set_line_width(20); c.set_line_cap(cairo.LINE_CAP_ROUND)
        for yy, x2 in ((372, 612), (432, 612), (492, 540)):
            c.move_to(412, yy); c.line_to(x2, yy); c.stroke()
    # pocket: shadow on the sheets, then the front with a thumb notch
    def pocket(dy):
        t = 566 + dy
        c.new_path(); c.move_to(100, t); c.line_to(372, t); c.curve_to(420, t, 424, t+78, 512, t+78); c.curve_to(600, t+78, 604, t, 652, t)
        c.line_to(924, t); c.line_to(924, 924); c.line_to(100, 924); c.close_path()
    if not small:
        for i in range(10):
            pocket(-2 * i); c.set_source_rgba(0, 0, 0, .03); c.fill()
    pocket(0)
    g = cairo.LinearGradient(0, 566, 0, 924)
    g.add_color_stop_rgb(0, *hexc('#4d8279' if not small else '#5b9489')); g.add_color_stop_rgb(1, *hexc('#2d5a53'))
    c.set_source(g); c.fill()
    if not small:
        c.save(); pocket(0); c.clip(); c.new_path(); c.move_to(100, 566); c.line_to(372, 566); c.curve_to(420, 566, 424, 644, 512, 644); c.curve_to(600, 644, 604, 566, 652, 566); c.line_to(924, 566); c.set_source_rgba(1, 1, 1, .28); c.set_line_width(8); c.stroke(); c.restore()
    return s

out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
images = []
for pt in (16, 32, 128, 256, 512):
    for scale in (1, 2):
        name = f'icon_{pt}x{pt}{"@2x" if scale == 2 else ""}.png'
        draw(pt * scale).write_to_png(str(out / name))
        images.append({'idiom': 'mac', 'size': f'{pt}x{pt}', 'scale': f'{scale}x', 'filename': name})
(out / 'Contents.json').write_text(json.dumps({'images': images, 'info': {'author': 'xcode', 'version': 1}}, indent=2) + '\n')
# preview on light and dark, at dock and list sizes
p = cairo.ImageSurface(cairo.FORMAT_ARGB32, 1100, 560); c = cairo.Context(p)
c.set_source_rgb(.95, .95, .96); c.paint(); c.rectangle(550, 0, 550, 560); c.set_source_rgb(.11, .12, .12); c.fill()
for ox in (0, 550):
    for px, x, y in ((360, 20, 90), (128, 395, 100), (64, 425, 260), (32, 440, 350), (16, 448, 410)):
        c.set_source_surface(draw(px), ox + x, y); c.paint()
p.write_to_png('/tmp/icon-preview.png')
