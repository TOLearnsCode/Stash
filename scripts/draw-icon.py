"""Draws the app icon at every size macOS asks for.

Needs: pip install cairocffi numpy pillow
Usage: draw-icon.py TuckApp/TuckApp/Assets.xcassets/AppIcon.appiconset
"""
import json, math, sys
from pathlib import Path
import cairocffi as cairo
import numpy as np
from PIL import Image, ImageFilter

hexc = lambda h: [int(h[i:i+2], 16) / 255 for i in (1, 3, 5)]

def rrect(c, x, y, w, h, r):
    c.new_sub_path()
    for cx, cy, a in ((x+w-r, y+r, -90), (x+w-r, y+h-r, 0), (x+r, y+h-r, 90), (x+r, y+r, 180)):
        c.arc(cx, cy, r, math.radians(a), math.radians(a+90))
    c.close_path()

def grad(stops, x0=0, y0=0, x1=0, y1=1024):
    g = cairo.LinearGradient(x0, y0, x1, y1)
    for t, h, *a in stops: g.add_color_stop_rgba(t, *hexc(h), a[0] if a else 1)
    return g

class Icon:
    def __init__(self, px):
        self.px, self.im = px, Image.new('RGBA', (px, px))
    def layer(self, fn):
        s = cairo.ImageSurface(cairo.FORMAT_ARGB32, self.px, self.px); c = cairo.Context(s); c.scale(self.px/1024, self.px/1024)
        fn(c); s.flush()
        a = np.frombuffer(bytes(s.get_data()), np.uint8).reshape(self.px, self.px, 4).copy()
        rgb, al = a[..., 2::-1].astype(np.uint16), a[..., 3:].astype(np.uint16)
        rgb = np.where(al > 0, np.minimum(255, rgb*255 // np.maximum(al, 1)), 0)
        return Image.fromarray(np.dstack([rgb, al]).astype(np.uint8), 'RGBA')
    def add(self, fn, clip=None):
        l = self.layer(fn)
        if clip: l.putalpha(Image.fromarray((np.asarray(l.getchannel('A'), np.uint16) * np.asarray(self.layer(clip).getchannel('A')) // 255).astype(np.uint8)))
        self.im.alpha_composite(l)
    def shadow(self, shape, blur, dx=0, dy=0, a=.35, color='#04110f', clip=None):
        def moved(c): c.translate(dx, dy); shape(c); c.set_source_rgba(*hexc(color), a); c.fill()
        l = self.layer(moved).filter(ImageFilter.GaussianBlur(blur*self.px/1024))
        if clip: l.putalpha(Image.fromarray((np.asarray(l.getchannel('A'), np.uint16) * np.asarray(self.layer(clip).getchannel('A')) // 255).astype(np.uint8)))
        self.im.alpha_composite(l)

def paint(shape, src):
    def f(c):
        shape(c); c.set_source(src) if not isinstance(src, str) else c.set_source_rgb(*hexc(src)); c.fill()
    return f
def line(shape, col, w, a=1):
    def f(c): shape(c); c.set_source_rgba(*hexc(col), a); c.set_line_width(w); c.set_line_cap(cairo.LINE_CAP_ROUND); c.stroke()
    return f

SQ = lambda c: rrect(c, 100, 100, 824, 824, 186)
def full(c):  # clip helper: solid tile
    SQ(c); c.set_source_rgb(1, 1, 1); c.fill()

def base(px, stops):
    i = Icon(px); i.shadow(SQ, 14, dy=12, a=.30, color='#000000'); i.add(paint(SQ, grad(stops, y0=100, y1=924))); return i
def rim(i, a=.35):
    def f(c):
        rrect(c, 103, 103, 818, 818, 183); c.set_source(grad([(0, '#ffffff', a), (.35, '#ffffff', a*.15), (1, '#ffffff', a*.12)], y0=100, y1=924)); c.set_line_width(6); c.stroke()
    i.add(f)

def sheet(cx, cy, w, h, deg, r=30, fold=0):
    def f(c):
        c.save(); c.translate(cx, cy); c.rotate(math.radians(deg)); x, y = -w/2, -h/2
        if not fold: rrect(c, x, y, w, h, r)
        else:
            c.new_sub_path(); c.arc(x+r, y+r, r, math.pi, 1.5*math.pi); c.line_to(x+w-fold-8, y); c.curve_to(x+w-fold+4, y, x+w-fold+8, y+4, x+w-fold+16, y+12)
            c.line_to(x+w-12, y+fold-16); c.curve_to(x+w-4, y+fold-8, x+w, y+fold-4, x+w, y+fold+8); c.line_to(x+w, y+h-r); c.arc(x+w-r, y+h-r, r, 0, .5*math.pi); c.arc(x+r, y+h-r, r, .5*math.pi, math.pi); c.close_path()
        c.restore()
    return f

def pocket(px):
    small = px <= 32
    i = base(px, [(0, '#1f423d'), (1, '#0f2422')])
    if not small:  # light falling into the pocket from above
        def glow(c):
            g = cairo.RadialGradient(512, 300, 20, 512, 340, 470); g.add_color_stop_rgba(0, *hexc('#6fb0a2'), .60); g.add_color_stop_rgba(1, *hexc('#6fb0a2'), 0); SQ(c); c.set_source(g); c.fill()
        i.add(glow)
        photo = sheet(380, 470, 300, 430, -11)
        i.shadow(photo, 16, dy=12, a=.40, clip=full); i.add(paint(photo, grad([(0, '#b9dccf'), (1, '#86b8a9')], y0=250, y1=640)))
        def view(c):  # a little landscape on the photo
            c.translate(380, 470); c.rotate(math.radians(-11)); rrect(c, -124, -189, 248, 300, 16); c.clip()
            c.set_source(grad([(0, '#e9f3ec'), (1, '#c4e0d5')], y0=-189, y1=60)); c.paint()
            c.arc(-52, -112, 30, 0, 7); c.set_source_rgb(*hexc('#f2c879')); c.fill()
            c.move_to(-140, 60); c.line_to(-50, -44); c.line_to(16, 30); c.line_to(66, -20); c.line_to(140, 60); c.line_to(140, 120); c.line_to(-140, 120); c.close_path(); c.set_source_rgb(*hexc('#4b8578')); c.fill()
        i.add(view)
        mint = sheet(668, 480, 290, 430, 10)
        i.shadow(mint, 16, dy=12, a=.35, clip=full); i.add(paint(mint, grad([(0, '#8fc3b4'), (1, '#5f9a8b')], y0=250, y1=640)))
    w, h, cy, fold = (340, 540, 486, 96) if not small else (420, 560, 480, 130)
    doc = sheet(520, cy, w, h, 0, 34, fold)
    if not small: i.shadow(doc, 20, dy=14, a=.42, clip=full)
    i.add(paint(doc, grad([(0, '#fffdf8'), (1, '#ebe3d3')], y0=210, y1=640)))
    x2, y1 = 520+w/2, cy-h/2
    def corner(c):
        c.move_to(x2-fold+2, y1+2); c.line_to(x2-fold+2, y1+fold-30); c.curve_to(x2-fold+2, y1+fold-8, x2-fold+10, y1+fold, x2-fold+32, y1+fold); c.line_to(x2-2, y1+fold); c.close_path()
    if not small: i.shadow(corner, 7, dx=-4, dy=7, a=.22, clip=lambda c: (doc(c), c.set_source_rgb(1, 1, 1), c.fill()))
    i.add(paint(corner, grad([(0, '#ddd3be'), (1, '#f6f0e3')], x2-fold, y1+fold, x2, y1) ))
    if not small:
        def text(c):
            c.set_line_cap(cairo.LINE_CAP_ROUND); c.set_line_width(20)
            for yy, xe, col in ((352, 560, '#4f897d'), (412, 628, '#c5d0ca'), (468, 628, '#c5d0ca'), (524, 590, '#c5d0ca')): c.move_to(412, yy); c.line_to(xe, yy); c.set_source_rgb(*hexc(col)); c.stroke()
        i.add(text)
    # front of the pocket: one wide, gentle curve
    def edge(c, dy=0): c.move_to(100, 560+dy); c.curve_to(300, 560+dy, 330, 640+dy, 512, 640+dy); c.curve_to(694, 640+dy, 724, 560+dy, 924, 560+dy)
    def front(c): c.new_path(); edge(c); c.line_to(924, 930); c.line_to(100, 930); c.close_path()
    if not small: i.shadow(front, 22, dy=-16, a=.60, clip=full)
    i.add(paint(front, grad([(0, '#5a988b'), (.45, '#3d7166'), (1, '#27504a')], y0=560, y1=924)), clip=full)
    if not small:
        i.add(line(lambda c: edge(c, 5), '#b8e2d5', 9, .75), clip=full)
        def stitch(c): c.set_dash([30, 22]); edge(c, 52); c.set_source_rgba(*hexc('#cfeadf'), .55); c.set_line_width(8); c.set_line_cap(cairo.LINE_CAP_ROUND); c.stroke()
        i.add(stitch, clip=full); rim(i)
    return i.im

if __name__ == '__main__':
    out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
    images = []
    for pt in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            name = f'icon_{pt}x{pt}{"@2x" if scale == 2 else ""}.png'
            pocket(pt * scale).save(out / name)
            images.append({'idiom': 'mac', 'size': f'{pt}x{pt}', 'scale': f'{scale}x', 'filename': name})
    (out / 'Contents.json').write_text(json.dumps({'images': images, 'info': {'author': 'xcode', 'version': 1}}, indent=2) + '\n')
