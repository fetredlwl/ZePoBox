"""Erzeugt src/themes_data.rs aus den Theme-Dateien des Forks und kopiert Platzhalter-Cover und Maskottchen."""
import re, shutil, sys, os

fork = sys.argv[1]   # .../MuPiBox/themes
repo = sys.argv[2]   # .../zepobox

# (id, deutscher Name, hell, alt-Theme mit Leiste)
THEMES = [
    ('sonnenhof', 'Sonnenhof', True, False),
    ('earth', 'Weltkugel', False, True),
    ('blue', 'Blau', True, True),
    ('chocolate', 'Schokolade', True, True),
    ('cinema', 'Kino', False, True),
    ('danger', 'Signalgelb', True, True),
    ('dark', 'Dunkel', False, True),
    ('darkred', 'Dunkelrot', True, True),
    ('deepblue', 'Tiefblau', False, True),
    ('green', 'Grün', True, True),
    ('light', 'Hell', True, True),
    ('mint', 'Mint', True, True),
    ('orange', 'Orange', True, True),
    ('pink', 'Rosa', True, True),
    ('purple', 'Lila', True, True),
    ('red', 'Rot', True, True),
    ('vintage', 'Vintage', False, True),
    ('wood', 'Holz', False, True),
    ('xmas', 'Weihnachten', False, True),
]

KEYS = ['night', 'night-2', 'night-3', 'night-4', 'shadow', 'cream', 'ring', 'ink', 'lavender', 'apricot',
        'apricot-shadow', 'moon', 'rose', 'on-bg', 'overlay', 'band', 'on-band', 'on-band-2', 'btn', 'on-btn',
        'tab-idle', 'on-pill']


def argb(v):
    v = v.strip()
    m = re.fullmatch(r'#([0-9a-fA-F]{6})', v)
    if m:
        return 0xFF000000 | int(m.group(1), 16)
    m = re.fullmatch(r'#([0-9a-fA-F]{3})', v)
    if m:
        return 0xFF000000 | int(''.join(c * 2 for c in m.group(1)), 16)
    m = re.fullmatch(r'rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([0-9.]+)\s*\)', v)
    if m:
        r, g, b = (int(m.group(i)) for i in (1, 2, 3))
        a = round(float(m.group(4)) * 255)
        return (a << 24) | (r << 16) | (g << 8) | b
    raise ValueError(v)


def root_vars(css):
    css = re.sub(r'/\*.*?\*/', '', css, flags=re.S)
    block = re.search(r':root\s*\{(.*?)\}', css, re.S).group(1)
    return dict(re.findall(r'--km-([a-z0-9-]+):\s*([^;]+);', block))


def mix(a, b, t):
    """a * (1 - t) + b * t, deckend"""
    ch = lambda c, s: (c >> s) & 0xFF
    out = 0xFF000000
    for s in (16, 8, 0):
        out |= round(ch(a, s) * (1 - t) + ch(b, s) * t) << s
    return out


rows = []
for tid, label, light, legacy in THEMES:
    v = root_vars(open(os.path.join(fork, tid + '.css'), encoding='utf-8').read())
    c = {k: argb(v[k]) for k in KEYS if k in v}
    if 'band' not in c:
        c['band'] = c['night-2']
    # abgeleitete Werte wie in km-round2.scss
    if tid == 'sonnenhof':
        c['range-track'] = 0x24000000
        c['row'] = 0xFFEAF3F8
        c['on-row'] = c['ink']
        c['sheet'] = c['night-2']
        c['seek'] = c['night-2']
        c['on-seek'] = c['on-pill']
        c['lock-bg'] = c['overlay']
        c['lock-shade'] = 0x00000000
    else:
        # alte Themes: Zeitleiste night-3 (nur „light“ grau), Zeilen wie .tracklist ion-item, Blatt deckend (--km-sheet)
        c['range-track'] = 0x24000000 if tid == 'light' else c['night-3']
        c['row'] = c['night-3']
        c['on-row'] = c['cream']
        c['sheet'] = c['night'] if (c['night'] >> 24) == 0xFF else 0xFF05070F
        # spulen: in der Knopffarbe, etwas heller (color-mix 75 % mit durchsichtig)
        c['seek'] = (round(0.75 * 255) << 24) | (c['btn'] & 0xFFFFFF)
        c['on-seek'] = c['on-btn']
        if tid == 'earth':
            c['lock-bg'] = c['night']
            c['lock-shade'] = c['overlay']
        else:
            c['lock-bg'] = c['overlay'] if (c['overlay'] >> 24) == 0xFF else c['night']
            c['lock-shade'] = 0x00000000
    dest = os.path.join(repo, 'ui', 'assets', 'themes', tid)
    os.makedirs(dest, exist_ok=True)
    for f in ('cover-platzhalter.svg', 'maskottchen.svg'):
        shutil.copyfile(os.path.join(fork, tid, f), os.path.join(dest, f))
    rows.append((tid, label, light, legacy, c))

FIELDS = KEYS + ['range-track', 'row', 'on-row', 'sheet', 'seek', 'on-seek', 'lock-bg', 'lock-shade']
out = ['// Erzeugt aus den Theme-Dateien des MuPiBox-Forks (themes/*.css, MIT). Nicht von Hand ändern.',
       '// Farben als 0xAARRGGBB.', '',
       '#[derive(Debug, Clone, Copy)]', 'pub struct Colors {']
for f in FIELDS:
    out.append(f'    pub {f.replace("-", "_")}: u32,')
out += ['}', '', '#[derive(Debug, Clone, Copy)]', 'pub struct Theme {', '    pub id: &\'static str,',
        '    pub label: &\'static str,', '    /// helles Theme (dunkle Schrift auf dem Hintergrund)', '    pub light: bool,',
        '    /// altes Theme der Box im km-Aufbau: Leiste unter der Kopfzeile, Fläche hinter den Player-Knöpfen',
        '    pub legacy: bool,', '    pub colors: Colors,', '    pub cover: &\'static [u8],', '    pub mascot: &\'static [u8],', '}', '',
        'pub const THEMES: &[Theme] = &[']
for tid, label, light, legacy, c in rows:
    out.append('    Theme {')
    out.append(f'        id: "{tid}",')
    out.append(f'        label: "{label}",')
    out.append(f'        light: {str(light).lower()},')
    out.append(f'        legacy: {str(legacy).lower()},')
    out.append('        colors: Colors {')
    for f in FIELDS:
        out.append(f'            {f.replace("-", "_")}: 0x{c[f]:08X},')
    out.append('        },')
    out.append(f'        cover: include_bytes!("../ui/assets/themes/{tid}/cover-platzhalter.svg"),')
    out.append(f'        mascot: include_bytes!("../ui/assets/themes/{tid}/maskottchen.svg"),')
    out.append('    },')
out.append('];')
open(os.path.join(repo, 'src', 'themes_data.rs'), 'w', encoding='utf-8', newline='\n').write('\n'.join(out) + '\n')
print(len(rows), 'Themes')
