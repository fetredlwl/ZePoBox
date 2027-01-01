// Browser-Test der Eltern-App (Teil des Testkonzepts, docs/testkonzept.md, Ebene 4).
//
// Läuft gegen eine Box ohne Display im Simulationsmodus (`zepobox --ohne-display config.toml`), in GitHub Actions
// bei jedem Build und am PC mit `tests/e2e/lauf.sh`. Nur erfundene Daten (fixtures/).
//
// Umgebung: BASE (z. B. http://localhost:8099), LOGIN (der Teil „#login=…“ aus dem Protokoll der Box),
// BROWSER (leer: Chromium von Playwright; „msedge“ oder „chrome“: der installierte Browser).
//
// NUR=neuladen: nach dem Anmelden nur diese eine Prüfung (geht schnell); NUR=diagnose: dazu Diagnose und Home Assistant.
//
// Prüft: Anmeldung, jede Seite lädt ohne Fehler, die wichtigsten Abläufe, Schutz der Schnittstellen.

import { readFileSync } from 'node:fs'
import { chromium } from 'playwright'

const BASE = process.env.BASE || 'http://localhost:8099'
const LOGIN = process.env.LOGIN || ''
const fehler = []
const FERTIG = new Error('fertig')
const ok = []

function pruefe(bedingung, text) {
  if (bedingung) ok.push(text)
  else fehler.push(text)
}

// Alle Seiten aus app.js (PAGES): jede neue Seite wird so von selbst mitgeprüft
const appJs = readFileSync(process.env.APP_JS || new URL('../../web/app.js', import.meta.url), 'utf8')
const block = appJs.slice(appJs.indexOf('const PAGES = {'), appJs.indexOf('\n}\n', appJs.indexOf('const PAGES = {')))
const seiten = [...block.matchAll(/^ {2}([a-z]+): \{/gm)].map((m) => m[1])
pruefe(seiten.length >= 20, `Seiten gefunden: ${seiten.length}`)

const browser = await chromium.launch(process.env.BROWSER ? { channel: process.env.BROWSER } : {})
const context = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'de-DE' })
const page = await context.newPage()
// (Bilder fremder Server – Apple, ARD, Spotify – gibt es hier nicht: der Test hängt nicht am Internet)
const PUNKT = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')
const HIER = new URL(BASE).hostname
await page.route((u) => u.protocol.startsWith('http') && u.hostname !== HIER, (r) => (r.request().resourceType() === 'image' ? r.fulfill({ contentType: 'image/png', body: PUNKT }) : r.continue()))
page.on('pageerror', (e) => fehler.push(`JavaScript-Fehler: ${e.message}`))
// (nur solange eine Prüfung selbst mit einem Fehler der Box antwortet)
let absicht = ''
// (nur solange eine Prüfung die Leitung selbst kappt)
let gekappt = false
page.on('console', (m) => {
  if (gekappt && /ERR_FAILED|Die Box antwortet nicht/.test(m.text())) return
  // (abgewiesene Anfragen 4xx gehören zu den Prüfungen; alles andere ist ein Fehler)
  // (die übergroße Anfrage unten: die Box darf die Leitung trennen, bevor alles gesendet ist)
  const getrennt = m.location().url.endsWith('/api/media/resolve') && /ERR_CONNECTION/.test(m.text())
  // (die Seite Verschlüsselung probiert, ob das Gerät dem Zertifikat der Box traut: hier noch nicht)
  const probe = m.location().url.endsWith('/manifest.webmanifest') && /ERR_CERT_AUTHORITY_INVALID/.test(m.text())
  if (absicht && m.location().url.endsWith(absicht) && /status of 500/.test(m.text())) return
  if (m.type() === 'error' && !getrennt && !probe && !/status of 4\d\d/.test(m.text())) fehler.push(`Konsole: ${m.text()} (${m.location().url.replace(BASE, '')})`)
})
page.on('response', (r) => {
  if (absicht && r.url().endsWith(absicht)) return
  if (r.status() >= 500 && !r.url().includes('/api/diagnose/senden')) fehler.push(`Antwort ${r.status()}: ${new URL(r.url()).pathname}`)
})

const text = async (sel = '#content') => (await page.locator(sel).innerText({ timeout: 5000 }).catch(() => '')) || ''
const warte = (ms) => page.waitForTimeout(ms)
const toasts = async () => (await page.locator('.toast').allInnerTexts()).join(' | ')
// (auf die Meldung warten statt eine feste Zeit: Der Rechner bei GitHub ist manchmal langsam)
const meldung = async (wort) => {
  for (let i = 0; i < 80; i++) {
    if ((await toasts()).includes(wort)) return true
    await warte(100)
  }
  return false
}

try {
  // --- 1. Ohne Anmeldung: nur die Anmeldeseite
  await page.goto(`${BASE}/`)
  await warte(800)
  pruefe((await text()).includes('Code'), 'ohne Anmeldung: Anmeldeseite')
  await page.click('#manual-btn')
  pruefe((await text()).includes('Erste Schritte'), 'Handbuch ohne Anmeldung')

  // --- 2. Anmelden mit dem Einmal-Link (wie der QR-Code am Display)
  pruefe(/^#login=[0-9a-f]{64}$/.test(LOGIN), 'Einmal-Link aus dem Protokoll')
  await page.goto(`${BASE}/${LOGIN}`)
  await page.waitForSelector('#tabbar .tab', { timeout: 10000 })
  await warte(900)
  // (eine neue Box führt nach dem Anmelden in die Einrichtung)
  pruefe(page.url().endsWith('#/einrichten') && (await text()).includes('Spotify verbinden'), 'neue Box: Einrichtung nach dem Anmelden')
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(1200)
  pruefe((await text()).includes('Sofort-Aktionen'), 'Startseite mit Sofort-Aktionen')
  pruefe(!page.url().includes('login='), 'der Einmal-Link ist aus der Adresse genommen')

  // Die Box hat nach einem Update eine andere Seite: Eine offene alte lädt sich neu, aber nicht mitten in einer Eingabe
  let geladen = 0
  const zaehlen = () => geladen++
  page.on('load', zaehlen)
  // (nur die nächste Antwort: Nach dem Neuladen passen Seite und Box wieder zusammen)
  const andereSeite = () =>
    page.route('**/api/state', async (r) => {
      const a = await r.fetch()
      await r.fulfill({ response: a, headers: { ...a.headers(), 'x-seite': 'neu' } })
    }, { times: 1 })
  await warte(5000)
  pruefe(geladen === 0, `Seite unverändert: lädt nicht neu (${geladen})`)
  await andereSeite()
  await page.waitForEvent('load', { timeout: 9000 }).catch(() => {})
  await warte(5000)
  // (eine neue Box führt beim Laden wieder in die Einrichtung)
  pruefe(geladen === 1 && (await text()).includes('Spotify verbinden'), `Box aktualisiert: die offene Seite lädt sich einmal neu (${geladen})`)
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(1200)
  geladen = 0
  await page.evaluate(() => document.body.dispatchEvent(new Event('input', { bubbles: true })))
  await andereSeite()
  await warte(6000)
  pruefe(geladen === 0, 'Box aktualisiert: nicht mitten in einer Eingabe neu laden')
  await page.evaluate(() => (location.hash = '#/rechtliches'))
  await warte(2500)
  pruefe(geladen === 1 && page.url().endsWith('#/rechtliches') && (await text()).length > 100, `… sondern beim nächsten Seitenwechsel (${geladen})`)
  page.off('load', zaehlen)
  // Genau der Fehler von damals: eine alte Seite schickt eine Anfrage, die die Box nicht mehr versteht
  const alt = await page.evaluate(async () => {
    const csrf = (await (await fetch('/api/session')).json()).csrf
    const r = await fetch('/api/update', { method: 'POST', headers: { 'X-CSRF': csrf } })
    return { status: r.status, json: (r.headers.get('content-type') || '').includes('json') }
  })
  pruefe(alt.status === 415 && !alt.json, `Update aus einer alten Seite: abgelehnt, die Seite rät zum Neuladen (${alt.status})`)
  if (process.env.NUR === 'neuladen') throw FERTIG

  // Programmfehler der Seite: In der Diagnose-Datei stehen nur Datei und Zeile, nie ein Text (NUR=diagnose: bis hier)
  await page.evaluate(() => dispatchEvent(new ErrorEvent('error', { error: { stack: 'Error: Geheimer Titel\n    at x (http://box/app.js?v=1:4711:5)' } })))
  await page.evaluate(async () => {
    const csrf = (await (await fetch('/api/session')).json()).csrf
    await fetch('/api/diagnose/seite', { method: 'POST', headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: JSON.stringify({ datei: 'Geheimer Titel', zeile: 4712 }) })
  })
  let diagnose = ''
  for (let i = 0; i < 10 && !diagnose.includes('4712'); i++) {
    await warte(300)
    diagnose = await page.evaluate(async () => (await fetch('/api/diagnose/datei')).text())
  }
  const seitenfehler = diagnose.split('\n').filter((z) => z.includes('SEITE_FEHLER'))
  pruefe(seitenfehler.some((z) => z.includes('"app"') && z.includes('4711')) && seitenfehler.some((z) => z.includes('"sonstige"') && z.includes('4712')), 'Diagnose-Datei: Fehler der Seite mit Datei und Zeile')
  pruefe(diagnose !== '' && !diagnose.includes('Geheimer'), 'Diagnose-Datei: kein Text aus der Meldung')
  await page.evaluate(() => (location.hash = '#/zustand'))
  await page.waitForSelector('a[href="/api/diagnose/datei"]', { timeout: 5000 })
  const [diagnoseDatei] = await Promise.all([page.waitForEvent('download'), page.click('a[href="/api/diagnose/datei"]')])
  pruefe(diagnoseDatei.suggestedFilename() === 'zepobox-diagnose.jsonl', 'Diagnose-Datei: lässt sich herunterladen')

  // Home Assistant ein- und wieder ausschalten: Erst dann horcht die Box, danach nicht mehr
  const ha = () => page.evaluate(async () => (await (await fetch('/api/ha')).json()))
  await page.evaluate(() => (location.hash = '#/homeassistant'))
  await page.waitForSelector('#ha-on', { state: 'attached', timeout: 5000 })
  const haAus = await ha()
  pruefe(!haAus.enabled && !haAus.listening && !(await page.locator('#ha-key').count()), 'Home Assistant: ab Werk aus')
  const [haAntwort] = await Promise.all([page.waitForResponse((r) => r.url().endsWith('/api/ha/enabled')), page.check('#ha-on', { force: true })])
  await page.waitForSelector('#ha-key', { timeout: 15000 }).catch(() => {})
  const haAn = await ha()
  pruefe(haAntwort.ok() && haAn.enabled && haAn.listening && (await page.locator('#ha-key').count()) === 1, 'Home Assistant: eingeschaltet, Schlüssel zum Koppeln da')
  await page.uncheck('#ha-on', { force: true })
  await page.waitForSelector('#ha-key', { state: 'detached', timeout: 8000 }).catch(() => {})
  const haWieder = await ha()
  pruefe(!haWieder.enabled && !haWieder.listening, 'Home Assistant: wieder aus')
  if (process.env.NUR === 'diagnose') throw FERTIG

  // --- 3. Jede Seite lädt, zeigt etwas und meldet keinen Fehler
  for (const id of seiten) {
    if (id === 'einrichten') continue // (führt nach der Einrichtung zur Startseite)
    const vorher = fehler.length
    await page.evaluate((s) => (location.hash = `#/${s}`), id)
    await warte(900)
    // (auf einem vollen Rechner antwortet die Box später)
    for (let i = 0; i < 40 && (await text()).trim().length <= 20; i++) await warte(250)
    const t = await text()
    pruefe(t.trim().length > 20, `Seite ${id}: zeigt Inhalt`)
    // (GitHub lässt nur 60 Anfragen je Stunde zu: Dann sagt die Seite das zu Recht)
    pruefe(!/Das hat nicht geklappt|nicht erreichbar|Bitte anmelden/.test(t.replace('GitHub ist gerade nicht erreichbar', '')), `Seite ${id}: keine Fehlermeldung`)
    if (fehler.length > vorher) fehler.push(`(auf Seite ${id})`)
  }

  // Schnell weitertippen, während die Box noch antwortet: die Seite von eben schreibt nicht in die neue hinein
  await page.route('**/api/spotify', async (r) => {
    await warte(1200)
    await r.continue().catch(() => {})
  })
  for (const langsam of ['bibliothek', 'spotify']) {
    await page.evaluate((s) => (location.hash = `#/${s}`), langsam)
    await warte(150)
    await page.evaluate(() => (location.hash = '#/rechtliches'))
    await warte(300)
    const gleich = await text()
    await warte(1800)
    pruefe(gleich.length > 100 && (await text()) === gleich, `Schnell weiter: „${langsam}“ schreibt nicht in die nächste Seite`)
  }
  await page.unroute('**/api/spotify')

  // --- 4. Abläufe
  // Bibliothek: die erfundenen Beispiele sind da; ein Eintrag lässt sich umbenennen und zurückbenennen
  await page.evaluate(() => (location.hash = '#/bibliothek'))
  await warte(900)
  // (eine Gruppe je Künstler; „Ivo“ hat nur einen Eintrag, der öffnet sich gleich)
  pruefe((await page.locator('#lib-list [data-group]').count()) > 5 && (await text('#lib-count')).trim() === '14 Einträge', 'Bibliothek: Einträge sichtbar')
  {
  // Abspiel-Zeichen: an Zeilen mit genau einem abspielbaren Eintrag, mit Vorlesetext; die Zeile öffnet nur, es startet nichts
  const mitZeichen = page.locator('#lib-list [data-group]', { has: page.locator('.lib-spielt') })
  const anzahl = await mitZeichen.count()
  pruefe(anzahl > 0 && anzahl < (await page.locator('#lib-list [data-group]').count()) && (await mitZeichen.first().textContent()).includes('zum Abspielen öffnen'), `Bibliothek: Abspiel-Zeichen (${anzahl})`)
  const spielt = () => page.evaluate(async () => (await (await fetch('/api/state')).json()).state)
  const davor = await spielt()
  await mitZeichen.first().click()
  await warte(700)
  pruefe((await page.locator('#i-play').isVisible()) && (await spielt()) === davor && davor !== 'playing', 'Bibliothek: Tipp auf die Zeile öffnet nur den Eintrag')
  await page.keyboard.press('Escape')
  await warte(400)
  // … auf einem schmalen Handy passen lange Namen samt Zeichen in die Zeile
  const groesse = page.viewportSize()
  await page.setViewportSize({ width: 320, height: 640 })
  await warte(400)
  const abgeschnitten = await page.evaluate(() => [...document.querySelectorAll('#lib-list .lib-row, #lib-list .lib-row .lbl b')].filter((e) => e.scrollWidth > e.clientWidth + 1).length)
  pruefe(abgeschnitten === 0, `Bibliothek: schmales Handy, nichts abgeschnitten (${abgeschnitten})`)
  if (process.env.BILDER) await page.screenshot({ path: `${process.env.BILDER}/bibliothek-320.png` })
  await page.setViewportSize(groesse)
  }
  await page.locator('#lib-list [data-group]', { hasText: 'Lumi' }).click()
  pruefe((await page.locator('#sheet [data-entry]').count()) === 3, 'Bibliothek: Künstler öffnet seine drei Folgen')
  await page.locator('#sheet [data-entry]').first().click()
  await page.click('#i-back')
  pruefe((await page.locator('#sheet [data-entry]').count()) === 3, 'Bibliothek: aus dem Eintrag zurück zum Künstler')
  await page.click('#sheet [data-close]')
  await page.fill('#lib-q', 'regen')
  pruefe((await page.locator('#lib-list [data-group]').count()) === 1, 'Bibliothek: Suche')
  await page.fill('#lib-q', '')
  const umbenennen = async (neu) => {
    await page.locator('#lib-list [data-group]', { hasText: 'Ivo' }).click()
    const alt = await page.inputValue('#f-title')
    await page.fill('#f-title', neu ?? `${alt} (Test)`)
    await page.click('#i-save')
    await warte(900)
    return alt
  }
  const alterName = await umbenennen()
  const gespeichert = await page.evaluate(async () => (await (await fetch('/api/media')).json()).items.map((i) => i.title))
  pruefe(gespeichert.includes(`${alterName} (Test)`), 'Bibliothek: Eintrag umbenannt und gespeichert')
  await umbenennen(alterName)
  const zurueck = await page.evaluate(async () => (await (await fetch('/api/media')).json()).items.map((i) => i.title))
  pruefe(zurueck.includes(alterName) && !zurueck.includes(`${alterName} (Test)`), 'Bibliothek: Name zurück')

  // Ordner: anlegen, Einträge hineinlegen, umbenennen, wieder herausnehmen
  const medien = () => page.evaluate(async () => (await (await fetch('/api/media')).json()).items)
  const ohneOrdner = JSON.stringify(await medien())
  const haken = (name) => page.locator('#fo-list .entry', { hasText: name }).locator('.switch').click()
  await page.click('#folder-new')
  await page.fill('#fo-name', 'Unsere Sender')
  await page.selectOption('#fo-cat', 'other')
  await page.click('#sheet [data-save]')
  pruefe(await page.locator('#fo-name').isVisible(), 'Ordner: ohne Auswahl wird nichts gespeichert')
  await haken('Beispiel-Radio')
  await page.fill('#fo-q', 'regentanz')
  pruefe((await page.locator('#fo-list .entry:visible').count()) === 1, 'Ordner: Einträge filtern')
  await haken('Regentanz')
  await page.click('#sheet [data-save]')
  await warte(900)
  const imOrdner = async (name) => (await medien()).filter((i) => i.artist === name && i.category === 'other').map((i) => i.title).sort().join()
  pruefe((await imOrdner('Unsere Sender')) === 'Beispiel-Radio,Regentanz', 'Ordner: angelegt, zwei Einträge liegen darin')
  await page.locator('#lib-list [data-group]', { hasText: 'Unsere Sender' }).click()
  await page.click('#sheet [data-folder]')
  await page.fill('#fo-name', 'Radio für Kinder')
  await haken('Regentanz')
  await page.click('#sheet [data-save]')
  await warte(900)
  pruefe((await imOrdner('Radio für Kinder')) === 'Beispiel-Radio' && (await medien()).find((i) => i.title === 'Regentanz').artist === undefined, 'Ordner: umbenannt, ein Eintrag wieder eigene Kachel')
  // im Eintrag selbst: ein Tipp auf einen vorhandenen Ordner
  await page.locator('#lib-list [data-group]', { hasText: 'Regentanz' }).click()
  await page.locator('#f-folders .chip', { hasText: 'Radio für Kinder' }).click()
  await page.click('#i-save')
  await warte(900)
  pruefe((await imOrdner('Radio für Kinder')) === 'Beispiel-Radio,Regentanz', 'Ordner: Eintrag über das Formular hineingelegt')
  const wieVorher = await page.evaluate(async (items) => {
    const csrf = (await (await fetch('/api/session')).json()).csrf
    const { version } = await (await fetch('/api/media')).json()
    return (await fetch('/api/media', { method: 'PUT', headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: JSON.stringify({ items: JSON.parse(items), version }) })).status
  }, ohneOrdner)
  pruefe(wieVorher === 200, 'Ordner: Beispiele wieder wie vorher')

  // Display & Bedienung: Helligkeit speichern und zurückstellen
  await page.evaluate(() => (location.hash = '#/display'))
  await warte(900)
  const setzeHelligkeit = async (v) => {
    await page.evaluate((wert) => {
      const el = document.querySelector('[data-key="bright"]')
      el.value = wert
      el.dispatchEvent(new Event('input'))
      el.dispatchEvent(new Event('change'))
    }, v)
    await warte(900)
    return page.evaluate(async () => (await (await fetch('/api/settings')).json()).display.brightness)
  }
  pruefe((await setzeHelligkeit(50)) === 50, 'Display: Helligkeit 50 % gespeichert')
  pruefe((await setzeHelligkeit(100)) === 100, 'Display: Helligkeit zurück auf 100 %')

  // Startseite: +15 min (nur mit Tageslimit) und Durchsage
  const tageslimit = (an) => page.evaluate(async (an) => {
    const csrf = (await (await fetch('/api/session')).json()).csrf
    const { rules } = await (await fetch('/api/playtime')).json()
    rules.limit.enabled = an
    return (await fetch('/api/playtime', { method: 'PUT', headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: JSON.stringify(rules) })).status
  }, an)
  await page.evaluate(() => (location.hash = '#/start'))
  await page.waitForSelector('#q-quiet', { timeout: 10000 })
  pruefe((await page.locator('#q-bonus').count()) === 0, 'Start: ohne Tageslimit kein +15 min')
  pruefe((await tageslimit(true)) === 200, 'Tageslimit eingeschaltet')
  await page.evaluate(() => (location.hash = '#/bibliothek'))
  await warte(500)
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(1200)
  await page.click('#q-bonus')
  await warte(800)
  pruefe((await meldung('15 Minuten')), 'Start: +15 min')
  await tageslimit(false)
  await page.click('#q-say')
  await page.fill('#say-text', 'Abendessen ist fertig')
  await page.click('#say-go')
  await warte(800)
  pruefe((await meldung('sagt es gleich')), 'Start: Durchsage')

  // Weitere Einstellungen: Ansicht, Texte, Podcasts, Lautstärke, Bluetooth
  const oeffne = async (id) => {
    await page.evaluate((s) => (location.hash = `#/${s}`), id)
    await warte(900)
  }
  const stand = () => page.evaluate(async () => await (await fetch('/api/settings')).json())
  const umschalten = async (id) => {
    await page.locator(`label.switch:has(#${id})`).click()
    await warte(700)
  }
  await oeffne('ansicht')
  await umschalten('vw-stage')
  await page.click('#vw-bar [data-v="full"]')
  await warte(700)
  let e = await stand()
  pruefe(e.display.stage === false && e.display.scrollbar === 'full', 'Ansicht: Bühne aus, breite Leiste')
  await umschalten('vw-stage')
  await page.click('#vw-bar [data-v="standard"]')
  await oeffne('texte')
  await page.fill('#dt-blocked_heading', 'Feierabend!')
  pruefe((await page.locator('#dt-preview').innerText()).includes('Feierabend!'), 'Texte: Vorschau')
  await page.click('#dt-save')
  await warte(700)
  await oeffne('display')
  await umschalten('ep-progress')
  await page.selectOption('#ep-days', '0')
  await warte(700)
  await oeffne('lautstaerke')
  // (auf einem vollen Rechner steht nach der festen Zeit manchmal noch die Seite davor)
  await page.waitForSelector('#vol-fixed', { state: 'attached', timeout: 8000 }).catch(() => {})
  pruefe((await text()).includes('Damit startet auch jeder neu verbundene Kopfhörer'), 'Lautstärke: sagt, womit Kopfhörer starten')
  await umschalten('vol-fixed')
  await oeffne('bluetooth')
  await umschalten('bt-auto')
  e = await stand()
  pruefe(e.display.texts.blocked_heading === 'Feierabend!' && e.display.stage === true, 'Texte: gespeichert, Ansicht unverändert')
  pruefe(e.display.episode_progress === false && e.display.episode_days === 0, 'Podcasts: Hörstand aus, Stelle unbegrenzt')
  pruefe(e.volume_fixed_start === false && e.bt_auto === false, 'Lautstärke wie zuletzt, Bluetooth nicht von selbst (ab Werk an)')

  // Sprachausgabe: Vorlage, Restzeit
  await oeffne('sprachausgabe')
  pruefe((await text()).includes('Google'), 'Sprachausgabe: sagt, wer spricht')
  await page.fill('#sp-tpl', 'Oma ist da!')
  await page.click('#sp-tpl-add')
  await warte(900)
  await umschalten('sp-rest')
  await page.click('#sp-rest-min [data-v="10"]')
  for (let i = 0; i < 10; i++) {
    await warte(700)
    e = await stand()
    if (e.speech.rest_minutes === 10 && e.speech.templates.includes('Oma ist da!')) break
  }
  pruefe(e.speech.rest && e.speech.rest_minutes === 10 && e.speech.templates.includes('Oma ist da!'), 'Sprachausgabe: Restzeit und Vorlage gespeichert')
  await page.click('#sp-try-go')
  await warte(500)
  pruefe((await meldung('Die Box spricht')), 'Sprachausgabe: Probe')

  // Startseite sortieren: Pfeil, Ziehen am Griff, A bis Z; darf das Kind sortieren, zeigt die Seite nur an
  const ordnung = () => page.evaluate(async () => (await (await fetch('/api/startseite')).json()).tabs)
  const zeigt = () => page.locator('#order-list .entry').evaluateAll((l) => l.map((e) => e.dataset.key))
  const viele = (await ordnung()).sort((a, b) => b.covers.length - a.covers.length)[0]
  const az = viele.covers.map((c) => c.key)
  pruefe(az.length >= 3, `Startseite sortieren: genug Cover zum Prüfen (${az.length})`)
  const ordnungIst = async (soll) => {
    for (let i = 0; i < 25; i++) {
      if ((await ordnung()).find((t) => t.tab === viele.tab).covers.map((c) => c.key).join() === soll.join()) return true
      await warte(200)
    }
    return false
  }
  await oeffne('reihenfolge')
  if (await page.locator(`[data-order-cat="${viele.tab}"]`).count()) await page.click(`[data-order-cat="${viele.tab}"]`)
  await page.waitForFunction((n) => document.querySelectorAll('#order-list .entry').length === n, az.length)
  const dort = await page.locator('#order-list .lib-thumb > b').first().evaluate((e) => getComputedStyle(e).color, null, { timeout: 3000 }).catch(() => 'fehlt')
  pruefe(dort === 'rgb(27, 39, 51)', `Startseite sortieren: dunkle Buchstaben auf hellen Farben, wie in der Bibliothek (${dort})`)
  await page.locator('#order-list [data-down]').first().click()
  pruefe(await ordnungIst([az[1], az[0], ...az.slice(2)]), 'Startseite sortieren: Pfeil nach unten')
  const griff = await page.locator('#order-list .grip').nth(0).boundingBox()
  const dritte = await page.locator('#order-list .entry').nth(2).boundingBox()
  await page.mouse.move(griff.x + griff.width / 2, griff.y + griff.height / 2)
  await page.mouse.down()
  await page.mouse.move(griff.x + griff.width / 2, dritte.y + dritte.height * 0.8, { steps: 8 })
  await page.mouse.up()
  const gezogen = [az[0], az[2], az[1], ...az.slice(3)]
  pruefe(await ordnungIst(gezogen), 'Startseite sortieren: am Griff gezogen')
  if (process.env.BILDER) await page.screenshot({ path: `${process.env.BILDER}/sortieren.png` })
  // Die Box ist weg: Was nicht gespeichert ist, darf nicht stehen bleiben, als gälte es
  gekappt = true
  const kappen = (r) => r.abort()
  await page.route('**/api/**', kappen)
  await page.locator('#order-list [data-down]').first().click()
  const nochmal = page.locator('#content #again')
  await nochmal.waitFor({ timeout: 5000 }).catch(() => {})
  pruefe((await zeigt()).length === 0 && /Die Box antwortet nicht/.test(await page.locator('#content').innerText()), 'Startseite sortieren: Box nicht erreichbar, klare Meldung statt der falschen Reihenfolge')
  await page.unroute('**/api/**', kappen)
  gekappt = false
  if (await nochmal.count()) await nochmal.click()
  await page.waitForSelector('#order-list .entry', { timeout: 5000 }).catch(() => {})
  pruefe((await zeigt()).join() === gezogen.join() && (await ordnungIst(gezogen)), 'Startseite sortieren: „Nochmal“ zeigt den wirklichen Stand')
  // Die Box lehnt ab (volle Karte): Meldung, danach der wirkliche Stand
  absicht = '/api/startseite'
  const voll = (r) => (r.request().method() === 'POST' ? r.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'Erfundener Grund' }) }) : r.continue())
  await page.route('**/api/startseite', voll)
  await page.locator('#order-list [data-down]').first().click()
  pruefe(await meldung('Erfundener Grund'), 'Startseite sortieren: abgelehnt, Meldung')
  await page.waitForFunction((soll) => [...document.querySelectorAll('#order-list .entry')].map((e) => e.dataset.key).join() === soll, gezogen.join(), { timeout: 5000 }).catch(() => {})
  pruefe((await zeigt()).join() === gezogen.join(), 'Startseite sortieren: abgelehnt, danach der wirkliche Stand')
  await page.unroute('**/api/startseite', voll)
  absicht = ''
  await oeffne('suche')
  await page.locator('label.switch:has([data-s="sort_start"])').click()
  await meldung('Gespeichert')
  await oeffne('reihenfolge')
  await page.waitForSelector('#order-switch')
  pruefe((await page.locator('#order-list button, #order-list .grip, #order-az').count()) === 0 && (await zeigt()).length > 0, 'Startseite sortieren: Das Kind sortiert, hier nur ansehen')
  if (process.env.BILDER) await page.screenshot({ path: `${process.env.BILDER}/sortieren-kind.png` })
  await page.click('#order-switch')
  await page.waitForSelector('[data-s="sort_start"]', { state: 'attached' })
  await page.locator('label.switch:has([data-s="sort_start"])').click()
  await warte(500)
  pruefe(await ordnungIst(gezogen), 'Startseite sortieren: Reihenfolge bleibt beim Umschalten')
  await oeffne('reihenfolge')
  if (await page.locator(`[data-order-cat="${viele.tab}"]`).count()) await page.click(`[data-order-cat="${viele.tab}"]`)
  await page.click('#order-az')
  await page.locator('#sheet .btn', { hasText: 'Von A bis Z' }).click()
  pruefe(await ordnungIst(az), 'Startseite sortieren: wieder von A bis Z')

  // Eintrag: eigenes Cover vom Handy, Reihenfolge, Auswahl der Folgen
  await oeffne('bibliothek')
  const podcast = await page.evaluate(async () => (await (await fetch('/api/media')).json()).items.find((i) => i.source.kind === 'podcast'))
  await page.click(`[data-cat="${podcast.category}"]`)
  await page.selectOption('#lib-src', 'podcast')
  await page.locator('#lib-list [data-group]').first().click()
  const png = await page.evaluate(() => {
    const c = Object.assign(document.createElement('canvas'), { width: 300, height: 300 })
    c.getContext('2d').fillRect(0, 0, 200, 300)
    return c.toDataURL('image/png').split(',')[1]
  })
  await page.setInputFiles('[data-cover-file="f-cover"]', { name: 'bild.png', mimeType: 'image/png', buffer: Buffer.from(png, 'base64') })
  await page.waitForFunction(() => document.querySelector('#f-cover')?.value.startsWith('eigen:'), null, { timeout: 5000 })
  const eigenes = await page.inputValue('#f-cover')
  await page.click('[data-cover-find="f-cover"]')
  await page.locator('[data-cover-box="f-cover"] [data-take]').nth(1).click()
  await page.waitForFunction((alt) => document.querySelector('#f-cover')?.value.startsWith('eigen:') && document.querySelector('#f-cover').value !== alt, eigenes, { timeout: 5000 })
  pruefe(await page.locator('[data-cover-box="f-cover"]').isHidden(), 'Cover aus der Suche übernommen')
  await page.click('#sheet details.more summary')
  await page.selectOption('#f-sort', 'old')
  await page.selectOption('#f-pick', 'span')
  await page.fill('#f-pick-a', '2')
  await page.fill('#f-pick-b', '4')
  await page.click('#i-save')
  await warte(900)
  const danachEintrag = await page.evaluate(async (id) => (await (await fetch('/api/media')).json()).items.find((i) => i.id === id), podcast.id)
  pruefe(danachEintrag?.options?.sorting === 'old' && danachEintrag.options.pick === 'span:1-3' && danachEintrag.cover.startsWith('eigen:'), 'Eintrag: eigenes Cover, Reihenfolge und Auswahl gespeichert')
  const bild = await page.evaluate((c) => fetch(`/api/cover/${c.slice(6)}`).then((r) => r.status), danachEintrag.cover)
  pruefe(bild === 200, 'eigenes Cover abrufbar')

  // Verschlüsselung: Seite, Adresse für Links, unpassendes Zertifikat, https antwortet wirklich
  await oeffne('https')
  await warte(1500)
  pruefe((await text()).includes('vertraut der Box noch nicht'), 'HTTPS: das Gerät kennt das Zertifikat noch nicht')
  pruefe(await page.locator('#tls-only').isDisabled(), 'HTTPS: Umleiten erst, wenn das Gerät vertraut')
  await page.fill('#tls-host', 'http://boese/x')
  await page.click('#tls-host-save')
  await warte(500)
  const tls = () => page.evaluate(async () => (await (await fetch('/api/tls')).json()))
  pruefe((await tls()).linkHost === '', 'HTTPS: unpassende Adresse abgewiesen')
  await page.click('details:has(#tls-upload) summary')
  await page.fill('#tls-crt', 'kein Zertifikat')
  await page.fill('#tls-key', 'kein Schlüssel')
  await page.click('#tls-upload')
  await warte(500)
  pruefe((await tls()).own === null, 'HTTPS: unbrauchbares Zertifikat abgewiesen')
  const sicher = await browser.newContext({ ignoreHTTPSErrors: true })
  const adresse = new URL(BASE)
  const antwort = await sicher.request.get(`https://${adresse.hostname}:${Number(adresse.port) + 1000}/`)
  pruefe(antwort.status() === 200, `HTTPS: die Seite antwortet verschlüsselt (${antwort.status()})`)
  const ca = await sicher.request.get(`${BASE}/api/tls/ca.crt`)
  pruefe((await ca.body()).length > 200, 'HTTPS: Zertifikat der Box lässt sich laden')
  await sicher.close()

  // Speicherplatz der SD-Karte (die Beispielkarte ist ganz genutzt: kein Hinweis)
  await oeffne('ueber')
  await warte(900)
  pruefe((await text()).includes('26,4 GB frei von 31,0 GB'), 'Über die Box: Speicherplatz')
  pruefe(!(await text()).includes('nutzt davon nur'), 'Über die Box: kein Hinweis bei ganz genutzter Karte')

  // Suche in den Einstellungen, Geräteliste
  await oeffne('einstellungen')
  await page.fill('#set-q', 'hörschutz')
  await page.locator('[data-hit="lautstaerke"]').first().click()
  await warte(700)
  pruefe(page.url().endsWith('#/lautstaerke'), 'Einstellungen: Suche führt zur Seite')
  await oeffne('passwort')
  pruefe((await text()).includes('dieses Gerät'), 'Anmeldung: Geräteliste')
  await page.locator('label.switch:has(#sec-login)').click()
  pruefe(await page.locator('#lo-yes').isDisabled(), 'Anmeldung ausschalten: erst nach „Verstanden“')
  await page.click('#lo-no')
  pruefe((await page.evaluate(async () => (await (await fetch('/api/sessions')).json()).loginRequired)) === true, 'Anmeldung bleibt an')
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(1200)

  // Wünsche des Kindes: Hinweis am Start, einen freigeben, einen ablehnen, widerrufen
  const zeige = async (id) => {
    await page.evaluate((s) => (location.hash = `#/${s}`), id)
    await warte(900)
  }
  const titel = () => page.evaluate(async () => (await (await fetch('/api/media')).json()).items.map((i) => i.title))
  pruefe((await text()).includes('2 Wünsche warten'), 'Start: Hinweis auf offene Wünsche')
  await zeige('wuensche')
  await page.locator('.hit', { hasText: 'Lumi 9' }).locator('[data-w-yes]').click()
  await warte(900)
  pruefe((await titel()).includes('Lumi 9: Der Wunsch'), 'Wunsch freigegeben: steht auf der Startseite')
  await page.locator('.hit', { hasText: 'Tilo 9' }).locator('[data-w-no]').click()
  await warte(900)
  pruefe((await text()).includes('Abgelehnt') && !(await titel()).includes('Tilo 9: Nicht dieses'), 'Wunsch abgelehnt')
  await zeige('freigaben')
  pruefe((await text()).includes('Lumi 9: Der Wunsch') && (await text()).includes('Vom Kind auf die Startseite geholt'), 'Freigabe steht unter „Freigaben“ und unter „Vom Kind geholt“')
  pruefe(/\d{1,2}:\d{2} Uhr/.test(await page.locator('#rows-kid').innerText()) && (await page.locator('#rows-kid').innerText()).includes('Wunsch, von dir freigegeben'), 'Freigaben: Uhrzeit und Herkunft')
  await zeige('wuensche')
  await page.locator('[data-w-revoke]').first().click()
  await page.click('#c-yes')
  await warte(900)
  pruefe(!(await titel()).includes('Lumi 9: Der Wunsch'), 'Freigabe widerrufen: wieder von der Startseite')

  // Suche am Display: Schalter hängen voneinander ab und werden gespeichert
  await zeige('suche')
  const schalter = async (key) => {
    await page.locator(`label.switch:has([data-s="${key}"])`).click()
    await warte(900)
  }
  pruefe(await page.locator('[data-s="tracks"]').isDisabled(), 'Songs erst nach „Wünsche aus Spotify“')
  for (const key of ['display', 'pool', 'wishes', 'podcasts', 'sort_start', 'playlist_sort']) await schalter(key)
  // (Sortieren braucht ein Recht, das dem erfundenen Konto fehlt: Die Seite bietet die neue Anmeldung an)
  pruefe((await page.locator('#c-yes').textContent()) === 'Bei Spotify anmelden', 'Playlists sortieren: fragt nach dem fehlenden Recht')
  await page.click('#c-no')
  const gesetzt = await page.evaluate(async () => (await (await fetch('/api/suche')).json()).settings)
  pruefe(gesetzt.display && gesetzt.pool && gesetzt.wishes && gesetzt.podcasts && gesetzt.sort_start && gesetzt.playlist_sort && !gesetzt.radio, 'Suche am Display: Schalter gespeichert')
  pruefe(!(await page.locator('[data-s="tracks"]').isDisabled()), 'Songs lassen sich jetzt einschalten')

  // Spotify: ohne Zugangsdaten zeigt die Seite die Einrichtung der Suche
  await page.evaluate(() => (location.hash = '#/spotify'))
  await warte(1200)
  pruefe((await page.locator('#sp-stand').count()) === 1 || (await text()).includes('Schlüssel'), 'Spotify: Einrichtung sichtbar')

  // Spotify wie auf der MuPiBox: Hinzufügen › Auf Spotify suchen (die Antworten von Spotify sind erfunden)
  let gelesen = false
  const inhalte = async () => {
    const a = await page.evaluate(async () => {
      const r = await fetch('/api/media')
      return { status: r.status, body: await r.json().catch(() => null) }
    })
    // (gezählt nur einmal: Wie oft hier gewartet wird, hängt von der Zeit ab, und die Zahl der Prüfungen soll vergleichbar sein)
    const gut = Array.isArray(a.body?.items)
    if (!gut || !gelesen) pruefe(gut, `Medienliste während des Abgleichs lesbar (${a.status})`)
    gelesen = true
    return a.body?.items ?? []
  }
  // (bis zu 20 s warten, bis der Abgleich fertig ist)
  const bis = async (wahr) => {
    for (let i = 0; i < 40 && !wahr(await inhalte()); i++) await warte(500)
  }
  const treffer = (karte, name) => page.locator('#s-results .card', { has: page.locator('h2', { hasText: karte }) }).locator('.lib-row', { hasText: name }).first()
  await page.evaluate(() => (location.hash = '#/bibliothek'))
  await page.click('#add')
  pruefe((await page.locator('#sheet').innerText()).includes('Was möchtest du hinzufügen?'), 'Hinzufügen: Auswahl')
  await page.click('#sheet [data-go="spotifysuche"]')
  await page.waitForSelector('#sp-next', { timeout: 8000 })
  await page.click('#sp-next')
  await page.click('#sp-next')
  pruefe((await text()).includes('/spotify'), 'Spotify-Suche: Einrichtung nennt die Rücksprung-Adresse')
  await page.click('#sp-next')
  await page.click('#sp-next')
  await page.fill('#sp-id', '0123456789abcdef0123456789abcdef')
  await page.fill('#sp-secret', 'fedcba9876543210fedcba9876543210')
  await page.click('#sp-save')
  await page.waitForSelector('#s-q', { timeout: 8000 })
  await page.waitForSelector('#s-mine .lib-row', { timeout: 8000 })
  const meine = await page.locator('#s-mine .lib-row').allInnerTexts()
  pruefe(meine[0].includes('Autofahrt') && meine[0].includes('Eigene Playlist') && meine.some((t) => t.includes('von Oma')), 'Meine Playlists: eigene zuerst')
  await page.fill('#s-q', 'Erfundene Bande')
  await page.press('#s-q', 'Enter')
  await page.waitForSelector('#s-results .card', { timeout: 8000 })
  pruefe((await page.locator('#s-results h2').allInnerTexts()).join() === 'Künstler,Alben,Titel,Playlists', 'Spotify-Suche: Künstler, Alben, Titel und Playlists getrennt')
  // Album
  await treffer('Alben', 'Folge 2: Der Test').click()
  await page.click('#sheet [data-add]')
  await page.waitForFunction(() => document.querySelector('#sheet').hidden, null, { timeout: 8000 })
  let neu = (await inhalte()).find((i) => i.source.uri === 'spotify:album:Artist1Album2')
  pruefe(neu?.artist === 'Erfundene Bande' && neu.category === 'audiobook', 'Album hinzugefügt, unter seinem Künstler')
  pruefe((await treffer('Alben', 'Folge 2: Der Test').innerText()).includes('In der Bibliothek'), 'Album: der Haken steht sofort in der Suche')
  // Playlist in einem Ordner
  await page.locator('#s-mine .lib-row', { hasText: 'Autofahrt' }).click()
  pruefe((await page.locator('#f-cat [aria-pressed="true"]').getAttribute('data-v')) === 'music', 'Playlist: Musik vorgeschlagen')
  await page.fill('#f-artist', 'Unterwegs')
  await page.click('#sheet [data-add]')
  await page.waitForFunction(() => document.querySelector('#sheet').hidden, null, { timeout: 8000 })
  neu = (await inhalte()).find((i) => i.source.uri === 'spotify:playlist:Autofahrt')
  pruefe(neu?.artist === 'Unterwegs' && neu.category === 'music', 'Playlist im Ordner hinzugefügt')
  // Künstler: erste Seite, die nächste, filtern, zurück, abonnieren
  await treffer('Künstler', 'Erfundene Bande').click()
  await page.waitForSelector('#s-alist .lib-row', { timeout: 8000 })
  pruefe((await page.locator('#s-alist .lib-row').count()) === 10 && (await text('#s-amore')).includes('10 von 14'), 'Künstler: die ersten zehn Alben')
  await page.click('#s-more')
  await page.waitForFunction(() => document.querySelectorAll('#s-alist .lib-row').length === 14, null, { timeout: 8000 })
  await page.click('#s-ak [data-v="EPs & Singles"]')
  pruefe((await page.locator('#s-alist .lib-row').count()) === 1, 'Künstler: nur EPs und Singles')
  await page.click('#s-ak [data-v="Alle"]')
  await page.fill('#s-aq', 'folge 7')
  pruefe((await page.locator('#s-alist .lib-row').count()) === 1, 'Künstler: in den Alben suchen')
  await page.click('#s-sub')
  await page.click('#sheet [data-add]')
  await page.waitForFunction(() => document.querySelector('#s-sub')?.innerText.includes('Abonniert'), null, { timeout: 8000 })
  await page.click('#s-back')
  pruefe((await treffer('Alben', 'Folge 5: Der Test').innerText()).includes('Künstler abonniert'), 'Abonniert: steht an den Alben des Künstlers')
  await bis((l) => l.filter((i) => i.sync).length >= 13)
  const vomAbo = (await inhalte()).filter((i) => i.sync)
  pruefe(vomAbo.length === 13 && vomAbo.every((i) => i.artist === 'Erfundene Bande'), `Abo: die übrigen Folgen kommen von selbst (${vomAbo.length})`)
  pruefe(vomAbo.some((i) => i.source.uri === 'spotify:album:Artist1Album13'), 'Abo für Musik: die Single ist dabei')
  // Suche am Display: „Nur in der Suche“ und zurück
  await treffer('Playlists', 'Gute Nacht').click()
  await page.click('#sheet [data-pool]')
  await page.waitForFunction(() => document.querySelector('#sheet').hidden, null, { timeout: 8000 })
  pruefe((await treffer('Playlists', 'Gute Nacht').innerText()).includes('Nur in der Suche'), 'Playlist nur für die Suche am Display')
  // Bibliothek: das Abo beim Künstler ändern und beenden
  await page.evaluate(() => (location.hash = '#/bibliothek'))
  await warte(900)
  await page.click('[data-cat="all"]')
  await page.selectOption('#lib-src', 'sync')
  await page.locator('#lib-list [data-group]', { hasText: 'Erfundene Bande' }).click()
  await page.click('#sheet [data-albums]')
  await page.waitForSelector('#abo-albums .entry', { timeout: 8000 })
  pruefe((await page.locator('#abo-albums .entry').count()) === 14, 'Abo: Liste mit Singles')
  await page.uncheck('#abo-singles', { force: true })
  await page.click('#sheet [data-range]')
  await bis((l) => l.filter((i) => i.sync).length === 12)
  const nurAlben = (await inhalte()).filter((i) => i.sync)
  pruefe(nurAlben.length === 12 && !nurAlben.some((i) => i.source.uri === 'spotify:album:Artist1Album13'), 'Abo: ohne „Auch Singles und EPs“ geht die Single')
  await warte(900)
  await page.locator('#lib-list [data-group]', { hasText: 'Erfundene Bande' }).click()
  await page.click('#sheet [data-albums]')
  await page.waitForSelector('#abo-albums .entry', { timeout: 8000 })
  pruefe((await page.locator('#abo-albums .entry').count()) === 13, 'Abo: Liste ohne Singles')
  await page.fill('#abo-to', '5')
  await page.click('#sheet [data-range]')
  await bis((l) => l.filter((i) => i.sync).length === 4)
  pruefe((await inhalte()).filter((i) => i.sync).length === 4, 'Abo: nur Folge 1 bis 5 (Folge 2 ist von Hand)')
  await page.evaluate(() => (location.hash = '#/verwaltet'))
  await warte(900)
  pruefe((await text()).includes('Folgen 1–5') && (await text()).includes('Folge 2: Der Test'), 'Abos & Alben: Abo und einzelnes Album')
  await page.click('[data-abo]')
  await page.click('#sheet [data-end]')
  await page.click('#c-yes')
  await bis((l) => !l.some((i) => i.sync))
  const ende = await inhalte()
  pruefe(!ende.some((i) => i.sync) && ende.some((i) => i.source.uri === 'spotify:album:Artist1Album2'), 'Abo beendet: seine Folgen gehen, das einzelne Album bleibt')

  // Die Spotify-Seite steht unter Einstellungen › Verbindung und ist dort markiert; „Zurück“ führt, woher man kam
  const reiter = () => page.getAttribute('#tabbar [aria-current="page"]', 'data-go')
  for (const von of ['einstellungen', 'bibliothek']) {
    await page.evaluate((v) => (location.hash = `#/${v}`), von)
    // (in der Bibliothek steht sie unter „Mehr“)
    if (von === 'bibliothek') await page.click('#lib-manage')
    await page.locator(von === 'bibliothek' ? '#sheet [data-go="spotify"]' : '#content [data-go="spotify"]').click({ timeout: 8000 })
    await page.waitForFunction(() => location.hash === '#/spotify')
    pruefe((await reiter()) === 'einstellungen', `Spotify aus ${von}: Einstellungen ist markiert (${await reiter()})`)
    await page.click('#back')
    await warte(300)
    pruefe(page.url().endsWith(`#/${von}`), `Spotify: „Zurück“ führt nach ${von} (${page.url().split('#')[1]})`)
  }
  await page.goto('about:blank')
  await page.goto(`${BASE}/#spotify-back?error=access_denied&state=erfunden`)
  await page.waitForFunction(() => location.hash === '#/spotify' && document.querySelector('#back'), null, { timeout: 10000 })
  await page.click('#back')
  await warte(300)
  pruefe(page.url().endsWith('#/einstellungen'), `nach dem Anmelden bei Spotify: „Zurück“ führt in die Einstellungen (${page.url().split('#')[1]})`)

  // Große Reihe, von der die Box erst zehn Alben kennt: Die Seite sagt, was noch nicht geht und wie lange es dauert
  const aendern = (pfad, method, body) =>
    page.evaluate(async ([p, m, b]) => {
      const csrf = (await (await fetch('/api/session')).json()).csrf
      return (await fetch(p, { method: m, headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: JSON.stringify(b) })).ok
    }, [pfad, method, body])
  pruefe(await aendern('/api/spotify/sync/action', 'POST', { action: 'abo', abo: { id: 'RieseAbo', name: 'Große Reihe', category: 'audiobook', from: 1, to: 0 } }), 'Große Reihe abonniert')
  await bis((l) => l.some((i) => i.sync))
  await page.evaluate(() => (location.hash = '#/bibliothek'))
  await warte(300)
  await page.evaluate(() => (location.hash = '#/verwaltet'))
  await page.locator('[data-abo]', { hasText: 'Große Reihe' }).click({ timeout: 8000 })
  await page.click('#sheet [data-albums]')
  await page.locator('#abo-albums', { hasText: 'von 400 Alben' }).waitFor({ timeout: 8000 })
  pruefe(/kennt erst \d+ von 400 Alben\. Einzelne Alben und „Folge von–bis“ gehen, sobald alle da sind\. Das kann ein paar Tage dauern\./.test(await text('#abo-albums')), 'Große Reihe: Alben ein-/ausschließen geht noch nicht')
  await page.fill('#abo-to', '5')
  await page.click('#sheet [data-range]')
  pruefe(await meldung('Der Bereich gilt, sobald die Box alle Alben kennt'), 'Große Reihe: Folge von–bis gilt später')
  await warte(600)
  await aendern('/api/spotify/sync/action', 'POST', { action: 'unabo', abo: { id: 'RieseAbo' } })
  // … und dieselbe Reihe als Kachel mit „Nur die ältesten“
  const mitKachel = async () => {
    const m = await page.evaluate(async () => (await fetch('/api/media')).json())
    return aendern('/api/media', 'PUT', { version: m.version, items: [...m.items, { id: 'riese1', title: 'Große Kachel', artist: '', category: 'audiobook', cover: '', source: { kind: 'spotify', uri: 'spotify:artist:RieseKachel' }, options: {} }] })
  }
  for (let i = 0; i < 5 && !(await mitKachel()); i++) await warte(500)
  await page.evaluate(() => (location.hash = '#/bibliothek'))
  await page.waitForSelector('#lib-src', { timeout: 8000 })
  await page.selectOption('#lib-src', 'all')
  await page.locator('#lib-list [data-group]', { hasText: 'Große Kachel' }).click({ timeout: 8000 })
  await page.locator('#i-albums', { hasText: '400 Alben' }).waitFor({ timeout: 8000 })
  pruefe(!(await text('#i-albums')).includes('kennt erst'), 'Große Kachel: alle Alben, kein Hinweis nötig')
  await page.locator('#sheet details').first().evaluate((d) => (d.open = true))
  await page.selectOption('#f-pick', 'oldest')
  pruefe(/kennt erst \d+ von 400 Alben/.test(await text('#i-albums')), 'Große Kachel: „die ältesten“ gehen erst später')
  await page.selectOption('#f-pick', 'newest')
  pruefe(!(await text('#i-albums')).includes('kennt erst'), 'Große Kachel: „die neuesten“ gehen gleich')
  await page.click('#i-del')
  await page.click('#c-yes')
  await bis((l) => !l.some((i) => i.id === 'riese1'))

  // „Startet mit“: gespeichert und nach dem Neuladen noch da
  await page.evaluate(() => (location.hash = '#/display'))
  await warte(1200)
  await page.selectOption('#start-cat', 'music')
  await warte(900)
  const startet = await page.evaluate(async () => (await (await fetch('/api/settings')).json()).display?.start_category)
  pruefe(startet === 'music', `Startet mit: gespeichert (${startet})`)

  // Spotify neu starten
  await page.evaluate(() => (location.hash = '#/neustart'))
  await warte(900)
  await page.click('#re-spotify')
  await warte(600)
  pruefe((await meldung('Spotify startet neu')), 'Spotify neu starten')
  await page.evaluate(() => (location.hash = '#/updates'))
  await page.waitForSelector('#upd-box .card', { timeout: 20000 })
  // (auch „Frage GitHub …“ ist schon eine Karte: erst auf den System-Stand warten)
  await page.waitForSelector('#upd-box #sys-teil .help', { timeout: 60000 }).catch(() => {})
  // (vom Betriebssystem kommen nur die Sicherheits-Updates: Die Seite nennt ihren Stand und verspricht nicht mehr)
  const seite = await text()
  pruefe(/System-Stand/.test(seite) && !/Betriebssystem/.test(seite.replaceAll('Sicherheits-Updates des Betriebssystems', '')), 'Updates: vom Betriebssystem nur die Sicherheits-Updates')

  // Start- und Wartungsbilder: alle Bilder laden, Auswahl bleibt, eigenes Foto hin und wieder weg
  await page.evaluate(() => (location.hash = '#/startbilder'))
  await page.waitForSelector('[data-pic="burg"]', { timeout: 15000 })
  const bildDa = (sel) => page.waitForFunction((s) => { const i = document.querySelector(s); return i && i.complete && i.naturalWidth > 0 }, sel, { timeout: 15000 }).then(() => true, () => false)
  pruefe((await page.locator('[data-pic]').count()) >= 21, 'Startbilder: viele zur Auswahl')
  pruefe((await page.locator('[data-pic="zufall"]').getAttribute('aria-pressed')) === 'true', 'Startbilder: ab Werk zufällig')
  pruefe(await bildDa('#boot-img'), 'Startbilder: Vorschau mit Namen')
  pruefe(await bildDa('[data-pic="bauernhof"] img'), 'Startbilder: Bild in der Auswahl')
  await page.click('[data-pic="burg"]')
  await warte(900)
  await page.selectOption('#boot-maint', 'mond')
  // (auf einem vollen Rechner dauert das Speichern länger)
  await page.waitForFunction(async () => (await (await fetch('/api/settings')).json()).display?.maintenance_picture === 'mond', null, { timeout: 30000, polling: 500 }).catch(() => {})
  const bilder = await page.evaluate(async () => (await (await fetch('/api/settings')).json()).display)
  pruefe(bilder?.start_picture === 'burg' && bilder?.maintenance_picture === 'mond', `Startbilder: gespeichert (${bilder?.start_picture}, ${bilder?.maintenance_picture})`)
  pruefe(bilder?.start_category === 'music', 'Startbilder: andere Einstellungen bleiben')
  const foto = await page.evaluate(() => { const c = document.createElement('canvas'); c.width = 300; c.height = 200; const g = c.getContext('2d'); g.fillStyle = '#c33'; g.fillRect(0, 0, 300, 200); return c.toDataURL('image/png').split(',')[1] })
  await page.setInputFiles('#boot-file', { name: 'foto.png', mimeType: 'image/png', buffer: Buffer.from(foto, 'base64') })
  await page.waitForSelector('[data-pic="eigenes"][aria-pressed="true"]', { timeout: 15000 }).catch(() => {})
  pruefe((await page.locator('[data-pic="eigenes"][aria-pressed="true"]').count()) === 1 && (await bildDa('#boot-img')), 'Startbilder: eigenes Foto')
  await page.click('#boot-del')
  await page.waitForSelector('[data-pic="zufall"][aria-pressed="true"]', { timeout: 10000 }).catch(() => {})
  pruefe((await page.locator('[data-pic="eigenes"]').count()) === 0 && (await page.locator('[data-pic="zufall"]').getAttribute('aria-pressed')) === 'true', 'Startbilder: Foto gelöscht, wieder zufällig')

  // Updates: neben jeder Version ihr Datum (Antwort von GitHub vorgegeben)
  const STABIL = { kanal: 'stabil', name: 'v1.0', version: 'ccccccc', datum: '2026-11-20T12:00:00Z' }
  let nurStabil = false
  let gewaehlt = null
  let gebremst = null
  let ergebnis = 'ok'
  let verlassen = false
  let kaputt = ''
  let ziel = 'dev-0.0.7'
  let neues = { versionen: [], weitere: 0 }
  await page.route('**/api/update', (r) => {
    if (r.request().method() === 'POST') {
      gewaehlt = r.request().postDataJSON()
      return r.fulfill({ status: 400, json: { error: 'Nur ein Test' } })
    }
    if (gebremst !== null) return r.fulfill({ json: { installed: 'aaaaaaa', installed_date: '2026-12-01T12:00:00Z', latest: '', latest_name: '', published: '', available: false, reachable: false, blocked_until: gebremst, broken: false, broken_version: '', channel: 'dev', only_stable: false, installed_from: { kanal: 'dev', name: '' }, channels: [] } })
    return r.fulfill({ json: { installed: 'aaaaaaa', installed_date: '2026-12-01T12:00:00Z', latest: 'bbbbbbb', latest_name: '', published: '2026-12-15T12:00:00Z', news: neues, available: true, reachable: true, broken: kaputt === 'bbbbbbb', broken_version: kaputt, left: verlassen, channel: 'dev', only_stable: nurStabil, installed_from: { kanal: 'dev', name: '' }, result: ergebnis, result_time: Date.now() / 1000 - 60, previous: nurStabil ? null : { kanal: 'tag', name: ziel, version: 'eeeeeee', datum: '2026-11-25T12:00:00Z' }, channels: nurStabil ? [STABIL] : [STABIL, { kanal: 'dev', name: '', version: 'bbbbbbb', datum: '2026-12-15T12:00:00Z' }, { kanal: 'tag', name: 'dev-2026-12-10-probe', version: 'ddddddd', datum: '2026-12-10T12:00:00Z' }] } })
  })
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(500)
  await page.evaluate(() => (location.hash = '#/updates'))
  await page.waitForSelector('[data-kanal-go]', { timeout: 15000 })
  await page.click('[data-fold="versionen"] summary')
  const versionen = await page.locator('#upd-box').innerText()
  pruefe(/aaaaaaa · 01\.12\.2026/.test(versionen) && /bbbbbbb\s+15\.12\.2026/.test(versionen), 'Updates: Datum neben beiden Versionen')
  // … drei Kanäle, und es ist klar, welcher stabil ist und woher die Updates kommen
  const knopf = async (id) => (await page.locator(`[data-kanal="${id}"]`).innerText()).trim()
  pruefe((await knopf('stabil')) === 'Installieren (älter)' && (await knopf('dev')) === 'Aktualisieren' && (await knopf('tag')) === 'Installieren', 'Updates: ein Knopf je Kanal')
  pruefe(/Stabil\s+v1\.0/.test(versionen) && versionen.includes('geprüfte Version') && versionen.includes('dev-2026-12-10-probe') && versionen.split('Von hier kommen deine Updates').length === 2, 'Updates: Kanäle sind beschriftet')
  await page.click('[data-kanal="stabil"]')
  await page.click('#c-yes')
  await warte(400)
  pruefe(gewaehlt?.channel === 'stabil' && gewaehlt.name === 'v1.0', 'Updates: gewählter Kanal geht an die Box')
  // … der Rückweg: die vorige Version, mit Name und Datum, und erst nach einer Rückfrage
  gewaehlt = null
  pruefe((await page.locator('[data-kanal-zurueck]').isVisible()) === false && (await text('#upd-box')).includes('Seit dem Update stimmt etwas nicht?'), 'Updates: der Rückweg hat eine eigene Zeile')
  await page.click('[data-fold="zurueck"] summary')
  pruefe(/Vorige Version\s+dev-0\.0\.7\s+eeeeeee · 25\.11\.2026/.test(await page.locator('#upd-box').innerText()), 'Updates: vorige Version steht mit Name und Datum da')
  await page.click('[data-kanal-zurueck]')
  const frage = await page.locator('.sheet').last().innerText()
  pruefe(gewaehlt === null && frage.includes('dev-0.0.7 vom') && frage.includes('warte damit, bis es eine neuere Version gibt') && frage.includes('Hörstände und Einstellungen bleiben') && (await page.locator('#c-yes').innerText()).trim() === 'Vorige Version holen', 'Updates: Zurück fragt erst nach')
  await page.click('#c-yes')
  await warte(400)
  pruefe(gewaehlt?.channel === 'tag' && gewaehlt.name === 'dev-0.0.7', 'Updates: Zurück holt die vorige Version')
  // „Was ist neu?“: keine, eine und mehrere Versionen; zugeklappt, und was von GitHub kommt, ist nur Text
  pruefe((await page.locator('[data-fold="neu"]').count()) === 0, 'Was ist neu: ohne Text keine Zeile')
  const zeigNeues = async (n) => {
    neues = n
    // (die Meldung „Nur ein Test“ von vorhin liegt sonst über dem Knopf und fängt den Tipp ab)
    await page.evaluate(() => document.querySelectorAll('.toast').forEach((t) => t.remove()))
    await page.click('#chk')
    // (auf den letzten Punkt der neuen Antwort warten)
    await page.locator('[data-fold="neu"] li', { hasText: n.versionen.at(-1).punkte.at(-1).slice(-12) }).waitFor({ state: 'attached', timeout: 5000 }).catch(() => {})
    const fold = page.locator('[data-fold="neu"]')
    const zu = (await fold.getAttribute('open')) === null
    if (zu) await fold.locator('summary').click()
    return [zu, await fold.innerText(), await fold.locator('img').count()]
  }
  const eine = await zeigNeues({ versionen: [{ name: 'dev-0.0.9', datum: '2026-12-12T12:00:00Z', punkte: ['Eins geht besser.', '<img src=x> bleibt Text'] }], weitere: 0 })
  pruefe(eine[0] && eine[1].includes('Eins geht besser.') && !eine[1].includes('dev-0.0.9'), 'Was ist neu: eine Version, zugeklappt und ohne Überschrift')
  pruefe(eine[1].includes('<img src=x> bleibt Text') && eine[2] === 0, 'Was ist neu: nur Text, nie HTML')
  const zwei = await zeigNeues({ versionen: [{ name: 'dev-0.0.9', datum: '2026-12-12T12:00:00Z', punkte: ['Neu A'] }, { name: 'dev-0.0.8', datum: '2026-12-11T12:00:00Z', punkte: ['Neu B', 'Neu C'] }], weitere: 3 })
  pruefe(/dev-0\.0\.9 · 12\.12\.2026[\s\S]*Neu A[\s\S]*dev-0\.0\.8 · 11\.12\.2026[\s\S]*Neu C[\s\S]*aus 3 älteren Versionen/.test(zwei[1]), 'Was ist neu: mehrere Versionen mit Überschrift, die neueste oben')
  neues = { versionen: [], weitere: 0 }
  nurStabil = true
  await page.click('#chk')
  await page.waitForFunction(() => document.querySelectorAll('[data-kanal]').length === 1, null, { timeout: 5000 }).catch(() => {})
  pruefe((await page.locator('[data-kanal]').count()) === 1 && (await page.locator('#upd-box').innerText()).includes('nimmt nur stabile Versionen'), 'Updates: Karte „nur stabil“ zeigt nur stabil')
  pruefe((await page.locator('[data-kanal-zurueck]').count()) === 0, 'Updates: ohne vorige Version kein Knopf „Zurück“')
  nurStabil = false
  // Ein gescheitertes Update steht da, ein gelungenes nicht
  const gemeldet = []
  for (const wort of ['einspielen', 'laden', 'ok']) {
    ergebnis = wort
    await page.click('#chk')
    await page.waitForSelector('[data-kanal-go]', { timeout: 5000 })
    gemeldet.push((await page.locator('#upd-box').innerText()).includes('An deiner Box hat sich nichts geändert'))
  }
  pruefe(gemeldet[0] && gemeldet[1], 'Updates: ein gescheitertes Update wird gemeldet')
  pruefe(!gemeldet[2], 'Updates: nach einem gelungenen steht keine Meldung mehr da')
  // Die gewählte ältere Version lief nicht: Das steht da, aber nicht doppelt, wenn es die neueste war
  const hinweise = []
  for (const k of ['eeeeeee', 'bbbbbbb']) {
    ;[ergebnis, kaputt] = ['zurueck', k]
    await page.click('#chk')
    await warte(500)
    const t = await page.locator('#upd-box').innerText()
    hinweise.push([t.includes('Die gewählte Version lief auf deiner Box nicht'), t.includes('Die neueste Version lief auf deiner Box nicht')].join())
  }
  pruefe(hinweise.join(' ') === 'true,false false,true', `Updates: gewählte Version lief nicht (${hinweise.join(' ')})`)
  ;[ergebnis, kaputt, verlassen] = ['ok', '', true]
  // Nach dem Rückweg: kein blauer Knopf zurück in die Version, vor der man geflohen ist; holen kann man sie trotzdem
  await page.click('#chk')
  await page.waitForFunction(() => document.querySelector('#upd-box')?.innerText.includes('zurückgegangen'), null, { timeout: 5000 }).catch(() => {})
  const seiteDanach = await page.locator('#upd-box').innerText()
  pruefe(seiteDanach.includes('Sobald es eine neuere gibt') && !seiteDanach.includes('Deine Box ist aktuell') && (await page.locator('[data-kanal-go], [data-kanal].primary').count()) === 0 && (await knopf('dev')) === 'Installieren', 'Updates: nach dem Rückweg wird die verlassene Version nicht angeboten')
  // … von Hand geht es trotzdem
  gewaehlt = null
  await page.click('[data-kanal="dev"]')
  await page.click('#c-yes')
  await warte(400)
  pruefe(gewaehlt?.channel === 'dev', 'Updates: die verlassene Version lässt sich von Hand wieder holen')
  // … und auf „Start“ steht kein Hinweis (die Seite fragt nach dem Laden einmal nach)
  const aufStart = async () => {
    // (ein weggetippter Hinweis kommt sonst nicht wieder)
    await page.evaluate(() => localStorage.removeItem('zb-update-weg'))
    const gefragt = page.waitForResponse((r) => r.url().endsWith('/api/update'), { timeout: 15000 }).catch(() => null)
    await page.reload()
    // (die Box im Test ist nicht fertig eingerichtet: nach dem Laden öffnet sie zuerst den Assistenten)
    await warte(1500)
    await page.evaluate(() => (location.hash = '#/start'))
    if (!(await gefragt)) return 'nicht gefragt'
    // (die Seite zeichnet alle drei Sekunden neu)
    return page.waitForSelector('#up-close', { timeout: 7000 }).then(() => true, () => false)
  }
  const mitVerlassen = await aufStart()
  verlassen = false
  const mitNeuer = await aufStart()
  pruefe(mitVerlassen === false && mitNeuer === true, `Start: Hinweis nur auf eine wirklich neue Version (${mitVerlassen}, ${mitNeuer})`)
  // Geht es zu einer Version, die den Rückweg kennt, verspricht die Rückfrage, was dann auch stimmt
  ziel = 'dev-0.0.19'
  await page.evaluate(() => (location.hash = '#/updates'))
  await page.waitForSelector('[data-fold="zurueck"]', { timeout: 15000 })
  if (!(await page.locator('[data-kanal-zurueck]').isVisible())) await page.click('[data-fold="zurueck"] summary')
  await page.click('[data-kanal-zurueck]')
  const frage19 = await page.locator('.sheet').last().innerText()
  await page.click('#c-no')
  pruefe(frage19.includes('Die nächste neue Version wird dir wieder angeboten') && !frage19.includes('warte damit'), 'Updates: Rückfrage passt zur Version, zu der es geht')
  if (!(await page.locator('#chk').isVisible())) await page.click('[data-fold="versionen"] summary')
  // Eine späte Antwort für eine schon verlassene Seite darf der neuen nicht den Knopf wegnehmen
  // (so am 28.12. auf GitHub: GitHub antwortete spät, danach tat „Nochmal prüfen“ nichts mehr)
  let spaet = null
  const halten = (r) => (spaet ? r.fallback() : void (spaet = r))
  await page.route('**/api/update', halten)
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(500)
  await page.evaluate(() => (location.hash = '#/updates'))
  for (let i = 0; i < 100 && !spaet; i++) await warte(100)
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(500)
  await page.evaluate(() => (location.hash = '#/updates'))
  await page.waitForSelector('[data-kanal-go]', { timeout: 15000 })
  const fertig = page.waitForResponse((r) => r.url().endsWith('/api/update'))
  await spaet.fallback()
  await fertig
  await warte(500)
  await page.unroute('**/api/update', halten)
  if (!(await page.locator('#chk').isVisible())) await page.click('[data-fold="versionen"] summary')
  ergebnis = 'laden'
  await page.click('#chk')
  await warte(500)
  pruefe((await page.locator('#upd-box').innerText()).includes('An deiner Box hat sich nichts geändert'), 'Updates: „Nochmal prüfen“ wirkt auch nach einer späten Antwort')
  ergebnis = 'ok'
  // GitHub bremst: das ist etwas anderes als „nicht erreichbar“
  for (const [bis, soll, nicht] of [[Math.floor(Date.now() / 1000) + 600, /Ab \d\d:\d\d Uhr geht es wieder/, 'nicht erreichbar'], [0, /GitHub ist gerade nicht erreichbar/, 'geht es wieder']]) {
    gebremst = bis
    await page.click('#chk')
    await warte(500)
    const t = await page.locator('#upd-box').innerText()
    pruefe(soll.test(t) && !t.includes(nicht), `Updates: ${bis ? 'GitHub bremst' : 'GitHub nicht erreichbar'}`)
  }
  gebremst = null

  // Spotify nimmt keine Anfragen an: Es steht da, bis wann – mit Tag und Uhrzeit, ohne zu rechnen
  const morgen = new Date()
  morgen.setDate(morgen.getDate() + 1)
  morgen.setHours(1, 15, 0, 0)
  const sperre = Math.floor(morgen / 1000)

  const vorhin = sperre - 86400
  const anfragen = {
    tag: [{ was: 'suche', von: 'wunsch', n: 7 }],
    start: { um: vorhin - 3000, kuenstler: 5, offen: 2 },
    freigegeben: { kuenstler: 7, offen: 1 },
    grenze: 30,
    grenze_bis: sperre + 86400,
    pausen: [
      { seit: vorhin, bis: sperre, sekunden: 86400, abgewiesen: 3, davor: [{ was: 'kuenstler_alben', von: 'vorrat', n: 240 }], genau: { grund: 'kontingent', was: 'kuenstler_alben', von: 'vorrat', seite: 12, in_30_s: 38, in_5_min: 120, in_60_min: 251, in_24_h: 252, kuenstler_60_min: 4 } },
      { seit: 0, bis: vorhin - 9000, sekunden: null, abgewiesen: 0, davor: [], genau: null },
    ],
    verlauf: [
      { von_um: vorhin, bis_um: vorhin, n: 1, was: 'kuenstler_alben', von: 'vorrat', status: 429, seite: 12, bis_seite: 12, kuenstler: 4 },
      { von_um: vorhin - 20, bis_um: vorhin - 1, n: 11, was: 'kuenstler_alben', von: 'vorrat', status: 200, seite: 1, bis_seite: 11, kuenstler: 4 },
    ],
  }
  let gesichert = null
  // Beschädigte Spielzeit-Regeln: Der Hinweis steht auf „Start“, führt zur Spielzeit und gilt dann als gesehen
  let gesehen = null
  await page.route('**/api/schaden', (r) => {
    gesehen = r.request().postDataJSON()
    return r.fulfill({ json: { ok: true } })
  })
  await page.route('**/api/state', async (r) => {
    const antwort = await r.fetch()
    return r.fulfill({ response: antwort, json: { ...(await antwort.json()), schaden: gesehen?.was === 'spielzeit' ? [] : ['spielzeit'] } })
  })
  await page.evaluate(() => (location.hash = '#/start'))
  await page.waitForSelector('#blocker[data-go="spielzeit"]', { timeout: 8000 }).catch(() => {})
  const verloren = await text('#blocker')
  await page.locator('#blocker').click({ timeout: 3000 }).catch(() => {})
  await page.waitForSelector('#pt-schaden', { timeout: 5000 }).catch(() => {})
  const bleibt = (await text('#pt-schaden')).includes('Bitte stelle sie neu ein') && !gesehen
  await page.locator('#pt-schaden-weg').click({ timeout: 3000 }).catch(() => {})
  await warte(400)
  pruefe(verloren.includes('Gerade gilt keine Begrenzung') && bleibt && gesehen?.was === 'spielzeit' && !(await page.locator('#pt-schaden').count()), 'Beschädigte Spielzeit-Regeln: Hinweis führt zur Spielzeit')

  // Bei Spotify ruht nur ein Teil: „Start“ sagt, was, und dass alles andere geht
  await page.unroute('**/api/state')
  await page.route('**/api/state', async (r) => {
    const antwort = await r.fetch()
    return r.fulfill({ response: antwort, json: { ...(await antwort.json()), spotify_pausen: [{ was: 'kuenstler_alben', bis: Math.floor(Date.now() / 1000) + 7200 }] } })
  })
  await page.evaluate(() => (location.hash = '#/start'))
  await page.waitForFunction(() => document.body.innerText.includes('Spotify macht zum Teil Pause'), null, { timeout: 8000 }).catch(() => {})
  pruefe(/Spotify macht zum Teil Pause\s+Es ruht: .+ Alles andere geht\./.test(await text()), 'Spotify zum Teil in Pause: steht auf „Start“')
  await page.unroute('**/api/state')

  // Ohne Internet: kein „Einrichten“ und kein „Koppeln“, Spotify verbindet sich danach von selbst. Fehlt noch der Schlüssel, geht es wie immer
  let spStand = 'offline'
  let mitSchluessel = true
  await page.route('**/api/state', async (r) => {
    const antwort = await r.fetch()
    return r.fulfill({ response: antwort, json: { ...(await antwort.json()), spotify: spStand, setup: false } })
  })
  await page.route('**/api/spotify', async (r) => {
    const antwort = await r.fetch()
    return r.fulfill({ response: antwort, json: { ...(await antwort.json()), state: spStand, hasKey: mitSchluessel } })
  })
  const seiteNeu = async (id) => {
    await page.evaluate(() => (location.hash = '#/rechtliches'))
    await warte(300)
    await page.evaluate((s) => (location.hash = `#/${s}`), id)
    await warte(1500)
    return text()
  }
  const vonSelbst = /Die Box hat kein Internet\.?\s+Spotify verbindet sich danach von selbst\./
  const ohneNetz = []
  for (const id of ['start', 'spotify', 'inhalte']) ohneNetz.push([id, await seiteNeu(id)])
  for (const [id, t] of ohneNetz) pruefe(vonSelbst.test(t) && !/Ansehen und einrichten|Schlüssel holen|Koppeln|Spotify einrichten|noch nicht eingerichtet/.test(t), `Ohne Internet: Seite ${id} sagt es und verlangt nichts`)
  ;[spStand, mitSchluessel] = ['nokey', false]
  pruefe(/Schlüssel holen/.test(await seiteNeu('spotify')), 'Ohne Schlüssel bleibt das Einrichten erreichbar')
  await page.unroute('**/api/state')
  await page.unroute('**/api/spotify')

  // Karte voll oder defekt: Die Meldung bleibt stehen, und die Eingaben auch
  absicht = '/api/password'
  await page.route('**/api/password', (r) => r.fulfill({ status: 500, json: { error: 'Nicht gespeichert. Es gilt weiter das bisherige Passwort.' } }))
  await page.evaluate(() => (location.hash = '#/passwort'))
  await page.waitForSelector('#pw1', { timeout: 5000 }).catch(() => {})
  await page.fill('#pw1', 'erfunden-123').catch(() => {})
  await page.fill('#pw2', 'erfunden-123').catch(() => {})
  await page.locator('#pw-save').click({ timeout: 3000 }).catch(() => {})
  // (eine kurze Meldung wäre nach 3,5 s weg)
  await warte(4000)
  pruefe((await text('#steht')).includes('Es gilt weiter das bisherige Passwort') && (await page.inputValue('#pw1')) === 'erfunden-123', 'Passwort nicht gespeichert: Meldung bleibt stehen')
  await page.unroute('**/api/password')
  absicht = ''

  // Tastatur und Vorlesehilfe: Das Fenster hat einen Namen, und nach Escape geht es dort weiter, wo man war
  await page.locator('#others').focus().catch(() => {})
  await page.keyboard.press('Enter')
  await warte(200)
  const fenster = await page.getByRole('dialog', { name: 'Alle anderen Geräte abmelden?' }).count()
  await page.keyboard.press('Escape')
  pruefe(fenster === 1 && (await page.evaluate(() => document.activeElement?.id)) === 'others', 'Tastatur: Fenster mit Namen, danach zurück an dieselbe Stelle')
  await page.unroute('**/api/state')
  await page.unroute('**/api/schaden')
  await page.route('**/api/spotify/sync', (r) => {
    gesichert = r.request().postDataJSON()
    return r.fulfill({ json: { ok: true } })
  })
  await page.route('**/api/spotify', (r) => r.fulfill({ json: { state: 'ready', detail: '', hasKey: true, search: true, deviceName: 'Wolkenschloss', konto: { name: '', since: 1, login: { state: 'ok', until: sperre + 9e6 } }, redirect: 'https://zepobox.local/spotify-callback', redirectChanged: false, sync: { enabled: true, prefix: 'Wolkenschloss', earlier: 'MuPiBox', interval: 1440, abos: [], hidden: 0, items: 3 }, status: { running: false, last: sperre - 86400, text: 'Spotify nimmt …', ok: false, playlists: [], next: sperre + 60 }, conflicts: [], blocked_until: sperre, anfragen } }))
  // … die Seite steht auch unter Einstellungen
  await page.evaluate(() => (location.hash = '#/einstellungen'))
  await warte(400)
  pruefe((await page.locator('#set-all [data-go="spotify"]').count()) === 1, 'Einstellungen: Spotify steht unter „Verbindung“')
  await page.locator('#set-all [data-go="spotify"]').click()
  await page.waitForSelector('#sync-status', { timeout: 5000 }).catch(() => {})
  const stand1 = await text('#sync-status')
  pruefe(/bis morgen, 1:15 Uhr/.test(stand1) && stand1.includes('Zeit gibt Spotify vor') && !/Minuten/.test(stand1), 'Spotify bremst: Ende mit Tag und Uhrzeit')
  // … und was der Pause vorausging
  const wofuer = await text('#sp-anfragen')
  const drin = (...teile) => teile.every((t) => wofuer.replace(/\s+/g, ' ').includes(t))
  pruefe(drin('Laufende Pause Beginn heute, 1:15 Uhr Ende morgen, 1:15 Uhr', 'Grund laut Spotify Kontingent aufgebraucht', 'Alben von Künstlern (von selbst geholt, für Künstler), Seite 12', 'in den 30 Sekunden davor 38', 'Am Display abgewiesen 3-mal', '7 Anfragen'), 'Spotify bremst: wofür die Box gefragt hat')
  pruefe(drin('Zuletzt eingeschaltet:', 'Künstler, die du für die Suche freigegeben hast: 7, davon noch nicht ganz gelesen: 1'), 'Spotify bremst: Künstler von jetzt, nicht vom Einschalten')
  pruefe(drin('höchstens 30-mal am Tag, nach der letzten Pause weniger als sonst (bis '), 'Spotify bremst: die Grenze, die gerade gilt')
  await page.locator('#sp-pausen summary').click({ timeout: 3000 }).catch(() => {})
  await page.locator('#sp-verlauf summary').click({ timeout: 3000 }).catch(() => {})
  const einzeln = (await text('#sp-anfragen')).replace(/\s+/g, ' ')
  pruefe(einzeln.includes('Beginn nicht aufgezeichnet') && einzeln.includes('Künstler 4, Seite 1 bis 11') && einzeln.includes('Seite 12 · Spotify verlangt eine Pause'), 'Spotify bremst: frühere Pausen und die Anfragen einzeln')
  pruefe(/Zuletzt geholt\s+heute, 1:1[45] Uhr/.test(stand1) && /Das nächste Mal\s+morgen, 1:1[56] Uhr/.test(stand1), 'Abgleich: letzter und nächster mit Uhrzeit')
  pruefe((await page.inputValue('#sync-prefix')) === 'Wolkenschloss' && (await text()).includes('Playlists mit „MuPiBox“ am Anfang gehen weiter'), 'Abgleich: Wörter am Anfang sind der Name der Box')
  pruefe((await page.inputValue('#sync-int')) === '1440' && (await page.locator('#sync-int option').first().getAttribute('value')) === '360', 'Abgleich: einmal am Tag, höchstens alle sechs Stunden')
  // Auswahl und Schalter gelten sofort; der getippte Text bleibt stehen und wird dabei nicht mitgespeichert
  await page.fill('#sync-prefix', 'Sternenhaus')
  await page.selectOption('#sync-int', '10080')
  await warte(300)
  pruefe(gesichert?.interval === 10080 && gesichert.enabled && gesichert.prefix === 'Wolkenschloss', 'Abgleich: Abstand speichern')
  await page.locator('#sync-on').evaluate((e) => e.click())
  await warte(300)
  pruefe(gesichert.enabled === false && gesichert.interval === 10080 && gesichert.prefix === 'Wolkenschloss' && (await page.inputValue('#sync-prefix')) === 'Sternenhaus', 'U-17 Abgleich: Schalter wirkt sofort, Getipptes bleibt stehen und wird nicht heimlich gespeichert')
  await page.click('#sync-save')
  await warte(300)
  pruefe(gesichert.prefix === 'Sternenhaus' && gesichert.enabled === false && gesichert.interval === 10080, 'U-17 Abgleich: „Speichern“ sichert die Wörter')
  await page.unroute('**/api/spotify')
  await page.unroute('**/api/spotify/sync')

  // Name und Adresse der Box sind zweierlei
  await page.evaluate(() => (location.hash = '#/ueber'))
  await page.waitForSelector('#box-host', { state: 'attached', timeout: 5000 })
  if (!(await page.locator('#box-host').isVisible())) await page.click('details:has(#box-host) summary')
  const boxName = await page.inputValue('#box-name')
  await page.fill('#box-host', 'Küche 1')
  await page.click('#host-save')
  await warte(200)
  pruefe((await meldung('a–z')) && (await page.locator('#c-yes').count()) === 0, 'Adresse der Box: Umlaut und Leerzeichen abgewiesen')
  await page.fill('#box-host', 'Zweite-Box.local')
  await page.click('#host-save')
  await page.click('#c-yes')
  await page.waitForSelector('#host-link', { timeout: 5000 }).catch(() => {})
  pruefe((await page.locator('#host-link').getAttribute('href').catch(() => ''))?.includes('//zweite-box.local'), 'Adresse der Box: neue Adresse zum Antippen')
  await page.keyboard.press('Escape')
  await page.evaluate(() => (document.querySelector('#sheet-scrim').click(), (location.hash = '#/start')))
  await warte(400)
  await page.evaluate(() => (location.hash = '#/ueber'))
  await page.waitForSelector('#box-host', { state: 'attached', timeout: 5000 })
  if (!(await page.locator('#box-host').isVisible())) await page.click('details:has(#box-host) summary')
  pruefe((await page.inputValue('#box-host')) === 'zweite-box' && (await page.inputValue('#box-name')) === boxName, 'Adresse der Box: geändert, der Name bleibt')

  // Ganz unten auf der Spotify-Seite: der Abstand der Anfragen im Hintergrund und „Hängenden Titel neu laden“
  await page.route('**/api/spotify', (r) => r.fulfill({ json: { state: 'ready', detail: '', hasKey: true, search: false, deviceName: 'Wolkenschloss', konto: null, redirect: 'https://zepobox.local/spotify-callback', redirectChanged: false, sync: { enabled: true, prefix: 'Wolkenschloss', earlier: '', interval: 1440, abos: [], hidden: 0, items: 0 }, status: {}, conflicts: [], blocked_until: 0 } }))
  await page.evaluate(() => (location.hash = '#/spotify'))
  await page.selectOption('#s-bg', '45', { timeout: 5000 })
  await page.locator('label.switch:has(#stall)').click()
  // (bis beides gespeichert ist, höchstens 5 s)
  let fein = []
  for (let i = 0; i < 25 && !(fein[0] === 45 && fein[1] === false); i++) {
    await warte(200)
    fein = await page.evaluate(async () => [(await (await fetch('/api/suche')).json()).settings.background_seconds, (await (await fetch('/api/settings')).json()).display.stall_retry])
  }
  pruefe(fein[0] === 45 && fein[1] === false, `Spotify: Abstand der Anfragen und „Hängenden Titel neu laden“ gespeichert (${fein})`)
  await page.unroute('**/api/spotify')

  // Die Box hat eine neue Adresse, und dem Kind fehlt ein Recht: erst eintragen, nicht gleich zum Fehler bei Spotify
  let gestartet = null
  const spNeu = (geaendert) => ({ state: 'ready', detail: '', hasKey: true, search: true, deviceName: 'Wolkenschloss', konto: { name: '', since: 1, login: { state: 'ok', until: 4e9 } }, redirect: 'https://neue-box.local/spotify-callback', redirectChanged: geaendert, sync: { enabled: true, prefix: 'Wolkenschloss', earlier: '', interval: 1440, abos: [], hidden: 0, items: 0 }, status: {}, conflicts: [], blocked_until: 0 })
  let geaendert = true
  await page.route('**/api/spotify', (r) => r.fulfill({ json: spNeu(geaendert) }))
  await page.route('**/api/spotify/konto/start', (r) => ((gestartet = r.request().postDataJSON()), r.fulfill({ status: 400, json: { error: 'Nur ein Test' } })))
  await page.route('**/api/suche', async (r) => {
    const antwort = await r.fetch()
    const d = await antwort.json()
    return r.fulfill({ json: { ...d, keys: true, konto: true, missing: true } })
  })
  await page.evaluate(() => (location.hash = '#/suche'))
  await page.locator('#s-connect').click({ timeout: 5000 })
  await page.waitForSelector('#sp-neu', { timeout: 5000 }).catch(() => {})
  await warte(400)
  const neuText = await page.locator('#sp-neu').innerText().catch(() => '')
  const neuSicht = await page.locator('#sp-neu').evaluate((el) => { const k = el.getBoundingClientRect(); return k.top < innerHeight && k.bottom > 0 }).catch(() => false)
  pruefe(gestartet === null && neuText.includes('Die Adresse der Box hat sich geändert') && neuText.includes('neue-box.local') && neuSicht, 'Spotify neu verbinden: bei neuer Adresse zuerst zur Anleitung')
  // (schmale Handys: die lange Adresse bricht um, nichts läuft über den Rand)
  const davor = page.viewportSize()
  const zuBreit = []
  for (const width of [320, 360, 390]) {
    await page.setViewportSize({ width, height: 700 })
    await warte(200)
    const mass = await page.evaluate(() => {
      const el = document.querySelector('#sp-neu')
      const drueber = el ? [...el.querySelectorAll('*')].filter((x) => x.getBoundingClientRect().right > innerWidth + 1 || (x.matches('.btn') && x.scrollWidth > x.clientWidth + 1)).length : -1
      return [document.documentElement.scrollWidth - innerWidth, drueber]
    })
    if (mass[0] > 0 || mass[1] !== 0) zuBreit.push(`${width}: ${mass}`)
    if (process.env.BILDER) await page.locator('#sp-neu').screenshot({ path: `${process.env.BILDER}/spotify-neu-${width}.png` })
  }
  if (davor) await page.setViewportSize(davor)
  pruefe(!zuBreit.length, `Spotify neu verbinden: passt auf schmale Handys ${zuBreit.join(' | ')}`)
  await page.locator('#sp-connect').click()
  await warte(400)
  pruefe(gestartet?.suche === true, 'Spotify neu verbinden: danach weiter zu Spotify und zurück zu „Suche & Wünsche“')
  // (ohne neue Adresse wie bisher gleich zu Spotify, und die Spotify-Seite bleibt ruhig)
  geaendert = false
  gestartet = null
  await page.evaluate(() => (location.hash = '#/suche'))
  await page.locator('#s-connect').click({ timeout: 5000 })
  await warte(400)
  pruefe(gestartet?.suche === true && (await page.evaluate(() => location.hash)) === '#/suche', 'Spotify neu verbinden: ohne neue Adresse gleich zu Spotify')
  geaendert = true
  await page.evaluate(() => (location.hash = '#/spotify'))
  await page.waitForSelector('#sync-status', { timeout: 5000 }).catch(() => {})
  pruefe((await page.locator('#sync-status').count()) === 1 && (await page.locator('#sp-neu').count()) === 0, 'Spotify-Seite: ohne Anlass keine Anleitung zum Neuverbinden')
  for (const u of ['**/api/spotify', '**/api/spotify/konto/start', '**/api/suche']) await page.unroute(u)

  // Reinhören vor dem Hinzufügen: Link prüfen, Folgen zeigen, am Handy abspielen (Ton und Feed erfunden)
  await page.route('**/api/media/resolve', (r) => r.fulfill({ json: { title: 'Probe-Podcast', cover: '', category: 'other', source: { kind: 'podcast', feed: 'https://example.org/probe.xml' } } }))
  await page.route('**/api/episodes/probe', (r) => r.fulfill({ json: { total: 7, episodes: Array.from({ length: 7 }, (_, i) => ({ title: `Probefolge ${7 - i}`, date: '01.12.2026', duration: 600, url: `https://example.org/${i}.wav` })) } }))
  // (eine Sekunde Stille als WAV)
  const wav = Buffer.alloc(44 + 8000, 128)
  wav.write('RIFF', 0), wav.writeUInt32LE(36 + 8000, 4), wav.write('WAVEfmt ', 8), wav.writeUInt32LE(16, 16), wav.writeUInt16LE(1, 20), wav.writeUInt16LE(1, 22)
  wav.writeUInt32LE(8000, 24), wav.writeUInt32LE(8000, 28), wav.writeUInt16LE(1, 32), wav.writeUInt16LE(8, 34), wav.write('data', 36), wav.writeUInt32LE(8000, 40)
  await page.route('https://example.org/*.wav', (r) => r.fulfill({ contentType: 'audio/wav', body: wav }))
  await page.evaluate(() => (location.hash = '#/link'))
  await page.fill('#l-url', 'https://example.org/probe.xml')
  await page.click('#l-check')
  await page.click('[data-probe-open]')
  await page.waitForSelector('.probe [data-ep]', { timeout: 5000 })
  pruefe((await page.locator('.probe [data-ep]').count()) === 5, 'Reinhören: die neuesten Folgen')
  await page.click('.probe [data-more]')
  pruefe((await page.locator('.probe [data-ep]').count()) === 7, 'Reinhören: weitere Folgen')
  await page.click('.probe [data-ep="1"]')
  await page.waitForFunction(() => document.querySelector('.probe audio')?.played.length > 0, null, { timeout: 20000 }).catch(() => {})
  pruefe(await page.evaluate(() => { const a = document.querySelector('.probe audio'); return a.src.endsWith('/1.wav') && a.played.length > 0 && !a.error && !a.hidden }), 'Reinhören: die Folge spielt am Handy')
  await page.unroute('**/api/media/resolve')
  await page.unroute('**/api/episodes/probe')

  // … und ein Hinweis auf der Startseite, der sich für diese Version schließen lässt
  // (die Box im Test ist noch nicht fertig eingerichtet: nach dem Laden öffnet sie zuerst den Assistenten)
  await page.goto(`${BASE}/?neu#/start`)
  await warte(1500)
  await page.evaluate(() => (location.hash = '#/start'))
  await page.waitForSelector('#up-close', { timeout: 15000 }).catch(() => {})
  pruefe(/Neue Version\s+Vom \d\d\.\d\d\.\d{4}\. Dauert/.test(await text()), 'Start: Hinweis auf eine neue Version')
  await page.click('#up-close')
  await warte(1200)
  pruefe((await page.locator('#up-close').count()) === 0 && !(await text()).includes('Neue Version'), 'Start: Hinweis geschlossen')
  await page.unroute('**/api/update')

  // Ein- und Ausschalten: Lampe im Schalter
  await oeffne('autoaus')
  await page.click('details:has(#led-pin) summary')
  await page.selectOption('#led-pin', '12')
  await warte(900)
  await page.evaluate(() => {
    const el = document.querySelector('[data-key="ledMin"]')
    el.value = 25
    el.dispatchEvent(new Event('input'))
    el.dispatchEvent(new Event('change'))
  })
  await warte(900)
  e = await stand()
  pruefe(e.led.pin === 12 && e.led.min === 25, `Lampe im Schalter: gespeichert (${e.led.pin}, ${e.led.min})`)

  // WLAN: verstecktes WLAN (unter „Anderes WLAN“), Passwort eines gespeicherten, neu starten
  await oeffne('wlan')
  await page.click('#w-other')
  await page.click('#w-hidden')
  await page.fill('#w-ssid', 'Unsichtbar')
  await page.fill('#w-pw', 'kurz')
  await page.click('#w-go')
  pruefe((await page.locator('#w-msg').innerText()).includes('mindestens 8 Zeichen'), 'WLAN: zu kurzes Passwort abgewiesen')
  await page.fill('#w-pw', 'erfunden123')
  await page.click('#w-go')
  await page.waitForFunction(() => document.querySelector('#content').innerText.includes('Unsichtbar'), null, { timeout: 15000 }).catch(() => {})
  pruefe((await text()).includes('Unsichtbar'), 'WLAN: mit verstecktem Netz verbunden')
  pruefe((await page.locator('[data-pw]').count()) >= 1, 'WLAN: Passwort eines gespeicherten Netzes änderbar')
  await page.click('#w-restart')
  await page.click('#c-yes')
  await warte(700)
  pruefe((await meldung('startet neu')), 'WLAN neu starten')

  // Handbuch: suchen und ein Kapitel öffnen
  await oeffne('handbuch')
  await page.fill('#hb-q', 'kopfhörer koppeln')
  await page.locator('[data-kap="ton"]').click()
  pruefe((await text()).includes('Kopplungsmodus'), 'Handbuch: Suche führt zum Kapitel')
  const kapitel = await text()
  pruefe(!kapitel.includes('spätestens nach 30 Sekunden') && /Verbindet er sich nicht gleich, tippe .*„Hören mit“/.test(kapitel), 'Handbuch: Kopfhörer sonst über „Hören mit“')

  // Bluetooth: Scheitert das Schalten, zeigt der Schalter wieder, wie es wirklich ist
  let btAn = true
  const btStand = () => ({ antwort: true, powered: btAn, paired: [] })
  await page.route('**/api/bt', (r) => (r.request().method() === 'GET' ? r.fulfill({ json: btStand() }) : r.fulfill({ status: 400, json: { error: 'Das hat nicht geklappt.' } })))
  const btSchalter = async () => {
    await page.locator('#bt-on').evaluate((el) => el.click())
    await warte(700)
    return page.locator('#bt-on').isChecked()
  }
  await oeffne('bluetooth')
  pruefe((await btSchalter()) === true, 'Bluetooth: Ausschalten ging nicht, der Schalter steht wieder auf an')
  pruefe(await meldung('nicht geklappt'), 'Bluetooth: und die Seite sagt es')
  btAn = false
  pruefe((await btSchalter()) === false && !(await text()).includes('Neue Kopfhörer finden'), 'Bluetooth: ist es inzwischen aus, zeigt die Seite das')
  pruefe((await btSchalter()) === false, 'Bluetooth: Einschalten ging nicht, der Schalter steht wieder auf aus')
  await page.unroute('**/api/bt')

  // Backup für eine MuPiBox laden und hier wieder einspielen: Es bleibt alles, wie es war
  const vorher = (await inhalte()).map((i) => i.title).sort()
  const zip = await page.evaluate(async () => [...new Uint8Array(await (await fetch('/api/backup/mupibox')).arrayBuffer())])
  pruefe(zip[0] === 0x50 && zip[1] === 0x4b, 'Backup für die MuPiBox: eine ZIP-Datei')
  await oeffne('backup')
  await page.setInputFiles('#file', { name: 'mupibox.zip', mimeType: 'application/zip', buffer: Buffer.from(zip) })
  await page.click('#restore')
  await page.click('#c-yes')
  await page.waitForFunction(() => document.querySelector('#restore-out')?.innerText.includes('übernommen'), null, { timeout: 20000 }).catch(() => {})
  pruefe((await text('#restore-out')).includes('übernommen'), 'Backup der MuPiBox eingespielt')
  const nachher = (await inhalte()).map((i) => i.title).sort()
  pruefe(nachher.length >= vorher.length - 2 && nachher.every((x) => vorher.includes(x)), `Backup der MuPiBox: Einträge wieder da (${nachher.length} von ${vorher.length})`)
  e = await stand()
  pruefe(e.led.pin === 12 && e.display.texts.blocked_heading === 'Feierabend!', 'Backup der MuPiBox: Einstellungen wieder da')

  // --- 5. Schutz der Schnittstellen (aus der angemeldeten Seite heraus)
  const schutz = await page.evaluate(async () => {
    const ohneCsrf = await fetch('/api/control', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{"action":"stop"}' })
    const zuGross = await fetch('/api/media/resolve', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ link: 'x'.repeat(3_000_000) }) }).catch(() => ({ status: 'getrennt' }))
    return { ohneCsrf: ohneCsrf.status, zuGross: zuGross.status }
  })
  pruefe(schutz.ohneCsrf === 403, `Ändern ohne CSRF-Token abgewiesen (${schutz.ohneCsrf})`)
  pruefe([413, 403, 'getrennt'].includes(schutz.zuGross), `zu große Anfrage abgewiesen (${schutz.zuGross})`)
  // (eigener Zusammenhang: ohne die Anmeldung dieses Browsers)
  const fremd = await browser.newContext()
  const ohne = await fremd.request.get(`${BASE}/api/media`)
  pruefe(ohne.status() === 401, `Medienliste ohne Anmeldung: ${ohne.status()}`)
  const host = await fremd.request.get(`${BASE}/`, { headers: { Host: 'boese.example.com' } })
  pruefe(host.status() === 421, `fremder Name der Box (DNS-Rebinding): ${host.status()}`)
  await fremd.close()

  // Protokolle: „Ton“ zeigt den Zustand des Ausgangs, die Suche nur passende Zeilen
  await page.evaluate(() => (location.hash = '#/protokolle'))
  await page.waitForSelector('#lg-sel', { timeout: 5000 })
  await page.selectOption('#lg-sel', 'ton')
  await page.waitForFunction(() => document.querySelector('#lg-view')?.textContent.includes('== Zustand um'), null, { timeout: 8000 }).catch(() => {})
  const ton = await page.locator('#lg-view').innerText()
  pruefe(/Ausgang: \S+/.test(ton) && /Lautstärke: \S+/.test(ton) && ton.includes('Tongerät'), 'Protokolle: Ton mit Zustand des Ausgangs')
  pruefe((await text()).includes('Geräte- und IP-Adressen sind durch „x“ ersetzt'), 'Protokolle: Hinweis zu den Adressen')

  // --- 6. Abmelden
  await page.click('#logout-btn')
  await page.locator('#sheet button', { hasText: 'Abmelden' }).click()
  await warte(900)
  pruefe((await text()).includes('Code'), 'abgemeldet: wieder die Anmeldeseite')
  const danach = await page.evaluate(async () => (await fetch('/api/state')).status)
  pruefe(danach === 401, 'nach dem Abmelden gilt die Sitzung nicht mehr')
} catch (e) {
  if (e !== FERTIG) fehler.push(`Abbruch: ${e.message}`)
} finally {
  await browser.close()
}

console.log(`Eltern-App: ${ok.length} Prüfungen bestanden, ${fehler.length} Fehler`)
for (const f of fehler) console.log(`  FEHLER  ${f}`)
if (fehler.length) {
  // (als Hinweis in der Zusammenfassung von GitHub Actions)
  if (process.env.GITHUB_ACTIONS) console.log(`::error title=Eltern-App::${fehler.join(' / ').slice(0, 900)}`)
  process.exit(1)
}
