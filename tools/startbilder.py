"""Zeichnet die Start-, Wartungs- und Tschüss-Bilder der ZePoBox nach ui/bilder/<szene>.svg (800 × 480).

Aufruf im Projektordner:  python tools/startbilder.py
Eigene Szenen mit einer eigenen Figur („Zepo“, ein kleines Radio), im gleichen kindlichen Stil wie die der MuPiBox.

Jede Datei enthält alle drei Fassungen: Teile zwischen <!--start-->, <!--wartung--> oder <!--tschuess--> und <!--/-->
gelten nur für diese Fassung, alles andere für alle (src/bilder.rs wählt aus und schreibt den Namen der Box hinein).
Die erste Zeile sagt, wie die Szene heißt und wo der Text steht. Rechts oben (x 320–790, y 25–215) bleibt Platz dafür.
"""
import math
import random
from pathlib import Path

ZIEL = Path(__file__).resolve().parent.parent / 'ui' / 'bilder'
DUNKEL, CREME = '#2B2A3D', '#FFF8E8'


# ---------- einfache Formen
def n(x):
    return f'{x:.1f}'.rstrip('0').rstrip('.')


def r(x, y, w, h, f, rx=0, extra=''):
    return f'<rect x="{n(x)}" y="{n(y)}" width="{n(w)}" height="{n(h)}" fill="{f}"' + (f' rx="{n(rx)}"' if rx else '') + (f' {extra}' if extra else '') + '/>'


def c(x, y, rad, f, extra=''):
    return f'<circle cx="{n(x)}" cy="{n(y)}" r="{n(rad)}" fill="{f}"' + (f' {extra}' if extra else '') + '/>'


def e(x, y, rx, ry, f, extra=''):
    return f'<ellipse cx="{n(x)}" cy="{n(y)}" rx="{n(rx)}" ry="{n(ry)}" fill="{f}"' + (f' {extra}' if extra else '') + '/>'


def p(d, f='none', extra=''):
    return f'<path d="{d}" fill="{f}"' + (f' {extra}' if extra else '') + '/>'


def li(d, f, w, extra=''):
    return p(d, 'none', f'stroke="{f}" stroke-width="{n(w)}" stroke-linecap="round" stroke-linejoin="round"' + (f' {extra}' if extra else ''))


def g(inhalt, x=0, y=0, s=1, dreh=0, extra=''):
    t = f'translate({n(x)} {n(y)})' + (f' rotate({n(dreh)})' if dreh else '') + (f' scale({s})' if s != 1 else '')
    return f'<g transform="{t}"' + (f' {extra}' if extra else '') + f'>{inhalt}</g>'


def poly(punkte, f, extra=''):
    return f'<polygon points="{" ".join(f"{n(x)},{n(y)}" for x, y in punkte)}" fill="{f}"' + (f' {extra}' if extra else '') + '/>'


def stern(x, y, rad, f, spitzen=5, innen=.45):
    return poly([(x + (rad if i % 2 == 0 else rad * innen) * math.sin(i * math.pi / spitzen), y - (rad if i % 2 == 0 else rad * innen) * math.cos(i * math.pi / spitzen)) for i in range(2 * spitzen)], f, f'stroke="{f}" stroke-width="{n(rad * .22)}" stroke-linejoin="round"')


# ---------- wiederkehrende Dinge
def wolke(x, y, s=1, f='#FFFFFF', extra=''):
    return g(c(0, 0, 22, f) + c(28, -12, 27, f) + c(58, -2, 20, f) + r(-22, -2, 100, 24, f, 12), x, y, s, extra=extra)


def note(x, y, f, s=1, dreh=0):
    return g(e(0, 0, 9, 7, f, 'transform="rotate(-20)"') + li('M7,-2V-34Q10,-26 20,-22', f, 5), x, y, s, dreh)


def noten(liste):
    return ''.join(note(*t) for t in liste)


def huegel(y, hoch, f, wellen=2, versatz=0.0):
    d = f'M0,480V{n(y)}'
    b = 800 / wellen
    for i in range(wellen):
        x = i * b
        h = hoch * (1 if (i % 2 == 0) else .45) + versatz
        d += f'C{n(x + b * .3)},{n(y - h)} {n(x + b * .7)},{n(y - h)} {n(x + b)},{n(y)}'
    return p(d + 'V480Z', f)


def baum(x, y, s=1, f='#5DAE61', hell='#7CC47A', stamm='#8A5A3B'):
    return g(r(-7, -50, 14, 52, stamm, 4) + c(0, -78, 36, f) + c(-24, -58, 24, f) + c(25, -58, 25, f) + c(-8, -86, 18, hell), x, y, s)


def tanne(x, y, s=1, f='#2F7A5A', schnee=''):
    t = r(-6, -14, 12, 16, '#7A4F35', 3)
    for i, (b, oben) in enumerate([(38, -60), (31, -86), (23, -110)]):
        unten = oben + 48
        t += poly([(-b, unten), (0, oben), (b, unten)], f, f'stroke="{f}" stroke-width="6" stroke-linejoin="round"')
        if schnee:
            t += poly([(-b * .42, oben + 20), (0, oben), (b * .42, oben + 20)], schnee, f'stroke="{schnee}" stroke-width="5" stroke-linejoin="round"')
    return g(t, x, y, s)


def blume(x, y, f, s=1, mitte='#FFD45C', hoch=34):
    t = li(f'M0,0V{-hoch}', '#4C9A55', 5) + e(9, -hoch * .4, 9, 4, '#4C9A55', 'transform="rotate(-28)"')
    t += ''.join(c(11 * math.cos(a), -hoch + 11 * math.sin(a), 7.5, f) for a in [i * math.tau / 6 for i in range(6)])
    return g(t + c(0, -hoch, 7, mitte), x, y, s)


def pilz(x, y, s=1, f='#E4574C'):
    return g(r(-9, -26, 18, 28, '#FFF3DD', 8) + p('M-30,-24C-30,-58 30,-58 30,-24C30,-17 -30,-17 -30,-24Z', f) + c(-13, -36, 5, '#FFF') + c(6, -42, 6, '#FFF') + c(19, -30, 4, '#FFF'), x, y, s)


def sterne(anzahl, saat, bis=260, f='#FFF6C9'):
    z = random.Random(saat)
    return ''.join(c(z.uniform(5, 795), z.uniform(5, bis), z.choice([1.4, 1.8, 2.4]), f, f'opacity="{z.choice([".5", ".7", ".95"])}"') for _ in range(anzahl))


def sonne(x, y, rad, f='#FFD45C', strahlen='#FFC23C'):
    t = ''.join(li(f'M{n((rad + 11) * math.cos(a))},{n((rad + 11) * math.sin(a))}L{n((rad + 24) * math.cos(a))},{n((rad + 24) * math.sin(a))}', strahlen, 7) for a in [i * math.tau / 12 for i in range(12)])
    return g(t + c(0, 0, rad, f), x, y)


def vogel(x, y, f=DUNKEL, s=1):
    return g(li('M-14,-4Q-7,-12 0,0Q7,-12 14,-4', f, 3.5), x, y, s)


def rad(x, y, gr, reifen='#3A3A4C', felge='#FFD45C'):
    return c(x, y, gr, reifen) + c(x, y, gr * .55, felge) + c(x, y, gr * .2, reifen)


def zahnrad(x, y, gr, f, loch):
    t = ''.join(g(r(-gr * .2, -gr * 1.28, gr * .4, gr * .5, f, gr * .08), dreh=i * 45) for i in range(8))
    return g(t + c(0, 0, gr, f) + c(0, 0, gr * .42, loch), x, y)


# ---------- Zepo: ein kleines Radio mit Gesicht, Henkel, Antenne, Armen und Beinen (Füße bei 0,0, etwa 230 hoch)
KOERPER, SCHATTEN, GLIED, GLIED2 = '#F7A93B', '#E38E22', '#2F7F8C', '#246672'
ARME = {
    # (linker Arm, linke Hand, rechter Arm, rechte Hand)
    'hoch': ('M-70,-110Q-104,-126 -106,-166', (-106, -170), 'M70,-110Q104,-126 106,-166', (106, -170)),
    'winken': ('M-70,-100Q-100,-84 -96,-56', (-96, -52), 'M70,-112Q108,-128 104,-172', (104, -176)),
    'runter': ('M-70,-100Q-98,-84 -92,-54', (-92, -50), 'M70,-100Q98,-84 92,-54', (92, -50)),
    'vorn': ('M-70,-100Q-100,-84 -96,-56', (-96, -52), 'M70,-98Q100,-92 122,-104', (126, -106)),
    'halten': ('M-70,-98Q-94,-74 -60,-58', (-55, -58), 'M70,-98Q94,-74 60,-58', (55, -58)),
}


def zepo(art, arme='winken', hut='', beine=True, extra_hinten='', extra_vorn=''):
    """art: start, wartung (Helm und Schraubenschlüssel) oder tschuess (Schlafmütze, Augen zu)"""
    if art == 'wartung':
        arme = 'winken'
    la, lh, ra, rh = ARME[arme]
    t = extra_hinten if art == 'start' else ''
    if beine:
        t += li('M-30,-40V-14', GLIED, 15) + li('M30,-40V-14', GLIED, 15)
        t += p('M-52,0C-54,-18 -20,-22 -18,0Z', '#D9503F') + p('M52,0C54,-18 20,-22 18,0Z', '#D9503F')
        t += r(-53, -5, 36, 6, '#FFF', 3) + r(17, -5, 36, 6, '#FFF', 3)
    # Henkel und Antenne
    t += li('M-44,-172V-184Q-44,-196 -32,-196H32Q44,-196 44,-184V-172', GLIED, 11)
    if art != 'wartung':
        t += li('M56,-168L78,-214', GLIED2, 5) + c(79, -217, 8, '#D9503F')
    t += li(la, GLIED, 14) + li(ra, GLIED, 14)
    # Gehäuse
    t += r(-78, -176, 156, 140, KOERPER, 34)
    t += p('M-78,-90V-142A34,34 0 0 1 -44,-176H-36C-64,-160 -66,-70 -36,-36H-44A34,34 0 0 1 -78,-70Z', SCHATTEN, 'opacity=".45"')
    # Gesicht: helles Feld mit Augen, Backen, Mund
    t += r(-60, -162, 120, 74, CREME, 28)
    if art == 'tschuess':
        t += li('M-36,-128Q-26,-118 -16,-128', DUNKEL, 5) + li('M16,-128Q26,-118 36,-128', DUNKEL, 5)
        t += li('M-8,-110Q0,-103 8,-110', DUNKEL, 4.5)
    else:
        for x in (-26, 26):
            t += e(x, -128, 9.5, 12, DUNKEL) + c(x + 3, -133, 3.6, '#FFF')
        t += p('M-14,-114Q0,-92 14,-114Z', '#C23B4A', f'stroke="{DUNKEL}" stroke-width="3.5" stroke-linejoin="round"')
    t += e(-45, -112, 8, 5.5, '#FF9E9E') + e(45, -112, 8, 5.5, '#FF9E9E')
    # Lautsprecher und Knöpfe
    t += c(-34, -62, 17, GLIED2) + c(-34, -62, 11, '#8FD0D3') + c(-34, -62, 4.5, GLIED2)
    t += r(-4, -74, 54, 9, SCHATTEN, 4.5) + r(-4, -58, 34, 9, SCHATTEN, 4.5) + c(43, -53.5, 6, '#D9503F')
    t += c(*lh, 11, GLIED) + c(*rh, 11, GLIED)
    if art == 'wartung':
        # Helm, Schraubenschlüssel in der Hand
        t += p('M-62,-172C-62,-236 62,-236 62,-172Z', '#4E8FE0') + r(-11, -224, 22, 52, '#7DB2F2', 9) + r(-80, -180, 160, 15, '#3A74BF', 7.5)
        t += g(li('M0,34V-14', '#B9C2D0', 12) + p('M-19,-44A21,21 0 1 0 19,-44L10,-44L8,-26H-8L-10,-44Z', '#B9C2D0'), rh[0], rh[1], .95, 14) + c(*rh, 11, GLIED)
    elif art == 'tschuess':
        t += p('M-58,-172C-52,-226 -6,-250 48,-236C82,-228 98,-200 94,-172C84,-196 66,-200 52,-196C58,-188 60,-180 60,-172Z', '#6A6FC1')
        t += stern(-14, -206, 7, '#FFE08A') + stern(20, -216, 5.5, '#FFE08A') + r(-68, -182, 136, 18, CREME, 9) + c(94, -168, 12, CREME)
    else:
        t += hut + extra_vorn
    return t


def figur(x, y, s=1, dreh=0, arme='winken', hut='', schatten='#000', beine=True, hinten='', vorn=''):
    t = e(x, y + 1, 86 * s, 10 * s, schatten, 'opacity=".16"') if schatten else ''
    for art in ('start', 'wartung', 'tschuess'):
        zz = ''
        if art == 'tschuess':
            zz = ''.join(g(li('M0,0H11L0,14H11', '#FFFFFF', 4.5) , x + dx * s, y + dy * s, gr) for dx, dy, gr in [(-104, -196, .9), (-122, -226, 1.2)])
        if art == 'wartung':
            zz = zahnrad(x - 112 * s, y - 196 * s, 17 * s, '#B9C2D0', '#FFFFFF') + zahnrad(x - 90 * s, y - 158 * s, 10.5 * s, '#F27A4B', '#FFFFFF')
        t += f'<!--{art}-->' + zz + g(zepo(art, arme, hut, beine, hinten, vorn), x, y, s, dreh) + '<!--/-->'
    return t


# ---------- Hüte und Kostüme (auf Kopfhöhe -176)
def partyhut():
    return poly([(-34, -170), (0, -246), (34, -170)], '#E85D8A', 'stroke="#E85D8A" stroke-width="6" stroke-linejoin="round"') + li('M-24,-192L22,-200M-14,-214L12,-220', '#FFE08A', 6) + c(0, -250, 10, '#FFE08A')


def piratenhut():
    return p('M-92,-172C-70,-196 -58,-236 0,-236C58,-236 70,-196 92,-172C60,-184 -60,-184 -92,-172Z', '#33324A') + c(0, -207, 11, '#FFF') + r(-6, -201, 12, 9, '#FFF', 3) + c(-4, -208, 2.6, '#33324A') + c(4, -208, 2.6, '#33324A') + li('M-86,-174C-50,-188 50,-188 86,-174', '#FFD45C', 5)


def zylinder():
    return r(-44, -236, 88, 62, '#33324A', 8) + r(-44, -194, 88, 14, '#D9503F') + r(-68, -182, 136, 13, '#33324A', 6)


def strohhut():
    return p('M-46,-178C-46,-226 46,-226 46,-178Z', '#F3D27A') + p('M-46,-182C-46,-190 46,-190 46,-182V-174H-46Z', '#D9503F') + e(0, -174, 92, 11, '#F3D27A')


def zauberhut():
    return p('M-48,-176L10,-262Q26,-268 34,-248L48,-176Z', '#6C4FB3', 'stroke="#6C4FB3" stroke-width="6" stroke-linejoin="round"') + e(0, -174, 84, 12, '#573D99') + stern(-4, -206, 9, '#FFE08A') + stern(20, -230, 6, '#FFE08A')


def muetze(f='#D9503F', rand='#FFF'):
    return p('M-60,-172C-60,-232 60,-232 60,-172Z', f) + r(-70, -184, 140, 20, rand, 10) + c(0, -222, 14, rand)


def krone():
    return poly([(-46, -170), (-52, -216), (-24, -194), (0, -226), (24, -194), (52, -216), (46, -170)], '#FFD45C', 'stroke="#FFD45C" stroke-width="7" stroke-linejoin="round"') + c(0, -186, 6, '#D9503F') + c(-28, -184, 5, '#3F93D6') + c(28, -184, 5, '#3F93D6')


def feuerhelm():
    return p('M-60,-172C-60,-236 60,-236 60,-172Z', '#D9382F') + r(-9, -230, 18, 56, '#B52B26', 8) + r(-86, -182, 172, 14, '#B52B26', 7) + p('M-17,-206H17V-190Q0,-172 -17,-190Z', '#FFD45C')


def fliegerbrille():
    return p('M-66,-164C-66,-216 66,-216 66,-164Z', '#8A5A3B') + r(-66, -186, 132, 11, '#5E3B26', 5) + c(-24, -181, 17, '#5E3B26') + c(24, -181, 17, '#5E3B26') + c(-24, -181, 11, '#A9E0F2') + c(24, -181, 11, '#A9E0F2')


def sonnenbrille():
    return r(-46, -144, 40, 27, DUNKEL, 11) + r(6, -144, 40, 27, DUNKEL, 11) + li('M-8,-134H8', DUNKEL, 5) + li('M-38,-136L-30,-138M14,-136L22,-138', '#FFFFFF', 3.5, 'opacity=".7"')


def blaetterkranz():
    return ''.join(e(x, y, 17, 8, f, f'transform="rotate({d} {x} {y})"') for x, y, d, f in [(-52, -178, -40, '#3F9B56'), (-28, -190, -15, '#64BB6A'), (0, -194, 0, '#3F9B56'), (28, -190, 15, '#64BB6A'), (52, -178, 40, '#3F9B56')]) + c(-14, -194, 8, '#F27A9B') + c(18, -194, 7, '#FFD45C')


def ohrenschuetzer():
    return li('M-74,-140C-74,-226 74,-226 74,-140', '#D9503F', 9) + c(-78, -134, 18, '#F27A6B') + c(78, -134, 18, '#F27A6B')


def schal(f='#D9503F', f2='#FFF'):
    return r(-76, -92, 152, 18, f, 9) + r(30, -84, 22, 44, f, 8) + r(30, -56, 22, 8, f2)


# ---------- Szenen
SZENEN = []


def szene(kennung, name, inhalt, schrift='#FFFFFF', rand='#2B2A3D', grund='#9BD8EE', x=555, y=112, breite=450):
    SZENEN.append((kennung, name, inhalt, schrift, rand, grund, x, y, breite))


def himmel(oben, unten):
    return f'<defs><linearGradient id="h" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{oben}"/><stop offset="1" stop-color="{unten}"/></linearGradient></defs>' + r(0, 0, 800, 480, 'url(#h)')


def bauernhof():
    t = himmel('#8FD3F0', '#DDF3F4') + sonne(70, 66, 32) + wolke(180, 60, .8) + huegel(350, 70, '#A5D77E', 2) + huegel(385, 34, '#86C566', 3)
    # Scheune
    t += r(430, 262, 150, 118, '#D9503F') + poly([(414, 268), (440, 226), (505, 204), (570, 226), (596, 268)], '#A83A30') + r(476, 306, 58, 74, '#FFF4DE', 3) + li('M478,308L532,378M532,308L478,378', '#D9503F', 5) + c(505, 250, 14, '#FFF4DE')
    t += r(590, 240, 46, 140, '#C9D3DC', 5) + p('M590,244C590,206 636,206 636,244Z', '#98A7B5') + ''.join(r(590, y, 46, 4, '#AEBBC7') for y in (270, 300, 330))
    # Traktor
    t += g(r(-52, -70, 84, 34, '#4DA35B', 8) + r(-50, -112, 46, 46, '#4DA35B', 8) + r(-43, -104, 32, 26, '#D8F2F5', 5) + r(16, -96, 8, 30, '#3A3A4C', 3) + c(20, -112, 7, '#FFF', 'opacity=".8"') + c(28, -128, 9, '#FFF', 'opacity=".6"') + rad(-30, -30, 32) + rad(28, -20, 21), 712, 424)
    t += ''.join(li(f'M{x},404V384M{x + 26},404V384M{x - 6},390H{x + 36}', '#C98F55', 6) for x in (330, 372))
    t += blume(42, 436, '#FFC23C', 1.5, '#7A4F35') + blume(84, 452, '#FFC23C', 1.25, '#7A4F35') + blume(344, 456, '#F27A9B') + blume(560, 456, '#FFFFFF')
    # Huhn
    t += g(e(0, -20, 24, 19, '#FFF') + p('M-20,-26L-38,-44L-30,-16Z', '#FFF') + c(20, -40, 12, '#FFF') + c(23, -43, 2.4, DUNKEL) + poly([(31, -42), (42, -38), (31, -34)], '#F59A2E') + p('M12,-50Q14,-60 20,-52Q24,-62 28,-50Z', '#D9503F') + li('M-4,-3V6M8,-3V6', '#F59A2E', 3.5), 436, 446)
    return t + figur(202, 432, 1.18, hut=strohhut()) + noten([(330, 250, '#D9503F', 1, 8), (366, 300, '#3F93D6', .8, -10)])


szene('bauernhof', 'Bauernhof', bauernhof(), '#FFFFFF', '#2D6A4A', '#8FD3F0')


def pirat():
    t = himmel('#7CCBEA', '#D3F0F2') + wolke(640, 230, .9) + sonne(62, 62, 30)
    t += g(p('M-60,0C-40,-40 40,-44 64,0Z', '#F0D08A') + li('M6,-24Q2,-60 14,-84', '#8A5A3B', 9) + ''.join(e(14 + dx, -86 + dy, 28, 8, '#4BA35F', f'transform="rotate({d} {14 + dx} {-86 + dy})"') for dx, dy, d in [(-24, 6, -22), (24, 6, 22), (-14, -10, 30), (18, -10, -28)]), 700, 330)
    t += r(0, 326, 800, 154, '#3FA6CF')
    t += li('M0,342Q25,330 50,342T100,342T150,342T200,342T250,342T300,342T350,342T400,342T450,342T500,342T550,342T600,342T650,342T700,342T750,342T800,342', '#8FD6EA', 5)
    # Schiff
    s = r(196, 70, 12, 300, '#7A4F35', 4) + p('M208,92C300,96 312,180 300,236H208Z', '#FFF4DE') + p('M208,130C284,132 306,160 306,190H208Z', '#D9503F', 'opacity=".85"')
    s += poly([(196, 66), (196, 106), (140, 86)], '#33324A') + c(178, 86, 6, '#FFF')
    t += s + p('M34,352H398C392,414 360,452 316,452H112C70,452 42,414 34,352Z', '#A8683C') + p('M34,352H398L394,374H38Z', '#C98350') + li('M56,398H378M72,424H356', '#8A5230', 5) + ''.join(c(x, 392, 12, '#5E3B26') + c(x, 392, 7, '#8FD6EA') for x in (290, 334))
    t += p('M398,352Q440,340 452,318', 'none', 'stroke="#A8683C" stroke-width="12" stroke-linecap="round"')
    f = figur(118, 372, .98, hut=piratenhut(), schatten='', beine=False)
    t = t.replace(s, s + f)
    t += p('M34,352H398L394,374H38Z', '#C98350')
    # Fisch, Möwe, Kiste
    t += g(p('M-26,0Q0,-26 26,0Q0,22 -26,0Z', '#F59A2E') + poly([(-22, 0), (-42, -14), (-42, 14)], '#F59A2E') + c(12, -4, 3, DUNKEL), 560, 352, 1, -28) + ''.join(e(x, 372, w, 4, '#8FD6EA') for x, w in [(552, 26), (600, 12)])
    t += vogel(420, 250) + vogel(462, 270, s=.8)
    return t + p('M0,440Q50,422 100,440T200,440T300,440T400,440T500,440T600,440T700,440T800,440V480H0Z', '#2C8AB5') + noten([(352, 270, '#6C4FB3', .9, 10)])


szene('pirat', 'Piratenschiff', pirat(), '#FFFFFF', '#1F5E80', '#7CCBEA')


def zirkus():
    t = r(0, 0, 800, 480, '#7C2D5E')
    for i in range(-6, 14):
        a, b = math.radians(i * 15), math.radians(i * 15 + 7.5)
        t += poly([(400, -60), (400 + 900 * math.cos(a), -60 + 900 * math.sin(a)), (400 + 900 * math.cos(b), -60 + 900 * math.sin(b))], '#96386F')
    t += ''.join(p(f'M{x},0H{x + 80}V26Q{x + 40},64 {x},26Z', '#FFD45C' if (x // 80) % 2 else '#D9503F') for x in range(0, 800, 80))
    t += r(0, 330, 800, 150, '#E0A25A') + ''.join(c(x, 338, 24, f) for x, f in [(x, ['#4C2447', '#5E2C56', '#3C1C3A'][x // 40 % 3]) for x in range(330, 820, 40)])
    t += p('M0,352C200,334 600,334 800,352V372C600,354 200,354 0,372Z', '#D9503F') + ''.join(stern(x, 360 - 12 * math.sin(x / 800 * math.pi), 8, '#FFE08A') for x in range(30, 800, 74))
    t += e(400, 440, 360, 46, '#EDB871')
    # Podest, Seehund mit Ball
    t += g(p('M-54,0L-44,-40H44L54,0Z', '#3F93D6') + r(-50, -48, 100, 12, '#FFE08A', 5) + stern(0, -18, 12, '#FFE08A'), 590, 440)
    t += g(p('M-44,0C-56,-10 -62,-18 -70,-16C-60,2 -40,8 -20,4H36C48,-2 30,-22 26,-44C24,-74 2,-90 -14,-78C-28,-66 -12,-50 -14,-34C-16,-18 -32,-6 -44,0Z', '#6C7A95') + c(-8, -72, 3.5, '#FFF') + c(-8, -72, 2, DUNKEL) + c(-20, -68, 4.5, DUNKEL) + li('M-20,-62L-32,-58M-20,-60L-30,-50', '#EDEFF5', 2) + c(-20, -100, 24, '#FFF') + p('M-20,-124A24,24 0 0 1 -20,-76Q-4,-100 -20,-124Z', '#D9503F') + p('M-38,-116Q-28,-100 -38,-84Q-46,-100 -38,-116Z', '#3F93D6'), 596, 392)
    # Jonglierbälle
    t += c(96, 170, 14, '#57C4B8') + c(150, 122, 14, '#FFD45C') + c(212, 108, 14, '#F27A9B') + c(276, 126, 14, '#57A5E8') + c(326, 176, 14, '#9BD36A')
    return t + figur(212, 436, 1.12, arme='hoch', hut=zylinder())


szene('zirkus', 'Zirkus', zirkus(), '#FFE9A8', '#4C1238', '#7C2D5E')


def dschungel():
    t = himmel('#BFE8C6', '#EAF7CF')
    t += ''.join(baum(x, 370, s, '#8CCB8A', '#A5D99B', '#9A7A5A') for x, s in [(330, 1.2), (420, 1.0), (520, 1.25), (660, 1.1)])
    t += p('M620,0C640,120 632,260 610,400H700C684,260 690,120 712,0Z', '#8A5A3B') + li('M646,60Q654,180 640,330M676,90Q668,200 674,360', '#74492F', 5)
    t += p('M540,0C580,60 760,64 800,30V0Z', '#3F9B56') + p('M0,0H300C280,46 210,30 190,62C160,30 120,74 90,52C70,96 20,76 0,110Z', '#3F9B56') + p('M0,0H220C190,24 150,14 130,36C100,16 60,50 40,36C30,54 10,60 0,66Z', '#2F7F47')
    t += li('M612,46C590,120 604,170 588,212', '#2F7F47', 6) + ''.join(e(x, y, 11, 5.5, '#4FB067', f'transform="rotate({d} {x} {y})"') for x, y, d in [(590, 110, 30), (610, 134, -30), (586, 170, 30), (602, 194, -30)])
    # Affe an der Liane
    t += g(li('M0,-66C-2,-46 0,-30 2,-14', '#8A5230', 9) + li('M10,34Q36,56 22,76', '#8A5230', 7) + e(2, 22, 22, 28, '#A8683C') + e(2, 28, 13, 18, '#F0C79A') + li('M-14,8Q-34,20 -28,40', '#8A5230', 8) + li('M-6,46V64M12,46V62', '#8A5230', 8) + c(-22, -20, 9, '#F0C79A') + c(26, -20, 9, '#F0C79A') + c(2, -20, 23, '#A8683C') + e(2, -14, 17, 15, '#F0C79A') + c(-5, -20, 3, DUNKEL) + c(9, -20, 3, DUNKEL) + li('M-6,-10Q2,-2 10,-10', DUNKEL, 3), 588, 262)
    t += huegel(400, 26, '#6DBB63', 3) + huegel(436, 20, '#4FA455', 2)
    # Papagei, Blätter, Blüten
    t += g(p('M-10,20L-22,62L-2,40Z', '#3F93D6') + e(0, 0, 17, 26, '#E4483F') + p('M-14,-6Q-26,16 -6,24Z', '#FFD45C') + c(5, -26, 14, '#E4483F') + c(9, -28, 4.5, '#FFF') + c(10, -28, 2.2, DUNKEL) + p('M17,-32Q32,-26 19,-15Z', '#FFD45C') + li('M-4,26V34M6,26V34', '#8A5A3B', 3), 726, 372)
    t += r(676, 404, 124, 12, '#8A5A3B', 6)
    for x, y, d in [(22, 470, -30), (52, 474, -6), (84, 476, 20), (762, 476, -16), (790, 474, 14)]:
        t += e(x, y - 34, 13, 42, '#3F9B56', f'transform="rotate({d} {x} {y})"')
    return t + blume(420, 456, '#F27A9B', 1.2) + blume(470, 462, '#FFB23E', 1) + figur(218, 440, 1.18, arme='hoch', hut=blaetterkranz()) + noten([(362, 250, '#E4574C', 1, 10), (396, 306, '#6C4FB3', .8, -8)])


szene('dschungel', 'Dschungel', dschungel(), '#FFFFFF', '#23633B', '#BFE8C6', x=470, breite=310)


def dino():
    t = himmel('#FFD9A8', '#FFF0D0') + c(76, 80, 38, '#FFB45C') + wolke(230, 66, .8, '#FFF7E6')
    t += poly([(560, 380), (666, 226), (704, 226), (800, 380)], '#A8705A') + p('M650,250L666,226H704L722,254L706,266L694,248L680,272L666,250Z', '#F2643D') + c(690, 206, 15, '#E9D3C4') + c(712, 196, 11, '#E9D3C4')
    t += huegel(372, 46, '#B5D88A', 2) + huegel(404, 30, '#8FC46C', 3)
    # Langhals
    t += g(li('M88,-34Q140,-20 156,8', '#5FB3A3', 22) + ''.join(li(f'M{x},-20V28', f, 24) for x, f in [(-34, '#4C9A8C'), (44, '#4C9A8C'), (-12, '#5FB3A3'), (68, '#5FB3A3')]) + e(20, -46, 78, 44, '#5FB3A3') + li('M-40,-60C-92,-84 -70,-150 -88,-176', '#5FB3A3', 30) + e(-100, -184, 32, 20, '#5FB3A3') + c(-98, -191, 4, DUNKEL) + li('M-124,-178Q-114,-172 -104,-175', DUNKEL, 3) + c(-88, -178, 5, '#FFA6A0', 'opacity=".8"') + ''.join(c(x, y, rr, '#86CCBF') for x, y, rr in [(0, -66, 9), (30, -58, 12), (58, -46, 8), (-26, -48, 8)]), 530, 414, .98)
    # Ei und Farn
    t += g(p('M-22,0C-34,-20 -16,-52 0,-52C16,-52 34,-20 22,0Z', '#FFF4DE') + c(-7, -20, 5, '#8FC46C') + c(9, -30, 4, '#F59A2E') + c(6, -11, 4, '#57A5E8') + li('M-26,-24L-14,-32L-4,-22L6,-34L16,-24L25,-30', '#D9B98A', 3), 356, 448)
    for x, y, s in [(30, 460, 1.1), (742, 462, 1.2), (392, 398, .6)]:
        t += g(''.join(e(0, -30, 7, 32, '#4C9A55', f'transform="rotate({d})"') for d in (-60, -34, -10, 14, 38, 62)), x, y, s)
    return t + figur(196, 438, 1.18, arme='winken', hut=muetze('#5FB3A3', '#3F9B8A') + ''.join(poly([(x - 9, -214 + abs(x) * .28), (x, -236 + abs(x) * .3), (x + 9, -214 + abs(x) * .28)], '#F59A2E') for x in (-36, -18, 18, 36)))


szene('dino', 'Dino-Land', dino(), '#FFFFFF', '#8A4A33', '#FFD9A8', x=580, breite=420)


def burg():
    t = himmel('#A6C8F2', '#EAF0FB') + wolke(70, 74, .8) + wolke(330, 250, .6) + huegel(360, 60, '#A8D88A', 2)
    # Burg
    b = '#B9BFD3'
    t += r(470, 268, 220, 130, b) + ''.join(r(x, 252, 24, 22, b) for x in range(470, 690, 39))
    for x in (446, 660):
        t += r(x, 232, 56, 166, '#A6ADC6') + poly([(x - 10, 236), (x + 28, 214 - 6), (x + 66, 236)], '#D9503F', 'stroke="#D9503F" stroke-width="6" stroke-linejoin="round"') + r(x + 20, 270, 16, 28, '#4A4E6B', 8)
    t += p('M548,398V344C548,308 612,308 612,344V398Z', '#7A4F35') + li('M564,398V326M580,398V318M596,398V326', '#5E3B26', 4) + r(520, 292, 16, 26, '#FFE08A', 8) + r(624, 292, 16, 26, '#FFE08A', 8)
    t += huegel(410, 24, '#7FC063', 3)
    # kleiner Drache
    d = p('M22,-34Q58,-30 66,-2Q46,-12 20,-6Z', '#5CB86E') + e(0, -26, 30, 27, '#5CB86E') + e(-4, -20, 18, 18, '#D9F2B4') + p('M12,-44C22,-80 52,-80 58,-58C46,-62 40,-52 42,-44C32,-50 26,-42 24,-34Z', '#F59A2E')
    d += c(-16, -62, 24, '#5CB86E') + e(-32, -54, 16, 11, '#7ACB86') + c(-16, -68, 6, '#FFF') + c(-18, -68, 3, DUNKEL) + c(-40, -57, 1.8, DUNKEL) + li('M-38,-47Q-30,-42 -22,-46', DUNKEL, 2.6) + poly([(-14, -84), (-6, -98), (-2, -80)], '#F59A2E') + li('M-14,-2V4M12,-2V4', '#4AA35C', 11)
    t += g(d, 400, 442, 1.05) + g(note(0, 0, '#F2643D', .9), 338, 372) + note(320, 330, '#F59A2E', .75, -12)
    t += p('M540,480C552,440 556,420 560,398H602C612,430 640,450 700,480Z', '#EBD7A6')
    return t + blume(58, 456, '#FFFFFF') + blume(730, 456, '#F27A9B', 1.2) + blume(760, 446, '#FFD45C', 1) + figur(196, 436, 1.18, arme='winken', hut=krone())


szene('burg', 'Ritterburg', burg(), '#FFFFFF', '#3D4A7A', '#A6C8F2')


def strand():
    t = himmel('#7FD0EE', '#E2F6F6') + sonne(330, 78, 30) + wolke(60, 62, .75) + r(0, 268, 800, 90, '#3DB4CC') + li('M20,292H90M170,306H240M330,288H400M480,304H560M640,290H720', '#A8E4EA', 5)
    t += g(p('M-40,0H40L28,20H-28Z', '#D9503F') + poly([(-2, -6), (-2, -74), (40, -6)], '#FFF') + poly([(-8, -6), (-8, -58), (-34, -6)], '#FFD45C') + r(-6, -78, 5, 80, '#7A4F35'), 480, 268, .8)
    t += p('M0,340C160,318 300,352 460,338C600,326 700,344 800,330V480H0Z', '#F6DDA2') + p('M0,340C160,318 300,352 460,338C600,326 700,344 800,330V342C700,356 600,338 460,350C300,364 160,330 0,352Z', '#FFF', 'opacity=".75"')
    # Palme
    t += li('M724,424Q700,330 724,256', '#A8683C', 18) + ''.join(li(f'M{x - 9},{y}H{x + 9}', '#8A5230', 3.5) for x, y in [(719, 398), (712, 368), (711, 336), (715, 304), (721, 278)])
    t += ''.join(p('M0,0Q34,-40 92,-6Q50,-16 0,8Z', f, f'transform="translate(724 252) rotate({d}) scale({s} 1)"') for d, f, s in [(-6, '#3F9B56', 1), (32, '#4FB067', .9), (-44, '#4FB067', .85), (6, '#3F9B56', -1), (-32, '#4FB067', -.9), (44, '#4FB067', -.85)]) + c(714, 262, 9, '#7A4F35') + c(732, 264, 9, '#7A4F35')
    # Sandburg, Ball, Seestern
    t += g(r(-60, -44, 120, 46, '#E2BC74', 4) + r(-68, -76, 34, 78, '#EBC981', 4) + r(34, -76, 34, 78, '#EBC981', 4) + r(-20, -92, 40, 60, '#EBC981', 4) + ''.join(r(x, y, 9, 9, '#EBC981') for x, y in [(-68, -84), (-55, -84), (-43, -84), (34, -84), (47, -84), (59, -84), (-20, -100), (-5, -100), (11, -100)]) + p('M-12,2V-16C-12,-30 12,-30 12,-16V2Z', '#B98D4C') + li('M0,-98V-126', '#7A4F35', 4) + poly([(2, -126), (30, -117), (2, -108)], '#D9503F'), 530, 420)
    t += c(400, 436, 24, '#FFF') + p('M400,412A24,24 0 0 1 424,436L400,436Z', '#D9503F') + p('M400,460A24,24 0 0 1 376,436L400,436Z', '#3F93D6') + stern(630, 446, 15, '#F2804E') + c(40, 452, 8, '#FFF1D2') + c(306, 462, 7, '#F2B8A8')
    return t + figur(196, 440, 1.18, arme='hoch', hut=sonnenbrille() + strohhut()) + noten([(330, 300, '#D9503F', .9, 10)])


szene('strand', 'Strand', strand(), '#FFFFFF', '#1F6F86', '#7FD0EE')


def eisenbahn():
    t = himmel('#A9DDF3', '#EDF8EE') + wolke(560, 244, .8) + wolke(80, 58, .7) + huegel(330, 70, '#BFE0A0', 2) + huegel(372, 36, '#9AD07E', 3) + tanne(740, 356, .8) + tanne(700, 360, .6) + baum(48, 352, .8)
    t += r(0, 424, 800, 56, '#7DBB62') + r(0, 414, 800, 16, '#C9B08A') + ''.join(r(x, 416, 14, 20, '#8A5A3B', 3) for x in range(6, 800, 38)) + r(0, 412, 800, 6, '#7C8496')
    # Wagen
    t += r(366, 384, 60, 8, '#4A4E6B')
    for x, f, was in [(414, '#4DA35B', 'baer'), (586, '#3F93D6', 'noten')]:
        if was == 'baer':
            t += c(x + 42, 296, 10, '#A8683C') + c(x + 78, 296, 10, '#A8683C') + c(x + 60, 314, 26, '#A8683C') + e(x + 60, 322, 12, 9, '#F0C79A') + c(x + 51, 309, 3.4, DUNKEL) + c(x + 69, 309, 3.4, DUNKEL) + c(x + 60, 318, 3.6, DUNKEL)
        else:
            t += c(x + 34, 326, 20, '#FFD45C') + c(x + 74, 322, 24, '#F27A9B') + c(x + 108, 328, 18, '#9BD36A')
        t += r(x, 332, 138, 58, f, 8) + r(x, 332, 138, 12, '#FFF', 6, 'opacity=".35"') + stern(x + 69, 366, 11, '#FFE08A') + rad(x + 32, 398, 17) + rad(x + 106, 398, 17)
    t += r(552, 384, 40, 8, '#4A4E6B') + r(724, 384, 76, 8, '#4A4E6B')
    # Lok mit Zepo am Führerstand
    vorn = r(62, 318, 154, 74, '#D9503F', 22) + r(40, 306, 34, 86, '#B83C33', 12) + r(84, 262, 30, 60, '#33324A', 6) + r(76, 254, 46, 14, '#33324A', 6) + c(150, 316, 13, '#FFD45C') + c(46, 340, 11, '#FFE9A8')
    vorn += r(206, 326, 164, 66, '#B83C33', 8) + r(206, 316, 164, 14, '#FFD45C', 7) + p('M22,398L62,364V398Z', '#FFD45C') + ''.join(rad(x, 396, gr) for x, gr in [(96, 20), (146, 20), (232, 25), (322, 25)]) + li('M96,396H322', '#C9D3DC', 7)
    t += c(100, 226, 14, '#FFF') + c(80, 200, 19, '#FFF', 'opacity=".9"') + c(48, 172, 25, '#FFF', 'opacity=".75"')
    t += figur(290, 392, .98, arme='winken', schatten='', hut=p('M-62,-170C-66,-226 66,-226 62,-170Z', '#3F6FB5') + p('M-62,-176H62Q88,-172 92,-160Q30,-168 -62,-166Z', '#2C5490') + stern(0, -194, 9, '#FFE08A'))
    return t + vorn


szene('eisenbahn', 'Eisenbahn', eisenbahn(), '#FFFFFF', '#2F6687', '#A9DDF3')


def zauberwald():
    t = himmel('#2F2A63', '#5C4B96') + sterne(50, 7, 240) + c(70, 74, 34, '#FFF0C2') + c(84, 66, 30, '#3A3370')
    t += ''.join(p(f'M{x},400C{x + 14},300 {x + 6},180 {x - 14},0H{x + 60}C{x + 44},180 {x + 40},300 {x + 58},400Z', f) for x, f in [(310, '#3B3470'), (430, '#443C7E'), (716, '#3B3470')])
    t += huegel(370, 40, '#3F6F6A', 2) + huegel(408, 24, '#2F5B58', 3)
    # Pilzhäuser
    for x, y, s, f in [(560, 420, 1.35, '#E4574C'), (682, 412, .95, '#8C5BC9')]:
        t += g(p('M-34,0C-30,-34 -32,-60 -24,-76H24C32,-60 30,-34 34,0Z', '#FFF0D6') + p('M-80,-68C-74,-150 74,-150 80,-68C80,-54 -80,-54 -80,-68Z', f) + ''.join(c(a, b, d, '#FFF', 'opacity=".9"') for a, b, d in [(-40, -92, 10), (-6, -112, 12), (34, -94, 11), (58, -76, 6), (-62, -74, 6)]) + p('M-13,0V-24C-13,-40 13,-40 13,-24V0Z', '#8A5A3B') + c(7, -16, 2.4, '#FFE08A') + c(0, -54, 8, '#FFE08A'), x, y, s)
    t += pilz(406, 446, .9, '#F59A2E') + pilz(440, 456, .6, '#E4574C') + pilz(48, 458, 1, '#57A5E8')
    z = random.Random(4)
    for _ in range(16):
        x, y = z.uniform(330, 790), z.uniform(228, 440)
        t += c(x, y, 9, '#FFE98A', 'opacity=".25"') + c(x, y, 3.4, '#FFF3B0')
    # Eule
    t += r(740, 246, 60, 10, '#7A5A8C', 5) + g(e(0, 0, 19, 24, '#C79A6B') + poly([(-17, -16), (-13, -34), (-3, -22)], '#C79A6B') + poly([(17, -16), (13, -34), (3, -22)], '#C79A6B') + c(-8, -8, 8, '#FFF') + c(8, -8, 8, '#FFF') + c(-7, -8, 4, DUNKEL) + c(7, -8, 4, DUNKEL) + poly([(-4, 0), (4, 0), (0, 8)], '#F59A2E'), 768, 224)
    stab = li('M126,-106L158,-150', '#7A4F35', 7) + stern(162, -158, 15, '#FFE08A') + stern(188, -186, 6, '#FFF3B0') + stern(148, -196, 5, '#FFF3B0')
    return t + figur(196, 440, 1.16, arme='vorn', hut=zauberhut(), vorn=stab) + noten([(330, 330, '#BDE3FF', .8, -8)])


szene('zauberwald', 'Zauberwald', zauberwald(), '#FFF3C4', '#231E4F', '#2F2A63', x=560, breite=430)


def wueste():
    t = himmel('#FFC98A', '#FFEBC2') + c(420, 262, 46, '#FFF3CF')
    t += poly([(520, 350), (622, 224), (724, 350)], '#E8B266') + poly([(622, 224), (724, 350), (650, 350)], '#D29A4E') + poly([(660, 350), (734, 262), (808, 350)], '#E3AB5F') + poly([(734, 262), (808, 350), (756, 350)], '#C98F46')
    t += huegel(352, 40, '#F2CB82', 2) + huegel(394, 34, '#EAB96A', 3)
    # Kamel
    k = ''.join(li(f'M{x},-46V2', f, 10) for x, f in [(-34, '#B9824A'), (30, '#B9824A'), (-22, '#CF9658'), (42, '#CF9658')]) + p('M-52,-46C-56,-78 -38,-82 -30,-88C-20,-118 -2,-114 4,-90C12,-118 36,-116 40,-86C54,-78 58,-60 52,-42C30,-32 -30,-32 -52,-46Z', '#CF9658')
    k += li('M50,-58C78,-56 72,-100 82,-122', '#CF9658', 17) + e(92, -128, 21, 13, '#CF9658') + c(90, -132, 3.2, DUNKEL) + li('M100,-122Q106,-120 110,-124', DUNKEL, 2.5) + poly([(76, -136), (72, -150), (84, -140)], '#B9824A') + p('M-16,-92H22L28,-56H-20Z', '#D9503F') + ''.join(c(x, -58, 4, '#FFE08A') for x in (-14, -1, 12, 24)) + li('M-52,-58Q-66,-44 -60,-28', '#B9824A', 5)
    t += g(k, 520, 430, 1.1)
    # Kakteen, Oase
    for x, y, s in [(56, 420, 1), (738, 440, 1.15), (372, 392, .6)]:
        t += g(li('M0,0V-74', '#4C9A66', 24) + li('M-2,-30H-26V-52', '#4C9A66', 14) + li('M2,-22H28V-46', '#4C9A66', 14) + c(0, -88, 8, '#F27A9B') + li('M-5,-10V-66M6,-10V-66', '#6DB882', 3), x, y, s)
    t += e(670, 456, 56, 11, '#6CC4D8')
    # Entdeckerhut
    entdecker = p('M-50,-176C-54,-232 -20,-226 0,-216C20,-226 54,-232 50,-176Z', '#B98549') + r(-50, -194, 100, 14, '#7A4F35') + p('M-104,-180Q0,-160 104,-180Q84,-160 0,-160Q-84,-160 -104,-180Z', '#A8743C')
    return t + figur(200, 438, 1.18, arme='winken', hut=entdecker) + noten([(332, 270, '#D9503F', .95, 10), (362, 320, '#6C4FB3', .8, -8)])


szene('wueste', 'Wüste', wueste(), '#FFFFFF', '#94552B', '#FFC98A')


def geburtstag():
    t = r(0, 0, 800, 480, '#FFE3EA') + ''.join(c(x + (y // 48 % 2) * 30, y, 5, '#FFF') for x in range(10, 800, 60) for y in range(20, 380, 48))
    t += li('M0,16Q100,64 200,22T400,20T600,22T800,14', '#B9708A', 4) + ''.join(poly([(x - 14, y), (x + 14, y), (x, y + 30)], f) for x, y, f in [(40, 32, '#D9503F'), (92, 42, '#FFC23C'), (146, 38, '#57A5E8'), (236, 14, '#7DC66B'), (300, 6, '#B07FE0')])
    t += r(0, 372, 800, 108, '#E7A9B9') + r(0, 372, 800, 10, '#D88FA3')
    # Luftballons rechts am Rand
    for x, y, f in [(744, 262, '#57A5E8'), (704, 292, '#FFC23C'), (764, 318, '#7DC66B')]:
        t += li(f'M{x},{y + 30}Q{x - 10},{y + 90} 738,424', '#A0788A', 2.5) + e(x, y, 25, 31, f) + e(x - 8, y - 10, 6, 9, '#FFF', 'opacity=".5"') + poly([(x - 5, y + 36), (x + 5, y + 36), (x, y + 28)], f)
    # Torte
    t += e(530, 430, 112, 13, '#FFF') + r(440, 366, 180, 62, '#FFF4DE', 12) + p('M440,384V378Q440,366 452,366H608Q620,366 620,378V386Q606,404 594,386Q580,408 566,386Q550,410 536,386Q520,406 506,386Q492,408 478,386Q462,404 440,384Z', '#F27A9B') + r(468, 312, 124, 58, '#FFF4DE', 12) + p('M468,328V324Q468,312 480,312H580Q592,312 592,324V328Q578,346 566,330Q550,350 536,330Q520,348 506,330Q490,346 468,328Z', '#B07FE0')
    t += ''.join(r(x, 278, 9, 36, f, 3) + p(f'M{x + 4.5},258Q{x + 14},270 {x + 4.5},276Q{x - 5},270 {x + 4.5},258Z', '#FFB23E') for x, f in [(488, '#57A5E8'), (511, '#FFC23C'), (534, '#7DC66B'), (557, '#D9503F')]) + ''.join(c(x, 414, 5, f) for x, f in [(462, '#57A5E8'), (492, '#FFC23C'), (524, '#7DC66B'), (556, '#D9503F'), (590, '#57A5E8')])
    # Geschenke
    t += r(652, 396, 66, 54, '#57A5E8', 6) + r(680, 396, 11, 54, '#FFE08A') + r(646, 388, 78, 15, '#3F86C6', 5) + p('M685,388C660,364 652,390 685,388C710,390 716,364 685,388Z', '#FFE08A') + r(344, 414, 50, 42, '#7DC66B', 6) + r(365, 414, 9, 42, '#D9503F') + p('M369,414C350,394 344,416 369,414C390,416 396,394 369,414Z', '#D9503F')
    z = random.Random(11)
    t += ''.join(g(r(-4, -2, 9, 5, z.choice(['#57A5E8', '#FFC23C', '#7DC66B', '#D9503F', '#B07FE0']), 1.5), z.uniform(10, 790), z.uniform(218, 370), 1, z.uniform(0, 180)) for _ in range(34))
    return t + figur(200, 442, 1.18, arme='hoch', hut=partyhut())


szene('geburtstag', 'Geburtstag', geburtstag(), '#D6447A', '#FFFFFF', '#FFE3EA')


def spielplatz():
    t = himmel('#98DAF2', '#E9F8EA') + wolke(60, 70, .8) + sonne(338, 72, 26) + baum(752, 350, 1.15) + baum(424, 346, .8) + huegel(346, 30, '#A9DB86', 2) + r(0, 372, 800, 108, '#8CCB6C') + e(600, 440, 200, 30, '#F0D79A')
    # Rutsche
    t += li('M640,290V430M700,290V430M640,320H700M640,350H700M640,380H700M640,408H700', '#D9503F', 8) + p('M640,296C590,300 560,420 486,424V444C580,446 612,330 656,316Z', '#FFC23C') + li('M640,296C590,300 560,420 486,424', '#E59E1E', 7) + r(626, 282, 86, 12, '#3F93D6', 6) + poly([(620, 256), (669, 224), (718, 256)], '#3F93D6', 'stroke="#3F93D6" stroke-width="6" stroke-linejoin="round"') + li('M632,258V286M706,258V286', '#D9503F', 7)
    # Sandkasten: Eimer, Schaufel, Förmchen
    t += g(p('M-20,-34H20L14,2H-14Z', '#E4574C') + li('M-18,-34Q0,-62 18,-34', '#FFD45C', 4) + p('M-22,-34Q0,-52 22,-34Z', '#F0D79A'), 414, 446) + g(li('M0,0L22,-34', '#3F93D6', 6) + p('M-12,2Q-14,20 2,22L12,6Z', '#3F93D6'), 456, 436) + stern(560, 454, 11, '#57A5E8')
    # Wippentier
    t += g(li('M0,0V-18', '#8A93A6', 12) + li('M-12,-4H12M-12,-12H12', '#6C7488', 4) + p('M-40,-22C-42,-52 20,-52 30,-34L36,-66C38,-82 66,-80 64,-62C62,-52 50,-52 48,-46C46,-20 30,-14 0,-14C-24,-14 -38,-14 -40,-22Z', '#F27A9B') + c(52, -67, 3.2, DUNKEL) + li('M36,-54H24', '#FFD45C', 6) + p('M-40,-30Q-56,-40 -50,-54Q-40,-46 -34,-40Z', '#D95C80'), 724, 456, .92)
    return t + blume(38, 452, '#FFFFFF') + blume(66, 462, '#F27A9B') + blume(332, 462, '#FFC23C') + figur(202, 440, 1.18, arme='hoch', hut=p('M-60,-172C-60,-228 60,-228 60,-172Z', '#D9503F') + p('M20,-184Q88,-190 102,-166Q60,-172 20,-168Z', '#B83C33') + c(0, -216, 7, '#B83C33')) + noten([(346, 280, '#6C4FB3', .95, 10)])


szene('spielplatz', 'Spielplatz', spielplatz(), '#FFFFFF', '#2F7A58', '#98DAF2', x=560, breite=430)


def flugzeug():
    t = himmel('#6FBBEA', '#D5EEFA') + sonne(80, 74, 30) + ''.join(wolke(x, y, s, '#FFF', f'opacity="{o}"') for x, y, s, o in [(330, 246, .7, .8), (640, 262, 1, .95), (30, 236, .8, .9)])
    t += huegel(440, 40, '#A9D98A', 3) + p('M0,470C200,440 340,470 460,452S700,440 800,462V480H0Z', '#8CC873') + ''.join(r(x, 440, 16, 13, '#FFF') + poly([(x - 4, 441), (x + 8, 430), (x + 20, 441)], '#D9503F') for x in (520, 560, 606)) + baum(690, 452, .35) + baum(480, 452, .35) + baum(716, 454, .3)
    # Flieger: Rumpf hinter und vor Zepo
    hinten = p('M-150,-10L-196,-74H-160L-112,-18Z', '#B83C33')
    f = figur(0, 34, .92, arme='winken', schatten='', beine=False, hut=fliegerbrille())
    vorn = p('M-168,-22C-110,-34 60,-46 128,-34C176,-28 184,34 132,46C60,60 -80,40 -168,-6Z', '#E4574C') + p('M-166,-14C-80,0 60,10 176,6C174,30 156,42 132,46C60,60 -80,40 -168,-6Z', '#C9443A') + p('M-40,10H64L30,66H-66Z', '#FFD45C') + p('M-40,10H64L58,20H-46Z', '#FFE99E') + r(-172, -26, 34, 12, '#FFD45C', 6)
    vorn += c(182, 4, 13, '#33324A') + e(188, -34, 7, 33, '#8A93A6', 'opacity=".75"') + e(188, 42, 7, 33, '#8A93A6', 'opacity=".75"') + li('M44,54L58,84M96,50L82,84', '#4A4E6B', 6) + rad(70, 90, 16) + stern(96, 14, 13, '#FFF')
    t += g(hinten + f + vorn, 262, 304, 1.02, -7)
    # Banner für gute Laune
    t += li('M60,322Q30,330 12,322', '#FFF', 4) + li('M330,384Q420,410 500,398', '#FFF', 4, 'opacity=".6" stroke-dasharray="2 14"')
    return t + vogel(560, 330) + vogel(604, 346, s=.8) + noten([(500, 300, '#FFF', .95, 10), (538, 262, '#FFE08A', .8, -8)])


szene('flugzeug', 'Flugzeug', flugzeug(), '#FFFFFF', '#205C8F', '#6FBBEA')


def stadt():
    t = himmel('#3B4B8C', '#F2A68C') + sterne(26, 3, 120) + c(62, 66, 26, '#FFF3CF')
    z = random.Random(5)
    for x, b, h, f in [(0, 70, 190, '#566AAF'), (74, 60, 130, '#4C5F9F'), (318, 66, 120, '#4C5F9F'), (390, 74, 158, '#566AAF'), (470, 60, 104, '#4C5F9F'), (536, 80, 146, '#566AAF'), (622, 62, 112, '#4C5F9F'), (690, 110, 164, '#566AAF')]:
        t += r(x, 384 - h, b, h, f, 5) + ''.join(r(xx, yy, 11, 14, '#FFE08A' if z.random() < .62 else '#3D4D88', 2) for xx in range(x + 10, x + b - 12, 21) for yy in range(int(396 - h), 366, 26))
    t += r(0, 384, 800, 96, '#5B5F78') + r(0, 378, 800, 12, '#C7CBD9') + ''.join(r(x, 432, 44, 7, '#FFE9A8', 3) for x in range(10, 800, 84))
    # Bus
    t += r(438, 300, 236, 112, '#E4483F', 16) + r(438, 352, 236, 9, '#FFF') + ''.join(r(x, 314, 40, 32, '#D3F0F7', 6) for x in (454, 502, 550)) + r(604, 314, 28, 92, '#D3F0F7', 6) + r(642, 314, 28, 38, '#D3F0F7', 6) + ''.join(c(x, 334, 11, f) + c(x - 4, 332, 1.8, DUNKEL) + c(x + 4, 332, 1.8, DUNKEL) for x, f in [(474, '#F0C79A'), (522, '#A8683C'), (570, '#FFD9B8')]) + c(668, 392, 7, '#FFE08A') + rad(490, 412, 22, felge='#C9D3DC') + rad(622, 412, 22, felge='#C9D3DC')
    # Ampel, Laterne
    t += r(744, 280, 9, 106, '#33384F') + r(732, 262, 33, 74, '#33384F', 8) + c(748, 276, 8, '#7A3535') + c(748, 299, 8, '#7D6A35') + c(748, 322, 8, '#7DE07A')
    return t + figur(200, 440, 1.18, arme='winken', hut=p('M-64,-168C-66,-220 -10,-232 24,-222C60,-214 74,-190 66,-168Z', '#57A5E8') + p('M10,-184Q86,-188 98,-162Q50,-170 10,-168Z', '#3F86C6')) + noten([(338, 246, '#FFE08A', .95, 10), (372, 208, '#9BE0F2', .8, -8)])


szene('stadt', 'Stadt am Abend', stadt(), '#FFFFFF', '#28315E', '#3B4B8C')


def nordpol():
    t = himmel('#1E2F63', '#4E7FB5') + sterne(44, 9, 230) + p('M0,150C160,90 260,210 420,140S680,120 800,170V214C680,170 560,230 420,196S160,150 0,214Z', '#6BE0B5', 'opacity=".3"') + p('M0,190C180,150 300,240 470,196S700,190 800,220V240C690,214 600,250 470,226S180,200 0,232Z', '#8FD8F2', 'opacity=".3"')
    t += poly([(300, 362), (352, 290), (390, 330), (428, 276), (500, 362)], '#C7E3F4') + poly([(352, 290), (376, 316), (344, 330)], '#FFF') + r(0, 350, 800, 130, '#E9F4FB') + p('M0,392C200,370 420,404 800,380V480H0Z', '#F8FCFF')
    # Iglu
    t += p('M470,402C470,268 668,268 668,402Z', '#DCECF7') + li('M478,362H660M496,326H642M534,300H604M520,362V328M570,326V302M618,362V328M496,402V364M544,402V364M642,402V364', '#B4D3E6', 4) + p('M536,402V376C536,340 602,340 602,376V402Z', '#C2DDEE') + p('M548,402V380C548,352 590,352 590,380V402Z', '#3D5D8C') + c(569, 388, 16, '#FFC76B', 'opacity=".7"')
    # Pinguine
    for x, y, s in [(716, 440, 1.05), (762, 446, .75), (398, 448, .85)]:
        t += g(e(0, -34, 26, 36, '#33384F') + e(0, -28, 17, 28, '#FFF') + c(-8, -52, 3, DUNKEL) + c(8, -52, 3, DUNKEL) + poly([(-6, -46), (6, -46), (0, -37)], '#F59A2E') + li('M-24,-36Q-36,-24 -30,-12M24,-36Q36,-24 30,-12', '#33384F', 7) + e(-9, 1, 9, 4.5, '#F59A2E') + e(9, 1, 9, 4.5, '#F59A2E') + r(-19, -26, 38, 7, '#D9503F', 3.5), x, y, s)
    z = random.Random(8)
    t += ''.join(c(z.uniform(0, 800), z.uniform(0, 470), z.choice([2, 2.6, 3.4]), '#FFF', 'opacity=".85"') for _ in range(46))
    return t + figur(200, 440, 1.18, arme='winken', hut=ohrenschuetzer(), vorn=schal()) + noten([(338, 268, '#FFE08A', .95, 10)])


szene('nordpol', 'Nordpol', nordpol(), '#FFFFFF', '#16264F', '#1E2F63')


def regen():
    t = himmel('#8FA9C4', '#D3E2EA') + ''.join(wolke(x, y, s, f) for x, y, s, f in [(40, 50, 1.2, '#B9C9D8'), (230, 34, 1, '#C9D6E2'), (690, 246, .8, '#C9D6E2')])
    t += huegel(352, 50, '#94C489', 2) + r(0, 380, 800, 100, '#7DB573') + baum(730, 384, 1.1, '#5FA26A', '#7AB87F') + baum(400, 376, .75, '#5FA26A', '#7AB87F')
    # Haus
    t += r(520, 292, 120, 98, '#FFF0D6') + poly([(504, 298), (580, 232), (656, 298)], '#C75146', 'stroke="#C75146" stroke-width="7" stroke-linejoin="round"') + r(536, 316, 32, 30, '#FFE08A', 4) + li('M552,316V346M536,331H568', '#C79A6B', 3) + r(592, 326, 32, 64, '#5F8FB5', 5) + c(616, 360, 3, '#FFE08A')
    z = random.Random(6)
    for _ in range(64):
        x, y = z.uniform(0, 800), z.uniform(20, 440)
        t += li(f'M{n(x)},{n(y)}l-4,14', '#EAF5FB', 3, 'opacity=".75"')
    t += e(430, 446, 78, 14, '#8FC3DA') + e(424, 444, 34, 5, '#C3E4F0') + e(690, 454, 56, 10, '#8FC3DA')
    # Frosch
    t += g(e(0, -14, 25, 17, '#6CC25C') + c(-12, -32, 9, '#6CC25C') + c(12, -32, 9, '#6CC25C') + c(-12, -33, 5, '#FFF') + c(12, -33, 5, '#FFF') + c(-11, -33, 2.6, DUNKEL) + c(13, -33, 2.6, DUNKEL) + li('M-12,-15Q0,-5 12,-15', DUNKEL, 3) + e(-20, 0, 13, 5, '#58AB4A') + e(20, 0, 13, 5, '#58AB4A'), 486, 440, 1.1)
    # Schnecke
    t += g(p('M-30,0H28Q40,-2 36,-22Q30,-26 26,-14Q20,-6 0,-6Z', '#F0C79A') + c(-4, -18, 18, '#C96F8E') + li('M-4,-18m-9,0a9,9 0 1 1 9,9', '#A34F6E', 4) + li('M33,-20L30,-34M37,-20L42,-32', '#F0C79A', 3), 624, 448, .95)
    schirm = li('M104,-176V-214', '#7A4F35', 7)
    schirm = g(li('M0,0V-150', '#7A4F35', 7) + li('M0,0Q0,14 -12,12', '#7A4F35', 7) + p('M-128,-136C-122,-232 122,-232 128,-136Q106,-154 85,-136Q64,-154 43,-136Q21,-154 0,-136Q-21,-154 -43,-136Q-64,-154 -85,-136Q-106,-154 -128,-136Z', '#E4483F') + p('M-43,-136C-40,-190 -14,-208 0,-208C14,-208 40,-190 43,-136Q21,-154 0,-136Q-21,-154 -43,-136Z', '#FFC23C') + li('M0,-208V-218', '#7A4F35', 7), 60, -92, 1, -6)
    stiefel = p('M-54,2V-22H-16V2Z', '#FFC23C') + p('M54,2V-22H16V2Z', '#FFC23C')
    return t + figur(190, 440, 1.12, arme='halten', hut=schirm, vorn=stiefel)


szene('regen', 'Regentag', regen(), '#FFFFFF', '#3E5A78', '#8FA9C4', x=575, breite=420)


def herbst():
    t = himmel('#FBD9A0', '#FFF2D8') + wolke(60, 62, .8, '#FFF9EC') + huegel(344, 60, '#E9B867', 2) + huegel(386, 28, '#D79C4C', 3)
    t += baum(724, 398, 1.5, '#E0702F', '#F29A45') + baum(420, 372, .95, '#D9503F', '#EE7A55') + baum(630, 376, .85, '#F0B13C', '#FFD06A')
    # Drachen an der Schnur
    t += li('M302,226Q330,250 322,226T356,196', '#8A5A3B', 3) + g(poly([(0, -40), (28, 0), (0, 48), (-28, 0)], '#57A5E8') + poly([(0, -40), (28, 0), (0, 0)], '#FFD45C') + poly([(0, 48), (-28, 0), (0, 0)], '#E4574C') + c(-8, -4, 3, DUNKEL) + c(8, -4, 3, DUNKEL) + li('M-7,8Q0,15 7,8', DUNKEL, 3), 312, 84, 1, 24) + li('M294,128C274,152 304,170 280,196', '#8A5A3B', 3) + ''.join(poly([(x - 9, y - 6), (x + 9, y + 6), (x + 9, y - 6), (x - 9, y + 6)], f) for x, y, f in [(287, 146, '#E4574C'), (290, 172, '#7DC66B')])
    # Igel
    t += g(''.join(poly([(28 * math.cos(a) - 6, -18 + 24 * math.sin(a)), (44 * math.cos(a) - 6, -18 + 38 * math.sin(a)), (28 * math.cos(a + .32) - 6, -18 + 24 * math.sin(a + .32))], '#7A4F35') for a in [math.pi * (1 + i / 10) - .1 for i in range(10)]) + p('M-40,0C-42,-46 22,-52 30,-22Q42,-14 50,-8Q46,2 30,2H-34Z', '#8A5A3B') + p('M20,-30Q34,-24 50,-8Q46,2 24,2Q12,-14 20,-30Z', '#F0C79A') + c(32, -15, 3, DUNKEL) + c(50, -8, 4, DUNKEL) + c(-14, -46, 10, '#E4483F') + li('M-14,-56L-10,-62', '#4C9A55', 3), 520, 442, 1.1)
    # Kürbisse
    for x, y, s in [(620, 446, 1.1), (672, 454, .75), (358, 452, .8)]:
        t += g(e(-20, -20, 20, 22, '#E9822B') + e(20, -20, 20, 22, '#E9822B') + e(0, -20, 19, 24, '#F59A3E') + li('M0,-42Q0,-54 9,-56', '#4C9A55', 6), x, y, s)
    z = random.Random(21)
    for _ in range(26):
        x, y = z.uniform(10, 790), z.uniform(226, 470)
        t += g(p('M0,-9Q9,0 0,9Q-9,0 0,-9Z', z.choice(['#E0702F', '#D9503F', '#F0B13C', '#B8562B'])), x, y, z.uniform(.8, 1.2), z.uniform(0, 180))
    return t + figur(196, 442, 1.16, arme='winken', hut=muetze('#4C9A66', '#FFE3A8'), vorn=schal('#4C9A66', '#FFE3A8'))


szene('herbst', 'Herbst', herbst(), '#FFFFFF', '#9A4A22', '#FBD9A0', x=580, breite=410)


def suess():
    t = himmel('#FFCFE4', '#FFF1F6') + wolke(50, 72, 1, '#FFF') + wolke(690, 250, .8, '#FFE4F0') + c(332, 74, 26, '#FFE08A') + huegel(356, 60, '#C8F0DC', 2) + huegel(396, 34, '#A5E3C6', 3)
    # Lollis
    for x, y, s, f in [(420, 420, 1.1, '#E85D8A'), (736, 430, 1.35, '#8C6BE0'), (48, 420, .8, '#57A5E8')]:
        t += g(r(-4, -72, 8, 74, '#FFF', 4) + c(0, -92, 32, f) + li('M0,-92m-5,0a5,5 0 0 1 10,0a11,11 0 0 1 -21,2a17,17 0 0 1 33,-4a23,23 0 0 1 -43,12', '#FFF', 5), x, y, s)
    # Lebkuchenhaus
    t += r(500, 318, 146, 98, '#C98350') + poly([(480, 326), (573, 240), (666, 326)], '#FFF', 'stroke="#FFF" stroke-width="8" stroke-linejoin="round"') + ''.join(c(x, y, 7, f) for x, y, f in [(573, 262, '#E85D8A'), (548, 284, '#57A5E8'), (598, 284, '#FFC23C'), (522, 306, '#7DC66B'), (573, 300, '#8C6BE0'), (624, 306, '#E85D8A')])
    t += p('M552,416V372C552,346 594,346 594,372V416Z', '#7A4F35') + c(585, 392, 3.5, '#FFE08A') + r(512, 346, 28, 28, '#FFF4DE', 5) + r(606, 346, 28, 28, '#FFF4DE', 5) + li('M526,346V374M512,360H540M620,346V374M606,360H634', '#E85D8A', 3) + ''.join(li(f'M{x},416V330', '#FFF', 9) + p(f'M{x},416V330', 'none', 'stroke="#E4483F" stroke-width="9" stroke-dasharray="8 12"') for x in (496, 650))
    # Muffin, Gummibären, Bonbons
    t += g(p('M-24,-26H24L17,4H-17Z', '#57A5E8') + li('M-9,-24L-7,2M9,-24L7,2', '#3F86C6', 3) + p('M-32,-24C-36,-44 -16,-44 -16,-50C-10,-66 12,-66 16,-50C16,-44 36,-44 32,-24Z', '#FFE3EE') + c(0, -66, 8, '#E4483F'), 366, 450, 1.05)
    for x, y, f in [(692, 448, '#E4483F'), (456, 456, '#7DC66B')]:
        t += g(e(0, -14, 13, 16, f) + c(0, -34, 11, f) + c(-8, -43, 4.5, f) + c(8, -43, 4.5, f) + e(-13, -18, 5, 7, f) + e(13, -18, 5, 7, f) + e(-8, 0, 7, 5, f) + e(8, 0, 7, 5, f) + e(-4, -20, 4, 7, '#FFF', 'opacity=".35"'), x, y, 1)
    t += p('M0,470C140,440 300,480 460,462S700,470 800,456V480H0Z', '#FFF', 'opacity=".7"')
    koch = p('M-54,-178C-92,-186 -82,-232 -46,-224C-36,-256 36,-256 46,-224C82,-232 92,-186 54,-178Z', '#FFF') + r(-56, -190, 112, 22, '#EFE6F5', 6)
    return t + figur(204, 442, 1.16, arme='hoch', hut=koch) + noten([(346, 270, '#8C6BE0', .95, 10)])


szene('suess', 'Zuckerland', suess(), '#D6447A', '#FFFFFF', '#FFCFE4')


def fussball():
    t = himmel('#8FCBF0', '#DDF1FA') + r(0, 236, 800, 100, '#5D6FA8')
    z = random.Random(2)
    t += ''.join(c(x + (y // 24 % 2) * 14, y, 10, z.choice(['#F0C79A', '#FFD9B8', '#A8683C', '#FFD45C', '#E4574C', '#7DC66B', '#F2F2F2'])) for y in (254, 278, 302) for x in range(6, 810, 28)) + r(0, 318, 800, 26, '#FFF') + ''.join(r(x, 322, 60, 18, f, 3) for x, f in [(20, '#E4483F'), (100, '#FFC23C'), (180, '#57A5E8'), (260, '#7DC66B'), (340, '#E4483F'), (420, '#FFC23C'), (500, '#57A5E8'), (580, '#7DC66B'), (660, '#E4483F'), (740, '#FFC23C')])
    t += ''.join(r(x, 344, 100, 136, f) for x, f in [(x, '#6DBB5C' if (x // 100) % 2 else '#7DC96A') for x in range(0, 800, 100)]) + li('M0,372H800M430,480C430,430 800,430 800,430', '#FFF', 5, 'opacity=".8"')
    # Tor
    t += ''.join(li(f'M{x},262V400', '#FFF', 2, 'opacity=".7"') for x in range(546, 770, 20)) + ''.join(li(f'M538,{y}H770', '#FFF', 2, 'opacity=".7"') for y in range(280, 400, 20)) + li('M534,402V256H774V402', '#FFF', 10)
    # Ball, Pokal
    ball = c(0, 0, 27, '#FFF') + poly([(11 * math.sin(i * math.tau / 5), -11 * math.cos(i * math.tau / 5)) for i in range(5)], DUNKEL) + ''.join(li(f'M{n(11 * math.sin(a))},{n(-11 * math.cos(a))}L{n(20 * math.sin(a))},{n(-20 * math.cos(a))}', DUNKEL, 3) + c(23 * math.sin(a), -23 * math.cos(a), 5, DUNKEL) for a in [i * math.tau / 5 for i in range(5)])
    t += e(380, 452, 28, 6, '#000', 'opacity=".15"') + g(ball, 380, 424, 1, 12) + li('M322,440Q340,434 346,432M326,418Q340,416 346,417', '#FFF', 4, 'opacity=".8"')
    t += g(p('M-24,-70H24C24,-36 14,-26 6,-22V-8H16V0H-16V-8H-6V-22C-14,-26 -24,-36 -24,-70Z', '#FFC23C') + li('M-24,-62C-44,-62 -38,-36 -18,-36M24,-62C44,-62 38,-36 18,-36', '#FFC23C', 6) + stern(0, -50, 9, '#FFF'), 660, 450, 1)
    band = r(-70, -182, 140, 18, '#E4483F', 8) + r(-70, -176, 140, 6, '#FFF')
    return t + figur(200, 440, 1.18, arme='hoch', hut=band) + li('M26,470H60', '#FFF', 5)


szene('fussball', 'Fußball', fussball(), '#FFFFFF', '#2A5C8A', '#8FCBF0')


def bergsee():
    t = himmel('#9CD3F2', '#E9F6F4') + wolke(40, 66, .8) + sonne(330, 66, 26)
    t += poly([(300, 330), (420, 226), (520, 330)], '#8FA8C4') + poly([(420, 226), (452, 258), (430, 252), (414, 266), (394, 250)], '#FFF') + poly([(460, 330), (610, 222), (770, 330)], '#7C97B8') + poly([(610, 222), (654, 252), (628, 250), (610, 268), (590, 248), (572, 250)], '#FFF') + poly([(-40, 330), (80, 214), (230, 330)], '#8FA8C4') + poly([(80, 214), (112, 240), (90, 236), (74, 250), (56, 238)], '#FFF')
    t += huegel(330, 24, '#7FBE74', 3) + ''.join(tanne(x, 338, s) for x, s in [(24, .7), (282, .6), (490, .55), (690, .8), (740, .65), (776, .8)]) + r(0, 334, 800, 146, '#59B5D3') + ''.join(li(f'M{x},{y}h{w}', '#A9E0EC', 5) for x, y, w in [(20, 360, 60), (470, 366, 70), (640, 400, 80), (30, 440, 50), (520, 446, 60)])
    # Ruderboot mit Zepo
    t += figur(230, 424, 1.04, arme='winken', schatten='', beine=False, hut=p('M-60,-172C-60,-224 60,-224 60,-172Z', '#4C9A66') + e(0, -174, 82, 11, '#3F8557') + c(-26, -196, 7, '#FFD45C') + li('M-20,-200L-6,-214', '#E4574C', 4))
    t += p('M76,392H392C384,440 350,452 318,452H150C116,452 84,440 76,392Z', '#D9503F') + r(66, 384, 336, 16, '#FFF4DE', 8) + li('M104,424H366', '#B83C33', 5) + li('M340,404L432,448', '#A8683C', 8) + e(442, 452, 22, 9, '#A8683C', 'transform="rotate(24 442 452)"') + e(240, 456, 170, 8, '#A9E0EC', 'opacity=".8"')
    # Enten
    for x, y, s in [(560, 408, 1.15), (626, 420, .7), (672, 426, .7), (716, 420, .7)]:
        t += g(p('M-32,-12C-34,-20 -40,-24 -38,-30C-24,-22 -10,-26 6,-24C22,-24 26,-10 14,-2C0,6 -26,6 -32,-12Z', '#FFD45C') + c(16, -34, 14, '#FFD45C') + c(19, -37, 2.8, DUNKEL) + p('M28,-36Q42,-34 40,-28Q34,-24 27,-28Z', '#F2804E') + p('M-16,-16Q-2,-20 4,-10Q-6,-2 -16,-16Z', '#F0B83C') + e(-6, 5, 34, 4, '#A9E0EC'), x, y, s)
    # Schilf
    for x in (768, 784, 752):
        t += li(f'M{x},480V400', '#4C9A55', 5) + r(x - 5, 390, 10, 30, '#8A5A3B', 5)
    return t + noten([(362, 280, '#E4574C', .95, 10), (396, 330, '#6C4FB3', .8, -8)])


szene('bergsee', 'Bergsee', bergsee(), '#FFFFFF', '#275E7E', '#9CD3F2')


def garten():
    t = himmel('#B8E6F5', '#F2FAE4') + r(0, 380, 800, 100, '#86C866')
    # riesige Blumen und Gräser: Zepo ist klein wie eine Biene
    for x, h, f, m, s in [(404, 120, '#F27A9B', '#FFD45C', 1.6), (560, 96, '#B07FE0', '#FFD45C', 1.35), (706, 130, '#FFB23E', '#8A5A3B', 1.7), (46, 200, '#FF8A70', '#FFD45C', 1.6)]:
        t += g(li(f'M0,0Q8,{-h / 2:.0f} 0,{-h}', '#4C9A55', 9) + e(18, -h * .4, 24, 9, '#5DB066', 'transform="rotate(-30)"') + e(-24, -h * .15, 24, 9, '#5DB066', 'transform="rotate(28)"') + ''.join(e(0, -h - 25, 13, 21, f, f'transform="rotate({i * 45} 0 {-h})"') for i in range(8)) + c(0, -h, 16, m), x, 440, s * .82)
    z = random.Random(14)
    t += ''.join(p(f'M{x},480Q{x + z.randint(-14, 14)},430 {x + z.randint(-20, 20)},{z.randint(396, 430)}Q{x + 16},440 {x + 14},480Z', z.choice(['#6DB556', '#5DA54B', '#7DC566'])) for x in range(-6, 800, 20))
    # Marienkäfer, Schmetterling, Biene
    t += g(c(0, 0, 25, '#E4483F') + p('M12,-22A25,25 0 0 1 12,22Q30,0 12,-22Z', '#33324A') + li('M12,0H-25', '#33324A', 3.5) + c(-9, -11, 5, '#33324A') + c(-9, 11, 5, '#33324A') + c(4, -14, 4, '#33324A') + c(4, 14, 4, '#33324A') + li('M24,-8L36,-18M24,8L36,16', '#33324A', 3), 486, 400, 1, -12)
    t += g(p('M0,0C-14,-40 -56,-36 -42,-6C-60,10 -30,34 0,6Z', '#57A5E8') + p('M0,0C14,-40 56,-36 42,-6C60,10 30,34 0,6Z', '#57A5E8') + c(-26, -14, 6, '#FFE08A') + c(26, -14, 6, '#FFE08A') + li('M0,-10V14', '#33324A', 6) + li('M0,-10L-8,-24M0,-10L8,-24', '#33324A', 2.5), 634, 262, .85, 14)
    t += g(e(-6, -20, 11, 17, '#FFF', 'opacity=".85" transform="rotate(-22)"') + e(10, -20, 11, 17, '#FFF', 'opacity=".85" transform="rotate(18)"') + e(0, 0, 25, 17, '#FFD45C') + li('M-7,-14V14M6,-15V15', '#33324A', 6) + c(17, -4, 3, DUNKEL), 366, 292, 1, -10) + li('M330,298Q316,312 334,322', '#FFF', 3.5, 'stroke-dasharray="2 10"')
    fuehler = li('M-22,-194Q-34,-222 -46,-228M22,-194Q34,-222 46,-228', '#33324A', 5) + c(-48, -230, 9, '#FFD45C') + c(48, -230, 9, '#FFD45C')
    fluegel = e(-70, -110, 34, 62, '#FFF', 'opacity=".8" transform="rotate(-28 -70 -110)"') + e(70, -110, 34, 62, '#FFF', 'opacity=".8" transform="rotate(28 70 -110)"')
    return t + figur(212, 440, 1.12, arme='hoch', hut=fuehler, hinten=fluegel) + p('M150,480Q160,440 150,420Q176,446 172,480ZM250,480Q262,446 280,424Q276,452 274,480Z', '#6DB556')


szene('garten', 'Garten', garten(), '#FFFFFF', '#3C7A3E', '#B8E6F5')


def feuerwehr():
    t = himmel('#9AD6F0', '#EAF6F0') + wolke(50, 70, .8) + wolke(330, 252, .6) + r(0, 390, 800, 90, '#7C8398') + r(0, 380, 800, 14, '#D5DAE4') + ''.join(r(x, 440, 50, 7, '#FFF', 3) for x in range(16, 800, 92))
    # Feuerwache
    t += r(620, 236, 190, 148, '#D98A6A') + r(612, 226, 200, 16, '#A85A40', 5) + r(646, 286, 124, 98, '#F2F4F8', 6) + ''.join(r(646, y, 124, 4, '#C5CCD9') for y in (306, 326, 346, 366)) + r(676, 252, 64, 22, '#FFF', 5) + r(684, 260, 48, 6, '#D9382F', 3)
    # Auto
    a = r(-150, -98, 196, 74, '#E4382F', 10) + p('M46,-122H96Q112,-122 118,-106L132,-68V-24H46Z', '#E4382F') + p('M64,-108H92Q100,-108 104,-98L112,-70H64Z', '#D3F0F7') + r(-150, -46, 282, 10, '#FFF') + ''.join(r(x, -86, 44, 32, '#C9D3DC', 4) + li(f'M{x + 6},-78H{x + 38}M{x + 6},-70H{x + 38}M{x + 6},-62H{x + 38}', '#97A3B3', 3) for x in (-140, -88)) + c(4, -70, 17, '#FFC23C') + c(4, -70, 9, '#E4382F')
    a += g(r(0, -7, 212, 5, '#E9EDF3', 2) + r(0, 9, 212, 5, '#E9EDF3', 2) + ''.join(r(x, -7, 5, 20, '#E9EDF3') for x in range(8, 210, 22)), -152, -118, 1, -5) + r(66, -138, 26, 16, '#57A5E8', 7) + c(79, -146, 20, '#9BD8FF', 'opacity=".45"') + rad(-96, -20, 25, felge='#C9D3DC') + rad(84, -20, 25, felge='#C9D3DC') + c(130, -40, 7, '#FFE08A')
    t += g(a, 500, 442, 1.06)
    t += li('M306,330Q344,290 372,300T410,262', '#A9E0F5', 9, 'opacity=".0"')
    # Schlauch mit Wasser, Katze auf dem Dach
    t += g(p('M-20,0C-24,-34 14,-38 18,-14L20,0Z', '#5E6480') + c(18, -32, 15, '#5E6480') + poly([(7, -40), (7, -56), (18, -46)], '#5E6480') + poly([(29, -40), (30, -56), (19, -46)], '#5E6480') + c(13, -33, 2.8, '#FFE08A') + c(24, -33, 2.8, '#FFE08A') + li('M-18,-4Q-40,-6 -36,-28', '#5E6480', 6), 742, 226, .9)
    schlauch = li('M96,-96Q120,-40 80,-6Q20,24 -80,8', '#FFC23C', 10) + g(r(-6, -10, 34, 20, '#C9D3DC', 5), 122, -108, 1, -24) + c(126, -106, 11, GLIED) + li('M152,-122Q192,-166 214,-120M154,-124Q186,-146 198,-92', '#8FD6F2', 7, 'opacity=".9"') + ''.join(c(x, y, 4.5, '#8FD6F2') for x, y in [(222, -104), (208, -78), (196, -70)])
    return t + figur(164, 440, 1.14, arme='vorn', hut=feuerhelm(), vorn=schlauch)


szene('feuerwehr', 'Feuerwehr', feuerwehr(), '#FFFFFF', '#2B6A8C', '#9AD6F0', x=555, breite=440)


def mond():
    t = himmel('#1B1F4B', '#4A3F85') + sterne(80, 12, 470)
    t += c(218, 330, 230, '#FFE9A8', 'opacity=".08"') + c(218, 330, 180, '#FFE9A8', 'opacity=".12"')
    # Mondsichel: Zepo sitzt darin
    m = p('M52,250C20,380 120,474 236,462C322,452 380,390 388,318C340,392 260,414 190,384C120,354 76,308 52,250Z', '#FFE08A') + c(150, 410, 9, '#F2C95C') + c(214, 432, 13, '#F2C95C') + c(290, 412, 8, '#F2C95C')
    # Schafe auf Wolken
    for x, y, s in [(560, 330, 1), (700, 400, 1.15)]:
        t += wolke(x - 40 * s, y + 24, 1.25 * s, '#8E86C9') + g(li('M-14,6V20M12,6V20', '#33324A', 6) + ''.join(c(a, b, 15, '#FFF') for a, b in [(-20, -8), (-8, -20), (10, -21), (22, -8), (12, 4), (-10, 4)]) + c(0, -8, 18, '#FFF') + e(28, -16, 11, 14, '#33324A') + li('M24,-18Q28,-14 32,-18', '#FFF', 2.4), x, y, s)
    t += wolke(420, 436, 1, '#6F67B0') + wolke(20, 90, .7, '#5E569E') + stern(338, 90, 12, '#FFE08A') + stern(70, 170, 8, '#FFE08A') + stern(470, 262, 9, '#FFE08A') + stern(764, 280, 10, '#FFE08A') + stern(620, 250, 6, '#FFF3B0')
    # Laterne an einem Faden
    t += li('M368,330V356', '#C9C2F0', 3) + stern(368, 372, 13, '#FFF3B0')
    return t + m.replace('M52,250', 'M52,250') + figur(222, 402, 1.02, arme='winken', schatten='', hut=ohrenschuetzer()) + noten([(330, 190, '#9BE0F2', .95, 10), (362, 236, '#F2A6C8', .8, -8)])


szene('mond', 'Auf dem Mond', mond(), '#FFF3C4', '#15183D', '#1B1F4B')


def disko():
    t = himmel('#2A1B4E', '#5A2A7A')
    for x, f, d in [(80, '#57D0E0', 18), (300, '#F27AB8', -8), (520, '#FFD45C', 14), (740, '#8FE07A', -16)]:
        t += poly([(x - 8, 0), (x + 8, 0), (x + 90 + d * 4, 480), (x - 90 + d * 4, 480)], f, 'opacity=".13"')
    # Tanzboden
    t += ''.join(poly([(400 + (x - 400) * .62, 348), (400 + (x + 80 - 400) * .62, 348), (400 + (x + 80 - 400) * 1.0, 412), (400 + (x - 400) * 1.0, 412)], f, 'opacity=".9"') for x, f in [(x, ['#E85D8A', '#57A5E8', '#FFC23C', '#7DC66B', '#B07FE0'][(x // 80) % 5]) for x in range(-240, 1040, 80)])
    t += ''.join(poly([(400 + (x - 400) * 1.0, 412), (400 + (x + 80 - 400) * 1.0, 412), (400 + (x + 80 - 400) * 1.42, 482), (400 + (x - 400) * 1.42, 482)], f, 'opacity=".9"') for x, f in [(x, ['#7DC66B', '#B07FE0', '#E85D8A', '#57A5E8', '#FFC23C'][(x // 80) % 5]) for x in range(0, 800, 80)])
    # Diskokugel
    t += li('M330,0V38', '#C9C2F0', 3) + c(330, 80, 42, '#C9D3F0') + ''.join(li(f'M{n(330 - math.sqrt(max(0, 42 ** 2 - dy ** 2)))},{80 + dy}H{n(330 + math.sqrt(max(0, 42 ** 2 - dy ** 2)))}', '#8F9BCB', 2.5) for dy in (-26, -9, 9, 26)) + e(330, 80, 14, 42, 'none', 'stroke="#8F9BCB" stroke-width="2.5"') + e(330, 80, 30, 42, 'none', 'stroke="#8F9BCB" stroke-width="2.5"') + ''.join(stern(x, y, gr, '#FFF', 4, .25) for x, y, gr in [(312, 62, 11), (352, 98, 7), (270, 130, 6), (390, 44, 7)])
    # DJ-Pult mit Hase
    t += g(e(-14, -128, 9, 30, '#FFF', 'transform="rotate(-8 -14 -128)"') + e(14, -128, 9, 30, '#FFF', 'transform="rotate(8 14 -128)"') + e(-14, -126, 4, 20, '#F2A6C8', 'transform="rotate(-8 -14 -128)"') + e(14, -126, 4, 20, '#F2A6C8', 'transform="rotate(8 14 -128)"') + c(0, -82, 29, '#FFF') + c(-10, -86, 3.8, DUNKEL) + c(10, -86, 3.8, DUNKEL) + poly([(-4, -78), (4, -78), (0, -73)], '#F27A9B') + li('M-7,-68Q0,-62 7,-68', DUNKEL, 2.6) + r(-84, -52, 168, 14, '#8C7BD9', 6) + r(-76, -42, 152, 66, '#3D2F75', 8) + c(-44, -57, 20, '#22223A') + c(44, -57, 20, '#22223A') + c(-44, -57, 7, '#E85D8A') + c(44, -57, 7, '#57D0E0') + ''.join(r(x, 14 - h, 11, h, f, 3) for x, h, f in [(-58, 20, '#57D0E0'), (-40, 38, '#7DC66B'), (-22, 28, '#FFC23C'), (-4, 44, '#E85D8A'), (14, 26, '#B07FE0'), (32, 36, '#57D0E0'), (50, 18, '#7DC66B')]), 566, 380, 1.08)
    for x in (430, 706):
        t += r(x - 32, 270, 64, 116, '#22223A', 8) + c(x, 346, 24, '#4A4672') + c(x, 346, 12, '#8C7BD9') + c(x, 294, 13, '#4A4672') + c(x, 294, 6, '#8C7BD9')
    brille = ''.join(stern(x, -130, 21, '#E85D8A') for x in (-25, 25)) + li('M-8,-132H8', '#E85D8A', 5) + li('M-32,-136L-24,-140M18,-136L26,-140', '#FFF', 3.5, 'opacity=".8"')
    return t + figur(200, 440, 1.18, arme='winken', hut=brille) + noten([(74, 190, '#57D0E0', 1, -10), (356, 220, '#FFD45C', .9, 10), (760, 262, '#F27AB8', .9, 8)])


szene('disko', 'Disko', disko(), '#FFFFFF', '#1E1238', '#2A1B4E', x=590, breite=400)


# ---------- schreiben
def main():
    ZIEL.mkdir(parents=True, exist_ok=True)
    for kennung, name, inhalt, schrift, rand, grund, x, y, breite in SZENEN:
        kopf = f'<!--{name}|{x}|{y}|{breite}|{schrift}|{rand}|{grund}-->\n'
        text = kopf + f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 480" width="800" height="480">{inhalt}<!--text--></svg>\n'
        (ZIEL / f'{kennung}.svg').write_text(text, encoding='utf-8', newline='\n')
    print(len(SZENEN), 'Szenen,', sum(f.stat().st_size for f in ZIEL.glob('*.svg')) // 1024, 'KB')


if __name__ == '__main__':
    main()
