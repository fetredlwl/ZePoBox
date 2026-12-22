// Browser-Test der Eltern-Seite (Teil des Testkonzepts, docs/testkonzept.md, Ebene 4).
//
// Läuft gegen eine Box ohne Display im Simulationsmodus (`zepobox --ohne-display config.toml`), in GitHub Actions
// bei jedem Build und am PC mit `tests/e2e/lauf.sh`. Nur erfundene Daten (fixtures/).
//
// Umgebung: BASE (z. B. http://localhost:8099), LOGIN (der Teil „#login=…“ aus dem Protokoll der Box),
// BROWSER (leer: Chromium von Playwright; „msedge“ oder „chrome“: der installierte Browser).
//
// Prüft: Anmeldung, jede Seite lädt ohne Fehler, die wichtigsten Abläufe, Schutz der Schnittstellen.

import { readFileSync } from 'node:fs'
import { chromium } from 'playwright'

const BASE = process.env.BASE || 'http://localhost:8099'
const LOGIN = process.env.LOGIN || ''
const fehler = []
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
page.on('pageerror', (e) => fehler.push(`JavaScript-Fehler: ${e.message}`))
page.on('console', (m) => {
  // (abgewiesene Anfragen 4xx gehören zu den Prüfungen; alles andere ist ein Fehler)
  // (die übergroße Anfrage unten: die Box darf die Leitung trennen, bevor alles gesendet ist)
  const getrennt = m.location().url.endsWith('/api/media/resolve') && /ERR_CONNECTION/.test(m.text())
  // (die Seite Verschlüsselung probiert, ob das Gerät dem Zertifikat der Box traut: hier noch nicht)
  const probe = m.location().url.endsWith('/manifest.webmanifest') && /ERR_CERT_AUTHORITY_INVALID/.test(m.text())
  if (m.type() === 'error' && !getrennt && !probe && !/status of 4\d\d/.test(m.text())) fehler.push(`Konsole: ${m.text()}`)
})
page.on('response', (r) => {
  if (r.status() >= 500 && !r.url().includes('/api/diagnose/senden')) fehler.push(`Antwort ${r.status()}: ${new URL(r.url()).pathname}`)
})

const text = async (sel = '#content') => (await page.locator(sel).innerText({ timeout: 5000 }).catch(() => '')) || ''
const warte = (ms) => page.waitForTimeout(ms)
const toasts = async () => (await page.locator('.toast').allInnerTexts()).join(' | ')

try {
  // --- 1. Ohne Anmeldung: nur die Anmeldeseite
  await page.goto(`${BASE}/`)
  await warte(800)
  pruefe((await text()).includes('Code'), 'ohne Anmeldung: Anmeldeseite')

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

  // --- 3. Jede Seite lädt, zeigt etwas und meldet keinen Fehler
  for (const id of seiten) {
    if (id === 'einrichten') continue // (führt nach der Einrichtung zur Startseite)
    const vorher = fehler.length
    await page.evaluate((s) => (location.hash = `#/${s}`), id)
    await warte(900)
    const t = await text()
    pruefe(t.trim().length > 20, `Seite ${id}: zeigt Inhalt`)
    pruefe(!/Das hat nicht geklappt|nicht erreichbar|Bitte anmelden/.test(t), `Seite ${id}: keine Fehlermeldung`)
    if (fehler.length > vorher) fehler.push(`(auf Seite ${id})`)
  }

  // --- 4. Abläufe
  // Bibliothek: die erfundenen Beispiele sind da; ein Eintrag lässt sich umbenennen und zurückbenennen
  await page.evaluate(() => (location.hash = '#/bibliothek'))
  await warte(900)
  const kacheln = page.locator('#content [data-item]')
  pruefe((await kacheln.count()) > 0, 'Bibliothek: Einträge sichtbar')
  const umbenennen = async (neu) => {
    await page.locator('#content [data-item]').first().click()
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

  // Startseite: +15 min und Durchsage
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(1200)
  await page.click('#q-bonus')
  await warte(800)
  pruefe((await toasts()).includes('15 Minuten'), 'Start: +15 min')
  await page.click('#q-say')
  await page.fill('#say-text', 'Abendessen ist fertig')
  await page.click('#say-go')
  await warte(800)
  pruefe((await toasts()).includes('sagt es gleich'), 'Start: Durchsage')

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
  await umschalten('vol-fixed')
  await oeffne('bluetooth')
  await umschalten('bt-auto')
  e = await stand()
  pruefe(e.display.texts.blocked_heading === 'Feierabend!' && e.display.stage === true, 'Texte: gespeichert, Ansicht unverändert')
  pruefe(e.display.episode_progress === false && e.display.episode_days === 0, 'Podcasts: Hörstand aus, Stelle unbegrenzt')
  pruefe(e.volume_fixed_start === false && e.bt_auto === true, 'Lautstärke wie zuletzt, Bluetooth von selbst')

  // Sprachausgabe: Vorlage, Restzeit
  await oeffne('sprachausgabe')
  pruefe((await text()).includes('Google'), 'Sprachausgabe: sagt, wer spricht')
  await page.fill('#sp-tpl', 'Oma ist da!')
  await page.click('#sp-tpl-add')
  await warte(900)
  await umschalten('sp-rest')
  await page.click('#sp-rest-min [data-v="10"]')
  await warte(700)
  e = await stand()
  pruefe(e.speech.rest && e.speech.rest_minutes === 10 && e.speech.templates.includes('Oma ist da!'), 'Sprachausgabe: Restzeit und Vorlage gespeichert')
  await page.click('#sp-try-go')
  await warte(500)
  pruefe((await toasts()).includes('Die Box spricht'), 'Sprachausgabe: Probe')

  // Eintrag: eigenes Cover vom Handy, Reihenfolge, Auswahl der Folgen
  await oeffne('bibliothek')
  const podcast = await page.evaluate(async () => (await (await fetch('/api/media')).json()).items.find((i) => i.source.kind === 'podcast'))
  await page.click(`[data-cat="${podcast.category}"]`)
  await page.click(`[data-item="${podcast.id}"]`)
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
  pruefe((await text()).includes('Lumi 9: Der Wunsch') && (await text()).includes('Vom Kind auf die Startseite geholt'), 'Freigabe steht im Vorrat und unter „Vom Kind geholt“')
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
  for (const key of ['display', 'pool', 'wishes', 'podcasts', 'sort_start']) await schalter(key)
  const gesetzt = await page.evaluate(async () => (await (await fetch('/api/suche')).json()).settings)
  pruefe(gesetzt.display && gesetzt.pool && gesetzt.wishes && gesetzt.podcasts && gesetzt.sort_start && !gesetzt.radio, 'Suche am Display: Schalter gespeichert')
  pruefe(!(await page.locator('[data-s="tracks"]').isDisabled()), 'Songs lassen sich jetzt einschalten')

  // Spotify: ohne Zugangsdaten zeigt die Seite die Einrichtung der Suche
  await page.evaluate(() => (location.hash = '#/spotify'))
  await warte(1200)
  pruefe((await page.locator('#sp-id').count()) === 1 || (await text()).includes('Schlüssel'), 'Spotify: Einrichtung sichtbar')

  // „Startet mit“: gespeichert und nach dem Neuladen noch da
  await page.evaluate(() => (location.hash = '#/display'))
  await warte(1200)
  await page.selectOption('#start-cat', 'music')
  await warte(900)
  const startet = await page.evaluate(async () => (await (await fetch('/api/settings')).json()).display?.start_category)
  pruefe(startet === 'music', `Startet mit: gespeichert (${startet})`)

  // Spotify neu starten, Betriebssystem aktualisieren
  await page.evaluate(() => (location.hash = '#/neustart'))
  await warte(900)
  await page.click('#re-spotify')
  await warte(600)
  pruefe((await toasts()).includes('Spotify startet neu'), 'Spotify neu starten')
  await page.evaluate(() => (location.hash = '#/updates'))
  await page.waitForSelector('#sys-go', { timeout: 20000 })
  await page.click('#sys-go')
  await page.locator('#sheet button', { hasText: 'Aktualisieren' }).click()
  await warte(700)
  pruefe((await page.locator('#sys-box').innerText()).includes('nicht vom Strom'), 'Betriebssystem: läuft')
  await page.waitForSelector('#sys-reboot', { timeout: 15000 })
  pruefe((await page.locator('#sys-box').innerText()).includes('aktualisiert'), 'Betriebssystem: fertig, neu starten angeboten')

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
  await warte(900)
  const bilder = await page.evaluate(async () => (await (await fetch('/api/settings')).json()).display)
  pruefe(bilder?.start_picture === 'burg' && bilder?.maintenance_picture === 'mond', `Startbilder: gespeichert (${bilder?.start_picture}, ${bilder?.maintenance_picture})`)
  pruefe(bilder?.start_category === 'music', 'Startbilder: andere Einstellungen bleiben')
  const foto = await page.evaluate(() => { const c = document.createElement('canvas'); c.width = 300; c.height = 200; const g = c.getContext('2d'); g.fillStyle = '#c33'; g.fillRect(0, 0, 300, 200); return c.toDataURL('image/png').split(',')[1] })
  await page.setInputFiles('#boot-file', { name: 'foto.png', mimeType: 'image/png', buffer: Buffer.from(foto, 'base64') })
  await page.waitForSelector('[data-pic="eigenes"][aria-pressed="true"]', { timeout: 15000 }).catch(() => {})
  pruefe((await page.locator('[data-pic="eigenes"][aria-pressed="true"]').count()) === 1 && (await bildDa('#boot-img')), 'Startbilder: eigenes Foto')
  await page.click('#boot-del')
  await warte(1200)
  pruefe((await page.locator('[data-pic="eigenes"]').count()) === 0 && (await page.locator('[data-pic="zufall"]').getAttribute('aria-pressed')) === 'true', 'Startbilder: Foto gelöscht, wieder zufällig')

  // Updates: neben jeder Version ihr Datum (Antwort von GitHub vorgegeben)
  await page.route('**/api/update', (r) => r.fulfill({ json: { installed: 'aaaaaaa', installed_date: '2026-12-01T12:00:00Z', latest: 'bbbbbbb', published: '2026-12-15T12:00:00Z', available: true, reachable: true, broken: false } }))
  await page.evaluate(() => (location.hash = '#/start'))
  await warte(500)
  await page.evaluate(() => (location.hash = '#/updates'))
  await page.waitForSelector('#upd', { timeout: 15000 })
  const versionen = await page.locator('#upd-box').innerText()
  pruefe(/aaaaaaa · 01\.12\.2026/.test(versionen) && /bbbbbbb · 15\.12\.2026/.test(versionen), 'Updates: Datum neben beiden Versionen')
  await page.unroute('**/api/update')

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

  // --- 6. Abmelden
  await page.click('#logout-btn')
  await page.locator('#sheet button', { hasText: 'Abmelden' }).click()
  await warte(900)
  pruefe((await text()).includes('Code'), 'abgemeldet: wieder die Anmeldeseite')
  const danach = await page.evaluate(async () => (await fetch('/api/state')).status)
  pruefe(danach === 401, 'nach dem Abmelden gilt die Sitzung nicht mehr')
} catch (e) {
  fehler.push(`Abbruch: ${e.message}`)
} finally {
  await browser.close()
}

console.log(`Eltern-Seite: ${ok.length} Prüfungen bestanden, ${fehler.length} Fehler`)
for (const f of fehler) console.log(`  FEHLER  ${f}`)
if (fehler.length) {
  // (als Hinweis in der Zusammenfassung von GitHub Actions)
  if (process.env.GITHUB_ACTIONS) console.log(`::error title=Eltern-Seite::${fehler.join(' / ').slice(0, 900)}`)
  process.exit(1)
}
