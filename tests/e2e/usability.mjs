// Browser-Test: Punkte aus dem Usability-Report vom 23.12.2026, die die Eltern-Seite betreffen (U-02, U-07, U-12,
// U-13, U-14, U-15). Jede Prüfung beschreibt das gewünschte Verhalten.
//
// Läuft wie eltern.mjs gegen eine frische Box ohne Display mit erfundenen Daten (tests/e2e/lauf.sh), in GitHub
// Actions bei jedem Build. Umgebung: BASE, LOGIN, BROWSER (siehe eltern.mjs).

import { chromium } from 'playwright'

const BASE = process.env.BASE || 'http://localhost:8099'
const LOGIN = process.env.LOGIN || ''
const fehler = []
let bestanden = 0

const browser = await chromium.launch(process.env.BROWSER ? { channel: process.env.BROWSER } : {})
const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'de-DE' })
const page = await ctx.newPage()
const HIER = new URL(BASE).hostname
await ctx.route((u) => u.protocol.startsWith('http') && u.hostname !== HIER, (r) => r.abort())
page.on('pageerror', (e) => fehler.push(`JavaScript-Fehler: ${e.message}`))

const warte = (ms) => page.waitForTimeout(ms)
const text = async (s = '#content') => (await page.locator(s).innerText({ timeout: 3000 }).catch(() => '')) || ''
const geh = async (id, ms = 900) => {
  await page.evaluate((s) => (location.hash = `#/${s}`), id)
  await warte(ms)
}
const api = (pfad, o) =>
  page.evaluate(
    async ([pfad, o]) => {
      const csrf = (await (await fetch('/api/session')).json()).csrf || ''
      const r = await fetch(pfad, { method: o?.method || 'GET', headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: o?.body ? JSON.stringify(o.body) : undefined })
      const t = await r.text()
      try {
        return { s: r.status, b: JSON.parse(t) }
      } catch {
        return { s: r.status, b: t.slice(0, 200) }
      }
    },
    [pfad, o],
  )
const schliessen = async () => {
  await page.keyboard.press('Escape').catch(() => {})
  await warte(200)
}

async function fall(name, f) {
  try {
    const [gut, info] = await f()
    if (gut) bestanden++
    else fehler.push(`${name}: ${info ?? ''}`)
  } catch (e) {
    fehler.push(`${name}: Abbruch ${e.message.split('\n')[0]}`)
  }
  await schliessen()
}

try {
  await page.goto(`${BASE}/${LOGIN}`)
  await page.waitForSelector('#tabbar .tab', { timeout: 10000 })
  await warte(900)
  await api('/api/setup/done', { method: 'POST' })
  await geh('start', 1200)

  await fall('U-12 Tageslimit aufgebraucht: eine Frage „Weiter hören lassen?“ mit 15 / 30 / 60 min', async () => {
    // (0 Minuten an jedem Tag: gleich aufgebraucht)
    const r = await api('/api/playtime', { method: 'PUT', body: { limit: { enabled: true, minutes: [0, 0, 0, 0, 0, 0, 0] } } })
    if (r.s !== 200) return [false, `Regeln: ${r.s} ${JSON.stringify(r.b)}`]
    await geh('bibliothek', 300)
    await geh('start', 2500)
    const knoepfe = await page.locator('#unlock [data-unlock]').allInnerTexts()
    const bonus = await page.locator('#q-bonus').count()
    if (knoepfe.join('|') !== '15 min|30 min|60 min' || bonus) return [false, `Knöpfe: ${knoepfe.join('|')}, +15 min daneben: ${bonus}`]
    await page.locator('#unlock [data-unlock="30"]').click()
    await warte(1500)
    const st = (await api('/api/state')).b.playtime
    const frei = st.allow_until - Date.now() / 1000
    await geh('bibliothek', 300)
    await geh('start', 1500)
    const weg = await page.locator('#unlock').count()
    await api('/api/playtime', { method: 'PUT', body: { limit: { enabled: false } } })
    return [frei > 25 * 60 && frei <= 30 * 60 + 5 && weg === 0, `frei für ${Math.round(frei / 60)} min, Frage noch da: ${weg}`]
  })

  await fall('U-12 Ohne Sperre keine Frage', async () => {
    await geh('bibliothek', 300)
    await geh('start', 1500)
    return [(await page.locator('#unlock').count()) === 0, 'Frage ohne Sperre']
  })

  await fall('U-02 Verbundenes WLAN löschen: Warnung, dass die Box danach offline ist', async () => {
    await geh('wlan', 1500)
    const zeilen = page.locator('#content .entry')
    const n = await zeilen.count()
    let verbunden = ''
    let anderes = ''
    for (let i = 0; i < n; i++) {
      const z = zeilen.nth(i)
      if (!(await z.locator('[data-forget]').count())) continue
      await z.locator('[data-forget]').click()
      await warte(300)
      const t = await text('#sheet')
      if ((await z.innerText()).includes('verbunden')) verbunden = t
      else anderes = t
      await page.click('#c-no')
      await warte(200)
    }
    const warnung = 'Die Box ist dann ohne Internet und vom Handy nicht mehr erreichbar. Neu verbinden geht nur am Display der Box.'
    // (ein anderes gespeichertes WLAN gibt es nicht immer; wenn, dann ohne diese Warnung)
    return [verbunden.includes(warnung) && verbunden.includes('Löschen') && !anderes.includes('ohne Internet'), `verbunden: „${verbunden}“ / anderes: „${anderes}“`]
  })

  await fall('U-14 „Anderes WLAN“: verstecktes WLAN und WPS', async () => {
    await geh('wlan', 1500)
    await page.click('#w-other')
    await warte(300)
    const t = await text('#sheet')
    if (!t.includes('Verstecktes WLAN') || !t.includes('WPS')) return [false, t]
    await page.click('#w-wps')
    await warte(800)
    const wps = await text('#sheet')
    return [wps.includes('WPS-Taste'), wps]
  })

  await fall('U-14 Suchwörter „WPS“ und „WLAN hinzufügen“ führen auf eine Seite mit „Anderes WLAN“', async () => {
    const treffer = []
    for (const wort of ['WPS', 'WLAN hinzufügen']) {
      await geh('einstellungen', 900)
      await page.fill('#set-q', wort)
      await warte(500)
      const ziel = page.locator('#set-hits [data-hit="wlan"]').first()
      if (!(await ziel.count())) {
        treffer.push(`${wort}: kein Treffer`)
        continue
      }
      await ziel.click()
      await warte(1500)
      if (!(await page.locator('#w-other').count())) treffer.push(`${wort}: Seite ohne „Anderes WLAN“`)
    }
    return [treffer.length === 0, treffer.join(', ')]
  })

  await fall('U-15 WLAN-Passwort: Hinweis auf 8 Zeichen, das Fenster bleibt offen, die Meldung steht darunter', async () => {
    await geh('wlan', 1500)
    const zeilen = page.locator('#content .entry')
    let knopf = null
    for (let i = 0; i < (await zeilen.count()); i++) {
      const z = zeilen.nth(i)
      if ((await z.innerText()).includes('Nachbar-WLAN') && (await z.locator('[data-net]').count())) knopf = z.locator('[data-net]')
    }
    // (Nachbar-WLAN ist gespeichert: dann verbindet die Box ohne Frage; erst löschen)
    if (!knopf) return [false, 'Nachbar-WLAN nicht in der Liste']
    const z = zeilen.filter({ hasText: 'Nachbar-WLAN' })
    if (await z.locator('[data-forget]').count()) {
      await z.locator('[data-forget]').click()
      await page.click('#c-yes')
      await warte(1500)
    }
    await page.locator('#content .entry', { hasText: 'Nachbar-WLAN' }).locator('[data-net]').click()
    await warte(300)
    const hilfe = await text('#sheet')
    await page.fill('#w-pw', 'kurz')
    await page.click('#w-go')
    await warte(300)
    const offen = await page.locator('#sheet').isVisible()
    const meldung = await page.locator('#w-msg').innerText()
    const eingabe = await page.locator('#w-pw').inputValue()
    if (!hilfe.includes('Mindestens 8 Zeichen') || !offen || !meldung.includes('mindestens 8 Zeichen') || eingabe !== 'kurz') return [false, `Hilfe: ${hilfe.includes('Mindestens 8')}, offen: ${offen}, Meldung „${meldung}“, Eingabe „${eingabe}“`]
    await page.fill('#w-pw', 'erfunden123')
    await page.click('#w-go')
    await page.waitForFunction(() => document.querySelector('#sheet')?.hidden, null, { timeout: 20000 }).catch(() => {})
    return [await page.locator('#sheet').isHidden(), 'nach dem Verbinden noch offen']
  })

  await fall('U-15 Offenes WLAN: keine Frage nach dem Passwort', async () => {
    await geh('wlan', 1500)
    await page.locator('#content .entry', { hasText: 'Gast' }).locator('[data-net]').click()
    await warte(500)
    return [!(await page.locator('#w-pw').count()), 'Passwortfeld beim offenen WLAN']
  })

  await fall('U-07 Satz zum Hinweis am Display einstellbar', async () => {
    await geh('sprachausgabe', 1500)
    const da = await page.locator('#sp-hint').count()
    const ab = await page.locator('#text_hint').getAttribute('placeholder')
    await page.fill('#text_hint', 'Ruf bitte Oma.')
    await page.locator('#text_hint').dispatchEvent('change')
    await warte(800)
    const st = (await api('/api/settings')).b.speech
    return [da === 1 && ab === 'Das geht gerade nicht. Hol bitte Mama oder Papa.' && st.text_hint === 'Ruf bitte Oma.' && st.hint === true, `Schalter ${da}, ab Werk „${ab}“, gespeichert „${st.text_hint}“`]
  })

  await fall('U-13 Schalter erklärt: gilt für die Folgenliste, „Weiterhören“ immer an der Stelle', async () => {
    await geh('display', 1500)
    const t = await text()
    return [t.includes('Unter „Weiterhören“ am Display geht es immer an der gemerkten Stelle weiter.'), 'Hinweis fehlt']
  })
} catch (e) {
  fehler.push(`Abbruch: ${e.message}`)
} finally {
  await browser.close()
}

console.log(`Usability: ${bestanden} Prüfungen bestanden, ${fehler.length} Fehler`)
for (const f of fehler) console.log(`  FEHLER  ${f}`)
if (fehler.length) {
  if (process.env.GITHUB_ACTIONS) console.log(`::error title=Usability::${fehler.join(' / ').slice(0, 900)}`)
  process.exit(1)
}
