// Sicherheits-Updates des Betriebssystems in der Eltern-App: Karte „Updates“ und Hinweis auf der Startseite.
// Läuft wie eltern.mjs gegen eine Box ohne Display im Simulationsmodus (tests/e2e/lauf.sh). Was GitHub meldet, ist
// erfunden; der System-Stand kommt von der Box selbst oder, wo ein alter Stand gebraucht wird, ebenfalls erfunden.
// CHROMIUM=/usr/bin/chromium: ein installierter Browser statt dem von Playwright.

import { chromium } from 'playwright'

const BASE = process.env.BASE || 'http://localhost:8099'
const fehler = []
const ok = []
const pruefe = (bedingung, text) => (bedingung ? ok : fehler).push(text)

const browser = await chromium.launch(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : {})
const page = await (await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'de-DE' })).newPage()
page.on('pageerror', (e) => fehler.push(`JavaScript-Fehler: ${e.message}`))

// Was die Seite an die Box schickt, in dieser Reihenfolge
const geschickt = []
page.on('request', (r) => r.method() === 'POST' && /\/api\/(system-)?update$/.test(new URL(r.url()).pathname) && geschickt.push(new URL(r.url()).pathname))

let neu = false
let abgelehnt = false
await page.route((u) => u.pathname === '/api/update', (r) => {
  if (r.request().method() === 'POST') return r.fulfill(abgelehnt ? { status: 400, json: { error: 'Das System wird gerade aktualisiert.' } } : { json: {} })
  const version = (name, kennung, datum) => ({ kanal: 'stabil', name, version: kennung, datum })
  r.fulfill({
    json: {
      installed: 'aaaaaaa', installed_date: '2026-11-01T00:00:00Z', installed_from: { kanal: 'stabil', name: 'v1.0' }, channel: 'stabil',
      channels: [neu ? version('v1.1', 'bbbbbbb', '2026-12-01T00:00:00Z') : version('v1.0', 'aaaaaaa', '2026-11-01T00:00:00Z')],
      reachable: true, latest: neu ? 'bbbbbbb' : 'aaaaaaa', available: neu, broken: false, left: false, previous: null,
    },
  })
})
let system = null // null: die Box antwortet selbst
await page.route('**/api/system-update', (r) => (system && r.request().method() === 'GET' ? r.fulfill({ json: system }) : r.continue()))

const warte = (ms) => page.waitForTimeout(ms)
const text = async () => (await page.locator('#content').innerText({ timeout: 5000 }).catch(() => '')) || ''
const seite = async (name) => {
  await page.evaluate(() => (location.hash = '#/ueber'))
  await warte(500)
  await page.evaluate((n) => (location.hash = `#/${n}`), name)
  await warte(1500)
}
const knoepfe = () => page.locator('#content button:visible', { hasText: /^\s*Aktualisieren\s*$/ }).count()

try {
  await page.goto(`${BASE}/${process.env.LOGIN || ''}`)
  await page.waitForSelector('#tabbar .tab', { timeout: 10000 })
  await warte(900)

  // Noch nie geholt: ein Knopf, danach vorgemerkt
  await seite('updates')
  pruefe((await text()).includes('noch keine Sicherheits-Updates'), 'Karte: noch nie geholt')
  pruefe((await knoepfe()) === 1, 'Karte: genau ein Knopf „Aktualisieren“')
  await page.click('#sys-go')
  await warte(1000)
  pruefe(/vorgemerkt|wird gerade aktualisiert|Fertig:/.test(await text()), 'nach dem Tippen: die Karte sagt, was ist')
  // (der Ersatz läuft ein paar Sekunden; die Karte verfolgt ihn und sagt, wie er ausging)
  await page.waitForFunction(() => document.querySelector('#content').innerText.includes('Fertig: Die Sicherheits-Updates'), null, { timeout: 60000 })
  pruefe(true, 'am Ende steht das Ergebnis')
  pruefe(geschickt.join() === '/api/system-update', `nur das System vorgemerkt (${geschickt})`)

  // Läuft gerade
  system = { zustand: 'laeuft', ausgabe: [], erfolg: null, grund: '', wartend: null, wartet: false }
  await seite('updates')
  pruefe((await text()).includes('Das System wird gerade aktualisiert'), 'Karte: läuft gerade')
  pruefe((await knoepfe()) === 0, 'während des Laufs kein Knopf für das System')

  // Vorgemerkt: Der Satz stimmt auch, wenn es erst beim nächsten Einschalten losgeht (nach dem ersten Update), und
  // verlangt dann nicht, den Stecker stecken zu lassen
  system = { zustand: 'nie', ausgabe: [], erfolg: null, grund: '', wartend: null, wartet: true }
  await seite('updates')
  pruefe((await text()).includes('Die Sicherheits-Updates sind vorgemerkt. Sie kommen gleich oder beim nächsten Einschalten.'), 'vorgemerkt: gleich oder beim nächsten Einschalten')
  pruefe(!/Gleich geht es los|Stecker/.test(await text()), 'vorgemerkt: kein falsches Versprechen')

  // Ging der Dienst gar nicht los, steht noch das alte „ok“ da: Das ist kein „Fertig“
  const gestern = Math.floor(Date.now() / 1000) - 86400
  system = { zustand: 'fertig', ausgabe: [], erfolg: gestern, grund: 'ok', wartend: 0, wartet: true }
  await seite('updates')
  system = { ...system, wartet: false }
  await warte(5000)
  pruefe((await text()).includes('Es ging nicht los'), 'nicht gestartet: die Karte sagt es')
  pruefe(!(await text()).includes('Fertig:'), 'nicht gestartet: kein „Fertig“')

  // Neue ZePoBox und alter Stand: ein Knopf für beides, erst die ZePoBox, dann vormerken
  system = { zustand: 'fertig', ausgabe: [], erfolg: Math.floor(Date.now() / 1000) - 40 * 86400, grund: 'ok', wartend: 2, wartet: false }
  neu = true
  await seite('updates')
  pruefe((await text()).includes('System-Stand vom'), 'Karte: Datum des Stands')
  pruefe((await knoepfe()) === 1, 'neue Version: nur ein Knopf „Aktualisieren“')

  abgelehnt = true
  geschickt.length = 0
  await page.click('[data-kanal-go]')
  await page.click('#c-yes')
  await warte(1000)
  pruefe((await page.locator('.toast').allInnerTexts()).join().includes('Das System wird gerade aktualisiert'), 'abgelehnt: die Seite sagt, warum')
  pruefe(geschickt.join() === '/api/update', `abgelehnt: nichts vorgemerkt (${geschickt})`)

  abgelehnt = false
  geschickt.length = 0
  await seite('updates')
  await page.click('[data-kanal-go]')
  await page.click('#c-yes')
  await warte(1500)
  pruefe(geschickt.join() === '/api/update,/api/system-update', `ein Tipp: ZePoBox, dann System (${geschickt})`)

  // Startseite: ab 30 Tagen ein Hinweis, der sich schließen lässt
  neu = false
  // (nach dem Neuladen führt eine neue Box in die Einrichtung: erst dann zur Startseite)
  const startNeu = async () => {
    await page.reload()
    await warte(1500)
    await seite('start')
    await warte(1500)
  }
  await startNeu()
  pruefe((await text()).includes('Sicherheits-Updates'), 'Startseite: Hinweis nach 40 Tagen')
  await page.click('#sys-close')
  await warte(1500)
  pruefe((await page.locator('#sys-close').count()) === 0, 'Startseite: Hinweis geschlossen')

  system = { ...system, erfolg: Math.floor(Date.now() / 1000) - 5 * 86400 }
  await page.evaluate(() => localStorage.clear())
  await startNeu()
  pruefe((await page.locator('#sys-close').count()) === 0, 'Startseite: nach 5 Tagen kein Hinweis')
} catch (e) {
  fehler.push(`Abbruch: ${e.message.split('\n')[0]}`)
}

await browser.close()
for (const t of ok) console.log(`ok      ${t}`)
for (const t of fehler) console.log(`FEHLER  ${t}`)
console.log(`system.mjs: ${ok.length} ok, ${fehler.length} Fehler`)
process.exit(fehler.length ? 1 : 0)
