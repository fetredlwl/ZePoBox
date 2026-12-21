"""Eigenes Hintergrundbild „Weltkugel“ (800 × 480): Erde von links unten im All, Sonnenaufgang am Rand."""
import random, math, sys

random.seed(7)
W, H = 800, 480
CX, CY, R = 60, 620, 560          # Erde: Mittelpunkt unterhalb links, großer Radius
SUN = (420, 186)                   # Sonne knapp hinter dem Rand

out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}">', '<defs>',
       '<radialGradient id="space" cx="0.6" cy="0.3" r="0.9"><stop offset="0" stop-color="#0a0d1a"/><stop offset="1" stop-color="#020308"/></radialGradient>',
       # Meer: zur Sonne hin heller
       f'<radialGradient id="sea" gradientUnits="userSpaceOnUse" cx="{SUN[0]}" cy="{SUN[1]+40}" r="{R*1.25}">'
       '<stop offset="0" stop-color="#4a88db"/><stop offset="0.2" stop-color="#2257ad"/><stop offset="0.55" stop-color="#0e3178"/><stop offset="1" stop-color="#041030"/></radialGradient>',
       # Nachtseite unten links
       f'<radialGradient id="night" gradientUnits="userSpaceOnUse" cx="{SUN[0]}" cy="{SUN[1]}" r="{R*1.1}">'
       '<stop offset="0.45" stop-color="#000" stop-opacity="0"/><stop offset="1" stop-color="#000" stop-opacity="0.55"/></radialGradient>',
       f'<radialGradient id="glow" gradientUnits="userSpaceOnUse" cx="{SUN[0]}" cy="{SUN[1]}" r="260">'
       '<stop offset="0" stop-color="#ffffff"/><stop offset="0.06" stop-color="#fff6d8"/><stop offset="0.18" stop-color="#ffd27a" stop-opacity="0.75"/>'
       '<stop offset="0.45" stop-color="#c88a2a" stop-opacity="0.25"/><stop offset="1" stop-color="#c88a2a" stop-opacity="0"/></radialGradient>',
       f'<linearGradient id="ray" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#ffe6a8" stop-opacity="0.55"/><stop offset="1" stop-color="#ffe6a8" stop-opacity="0"/></linearGradient>',
       f'<clipPath id="earth"><circle cx="{CX}" cy="{CY}" r="{R}"/></clipPath>',
       '<filter id="soft" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="6"/></filter>',
       '<filter id="cloud" x="-30%" y="-60%" width="160%" height="220%"><feGaussianBlur stdDeviation="2.6"/></filter>',
       '<filter id="tiny" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="3"/></filter>',
       '<filter id="haze" x="-60%" y="-120%" width="220%" height="340%"><feGaussianBlur stdDeviation="14"/></filter>',
       '</defs>',
       f'<rect width="{W}" height="{H}" fill="url(#space)"/>']

# Sterne (nicht auf der Erde)
stars = []
for _ in range(260):
    x, y = random.uniform(0, W), random.uniform(0, H)
    if math.hypot(x - CX, y - CY) < R + 18:
        continue
    r = random.choice([0.5, 0.6, 0.7, 0.8, 1.0, 1.3])
    o = random.uniform(0.35, 0.95)
    stars.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r}" fill="#fff" opacity="{o:.2f}"/>')
out += stars

# Sonnenstrahlen hinter der Erde
rays = ['<g opacity="0.9">']
for i in range(26):
    a = random.uniform(-175, 5)
    ln = random.uniform(140, 330)
    w = random.uniform(1.2, 3.2)
    rays.append(f'<rect x="{SUN[0]}" y="{SUN[1]-w/2:.1f}" width="{ln:.0f}" height="{w:.1f}" fill="url(#ray)" '
                f'transform="rotate({a:.1f} {SUN[0]} {SUN[1]})"/>')
rays.append('</g>')
out += rays
out.append(f'<circle cx="{SUN[0]}" cy="{SUN[1]}" r="260" fill="url(#glow)"/>')

# Atmosphäre: blauer Saum um die Erde
out.append(f'<circle cx="{CX}" cy="{CY}" r="{R+10}" fill="none" stroke="#3d8cff" stroke-width="22" opacity="0.35" filter="url(#haze)"/>')
out.append(f'<circle cx="{CX}" cy="{CY}" r="{R+2}" fill="none" stroke="#7fb8ff" stroke-width="5" opacity="0.8" filter="url(#soft)"/>')
out.append(f'<circle cx="{CX}" cy="{CY}" r="{R}" fill="url(#sea)"/>')

# Land und Wolken (auf die Erde beschnitten)
g = ['<g clip-path="url(#earth)">']


def blob(cx, cy, rx, ry, n=9, jitter=0.35):
    pts = []
    for k in range(n):
        t = 2 * math.pi * k / n
        f = 1 + random.uniform(-jitter, jitter)
        pts.append((cx + rx * f * math.cos(t), cy + ry * f * math.sin(t)))
    d = f'M {pts[0][0]:.1f} {pts[0][1]:.1f} '
    for k in range(n):
        p0, p1 = pts[k], pts[(k + 1) % n]
        mx, my = (p0[0] + p1[0]) / 2, (p0[1] + p1[1]) / 2
        d += f'Q {p0[0]:.1f} {p0[1]:.1f} {mx:.1f} {my:.1f} '
    return d + 'Z'


# Kontinente: grün-braun nahe dem hellen Rand (rechts), Eis oben links
for (x, y, rx, ry, col) in [(455, 330, 45, 85, '#4f7a3a'), (490, 420, 40, 50, '#8a7a4e'), (430, 270, 26, 34, '#5d8445'),
                            (505, 470, 50, 30, '#a08a5a'), (40, 120, 95, 38, '#dfe8f2'), (175, 118, 70, 24, '#e9eff7'),
                            (95, 170, 70, 22, '#9fb6cf')]:
    g.append(f'<path d="{blob(x, y, rx, ry)}" fill="{col}" opacity="0.55" filter="url(#tiny)"/>')
# Wolken: viele kleine, schräge Schlieren, dichter zur Mitte
for _ in range(140):
    x = random.uniform(-40, 560)
    y = random.uniform(70, 490)
    d = math.hypot(x - CX, y - CY)
    if d > R - 6:
        continue
    rx = random.uniform(8, 42)
    ry = random.uniform(3, 10)
    g.append(f'<path d="{blob(x, y, rx, ry, 8, 0.5)}" fill="#ffffff" opacity="{random.uniform(0.18, 0.55):.2f}" '
             f'filter="url(#cloud)" transform="rotate({random.uniform(-35, 15):.0f} {x:.0f} {y:.0f})"/>')
for _ in range(10):
    x, y = random.uniform(0, 480), random.uniform(120, 470)
    if math.hypot(x - CX, y - CY) < R - 30:
        g.append(f'<path d="{blob(x, y, random.uniform(50, 110), random.uniform(18, 40), 8, 0.4)}" fill="#dfe9f7" opacity="0.22" filter="url(#haze)"/>')
g.append(f'<rect width="{W}" height="{H}" fill="url(#night)"/>')
g.append('</g>')
out += g
# Glanz der Sonne über dem Rand
out.append(f'<circle cx="{SUN[0]}" cy="{SUN[1]}" r="34" fill="#fff" opacity="0.85" filter="url(#soft)"/>')
out.append('</svg>')
open(sys.argv[1], 'w', encoding='utf-8', newline='\n').write('\n'.join(out) + '\n')
print('ok')
