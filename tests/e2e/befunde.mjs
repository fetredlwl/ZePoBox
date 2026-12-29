// Browser-Test: behobene Fehler der Eltern-App (Fehlerbericht und Nachtest, BUG-xx). Jeder Fehler soll nur
// einmal vorkommen: Jede Prüfung beschreibt das richtige Verhalten und scheitert, wenn der Fehler wiederkommt.
//
// Läuft wie eltern.mjs gegen eine frische Box ohne Display mit erfundenen Daten (tests/e2e/lauf.sh), in GitHub
// Actions bei jedem Build. Umgebung: BASE, LOGIN, BROWSER (siehe eltern.mjs).

import { readFileSync } from 'node:fs'
import { chromium } from 'playwright'

const BASE = process.env.BASE || 'http://localhost:8099'
const LOGIN = process.env.LOGIN || ''
const fehler = []
let bestanden = 0

const appJs = readFileSync(process.env.APP_JS || new URL('../../web/app.js', import.meta.url), 'utf8')
const block = appJs.slice(appJs.indexOf('const PAGES = {'), appJs.indexOf('\n}\n', appJs.indexOf('const PAGES = {')))
const seiten = [...block.matchAll(/^ {2}([a-z]+): \{/gm)].map((m) => m[1]).filter((s) => s !== 'einrichten')

const browser = await chromium.launch(process.env.BROWSER ? { channel: process.env.BROWSER } : {})
const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'de-DE' })
const page = await ctx.newPage()
// (Bilder fremder Server gibt es hier nicht: der Test hängt nicht am Internet)
const PUNKT = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')
const HIER = new URL(BASE).hostname
await ctx.route((u) => u.protocol.startsWith('http') && u.hostname !== HIER, (r) => (r.request().resourceType() === 'image' ? r.fulfill({ contentType: 'image/png', body: PUNKT }) : r.abort()))
page.on('pageerror', (e) => fehler.push(`JavaScript-Fehler: ${e.message}`))

const warte = (ms) => page.waitForTimeout(ms)
const text = async (s = '#content') => (await page.locator(s).innerText({ timeout: 3000 }).catch(() => '')) || ''
const toasts = async () => {
  for (let i = 0; i < 30; i++) {
    const t = (await page.locator('.toast').allInnerTexts()).join(' | ')
    if (t) return t
    await warte(100)
  }
  return ''
}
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
// Wie oft die Startseite in `ms` nach dem Stand fragt (friert sie ein, fragt sie nicht mehr)
const abfragen = async (ms) => {
  let n = 0
  const zaehle = (r) => {
    if (/\/api\/state/.test(r.url())) n++
  }
  page.on('request', zaehle)
  await warte(ms)
  page.off('request', zaehle)
  return n
}
const radioSpielen = async () => {
  const items = (await api('/api/media')).b.items
  await api('/api/control', { method: 'POST', body: { action: 'play', id: items.find((i) => i.source.kind === 'radio').id } })
}
const tageslimit = async (an) => (await api('/api/playtime', { method: 'PUT', body: { limit: { enabled: an } } })).s

async function fall(name, f) {
  try {
    const [gut, info] = await f()
    if (gut) bestanden++
    else fehler.push(`${name}: ${info ?? ''}`)
  } catch (e) {
    fehler.push(`${name}: Abbruch ${e.message.split('\n')[0]}`)
  }
  await page.keyboard.press('Escape').catch(() => {})
  await warte(200)
}

try {
  await page.goto(`${BASE}/${LOGIN}`)
  await page.waitForSelector('#tabbar .tab', { timeout: 10000 })
  await warte(900)
  await api('/api/setup/done', { method: 'POST' })
  await geh('start', 1200)

  await fall('BUG-13 +15 min ohne Tageslimit: kein Knopf, die Box lehnt ab', async () => {
    await tageslimit(false)
    await geh('bibliothek', 300)
    await geh('start', 1500)
    const da = await page.locator('#q-bonus').count()
    const r = await api('/api/playtime/action', { method: 'POST', body: { action: 'bonus', minutes: 15 } })
    return [da === 0 && r.s >= 400, `Knopf da: ${da}, Antwort ${r.s}`]
  })

  await fall('BUG-12 Startseite fragt nach dem Lautstärkeregler weiter nach', async () => {
    await radioSpielen()
    await geh('bibliothek', 300)
    await geh('start', 3000)
    if (!(await page.locator('#vol').count())) return [false, 'kein Regler sichtbar']
    await page.locator('#vol').click()
    await warte(600)
    const n = await abfragen(7000)
    return [n > 0, `Abfragen danach: ${n}`]
  })

  await fall('BUG-35 Regler nur antippen: Startseite fragt weiter nach', async () => {
    await geh('bibliothek', 300)
    await geh('start', 2500)
    const b = await page.locator('#vol').evaluate((e) => {
      e.scrollIntoView({ block: 'center' })
      const r = e.getBoundingClientRect()
      return { x: r.x, y: r.y + r.height / 2, w: r.width, v: Number(e.value), m: Number(e.max) || 100 }
    })
    // (genau auf den Knopf des Reglers: der Wert ändert sich nicht)
    const x = b.x + 10 + (b.w - 20) * (b.v / b.m)
    await page.mouse.move(x, b.y)
    await page.mouse.down()
    await warte(150)
    await page.mouse.up()
    await warte(500)
    const n = await abfragen(9000)
    return [n > 0, `Abfragen danach: ${n}`]
  })

  await fall('BUG-35 Berührung abgebrochen (Wischen): Startseite fragt weiter nach', async () => {
    await geh('bibliothek', 300)
    await geh('start', 2500)
    await page.evaluate(() => {
      const v = document.querySelector('#vol')
      v.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
      v.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true }))
    })
    const n = await abfragen(7500)
    return [n > 0, `Abfragen danach: ${n}`]
  })

  await fall('BUG-14 „Abspielen“ während „Ruhe sofort“ meldet nicht „Läuft auf der Box“', async () => {
    await api('/api/playtime/action', { method: 'POST', body: { action: 'quiet', minutes: 5 } })
    await geh('bibliothek')
    await page.locator('#lib-list [data-group], #lib-list [data-entry]', { hasText: 'Ivo' }).first().click()
    await warte(500)
    const knopf = page.locator('#sheet button', { hasText: 'Abspielen' })
    if (!(await knopf.count())) return [false, 'kein Abspielen-Knopf']
    await knopf.first().click()
    await warte(900)
    const t = await toasts()
    await api('/api/playtime/action', { method: 'POST', body: { action: 'clear' } })
    return [t && !/Läuft/.test(t), `Meldung „${t}“`]
  })

  await fall('BUG-07 Leeres Minutenfeld sperrt nicht den ganzen Tag', async () => {
    await tageslimit(true)
    await geh('start', 300)
    await geh('spielzeit', 1200)
    const vorher = (await api('/api/playtime')).b.rules.limit.minutes[2]
    await page.locator('[data-day="2"]').click()
    await page.fill('#day-min', '')
    await page.click('#sheet [data-ok]')
    await warte(1500)
    const nachher = (await api('/api/playtime')).b.rules.limit.minutes[2]
    return [nachher !== 0 && nachher === vorher, `vorher ${vorher}, nachher ${nachher}`]
  })

  await fall('BUG-07 Negative Minuten werden nicht still zu 0', async () => {
    await geh('start', 300)
    await geh('spielzeit', 1200)
    await page.locator('[data-day="3"]').click()
    await page.fill('#day-min', '-30')
    await page.click('#sheet [data-ok]')
    await warte(1200)
    const r = (await api('/api/playtime')).b.rules.limit.minutes[3]
    return [r !== 0, `-30 → ${r}`]
  })

  await fall('BUG-15 Zwei Handys: Einstellungen überschreiben sich nicht', async () => {
    const a = (await api('/api/settings')).b
    const p2 = await ctx.newPage()
    await p2.goto(`${BASE}/#/lautstaerke`)
    await p2.waitForSelector('#vol-fixed', { state: 'attached', timeout: 8000 })
    await api('/api/settings', { method: 'PUT', body: { idle_off_minutes: 45, display: { auto_read: !a.display.auto_read } } })
    await p2.evaluate(() => document.querySelector('#vol-fixed').click())
    await warte(1200)
    await p2.close()
    const r = (await api('/api/settings')).b
    return [r.idle_off_minutes === 45 && r.display.auto_read !== a.display.auto_read && r.volume_fixed_start !== a.volume_fixed_start, `Abschaltzeit ${r.idle_off_minutes}, Vorlesen ${r.display.auto_read}, fester Start ${r.volume_fixed_start}`]
  })

  await fall('BUG-15 Zwei Handys: verschiedene Tage der Spielzeit', async () => {
    const p2 = await ctx.newPage()
    await p2.goto(`${BASE}/#/spielzeit`)
    await p2.waitForSelector('[data-day="4"]', { timeout: 8000 })
    await api('/api/playtime', { method: 'PUT', body: { limit: { minutes: { 1: 33 } } } })
    await p2.locator('[data-day="4"]').click()
    await p2.fill('#day-min', '44')
    await p2.click('#sheet [data-ok]')
    await warte(1500)
    await p2.close()
    const r = (await api('/api/playtime')).b.rules.limit.minutes
    return [r[1] === 33 && r[4] === 44, `Di=33 und Fr=44 erwartet: ${JSON.stringify(r)}`]
  })

  await fall('BUG-15 Zwei Handys: Such-Einstellungen bleiben beide', async () => {
    await api('/api/suche/settings', { method: 'POST', body: { playlists_per_day: 3 } })
    const r = await api('/api/suche/settings', { method: 'POST', body: { background_seconds: 45 } })
    const x = r.b.settings || {}
    return [x.playlists_per_day === 3 && x.background_seconds === 45, `${r.s}: ${x.playlists_per_day}, ${x.background_seconds}`]
  })

  await fall('BUG-15 Kaputte Einstellungen werden abgelehnt, nichts ändert sich', async () => {
    const vorher = JSON.stringify((await api('/api/settings')).b)
    const antworten = []
    for (const b of [{ volume_max: 'laut' }, [], { display: 5 }, { volume_max: null }]) antworten.push((await api('/api/settings', { method: 'PUT', body: b })).s)
    const nachher = JSON.stringify((await api('/api/settings')).b)
    return [antworten.every((s) => s >= 400) && vorher === nachher, `Antworten ${antworten}, unverändert ${vorher === nachher}`]
  })

  await fall('BUG-32 Uhrzeit „+1:+2“ wird abgelehnt', async () => {
    const r = await api('/api/playtime', { method: 'PUT', body: { quiet: { schedule: { 0: [{ from: '+1:+2', to: '07:00', label: 'x' }] } } } })
    return [r.s >= 400, `Antwort ${r.s}`]
  })

  await fall('BUG-27 „Link kopieren“ bei Spotify geht auch über http', async () => {
    await geh('spotify', 1500)
    if (await page.locator('#newkey').count()) await page.click('#newkey')
    await warte(400)
    if (!(await page.locator('#copy').count())) return [false, 'kein Knopf „Link kopieren“']
    // (über http gibt es navigator.clipboard nicht)
    const kopiert = await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true })
      window.__kopiert = ''
      document.addEventListener('copy', () => (window.__kopiert = String(document.activeElement?.value || getSelection())))
      document.querySelector('#copy').click()
      return new Promise((r) => setTimeout(() => r(window.__kopiert), 400))
    })
    return [/developer\.spotify/.test(kopiert), `kopiert „${kopiert}“, Meldung „${await toasts()}“`]
  })

  await fall('BUG-26 „Zurück“ auf einer direkt geöffneten Seite bleibt in der Eltern-App', async () => {
    const p2 = await ctx.newPage()
    await p2.goto('about:blank')
    await p2.goto(`${BASE}/#/wlan`)
    await p2.waitForTimeout(1500)
    await p2.locator('#back').click()
    await p2.waitForTimeout(900)
    const u = p2.url()
    await p2.close()
    return [u.startsWith(BASE), `Adresse danach: ${u}`]
  })

  await fall('BUG-26 „Zurück“ nach einem Schritt und Neuladen führt einen Schritt zurück', async () => {
    const p2 = await ctx.newPage()
    await p2.goto('about:blank')
    await p2.goto(`${BASE}/#/einstellungen`)
    await p2.waitForTimeout(1500)
    await p2.evaluate(() => [...document.querySelectorAll('#content a,#content button,#content [data-go]')].find((e) => /WLAN/.test(e.innerText)).click())
    await p2.waitForTimeout(1200)
    await p2.reload()
    await p2.waitForTimeout(1800)
    await p2.locator('#back').click()
    await p2.waitForTimeout(900)
    const u = p2.url()
    await p2.close()
    return [u.endsWith('#/einstellungen'), `Adresse danach: ${u.replace(BASE, '')}`]
  })

  await fall('BUG-20 Hell/Dunkel verwirft keine Eingaben', async () => {
    await geh('texte', 1200)
    const feld = page.locator('#content input[data-dt], #content textarea').first()
    await feld.fill('Mein Text')
    const vorher = await feld.inputValue()
    const thema = await page.evaluate(() => document.documentElement.dataset.theme)
    await page.click('#theme-btn')
    await warte(700)
    const nachher = await page.locator('#content input[data-dt], #content textarea').first().inputValue()
    const neu = await page.evaluate(() => document.documentElement.dataset.theme)
    await page.click('#theme-btn')
    return [vorher === nachher && thema !== neu, `vorher „${vorher}“, nachher „${nachher}“, Thema ${thema}→${neu}`]
  })

  await fall('BUG-21 Update-Seite lädt erst neu, wenn eine andere Version läuft', async () => {
    // (GitHub und das Update selbst sind hier nachgestellt)
    const stand = { installed: 'aaaaaaa', result: '', result_time: 0 }
    const info = { installed: 'aaaaaaa', installed_date: '2026-12-20T10:00:00Z', installed_from: { kanal: 'dev', name: '' }, channel: 'dev', only_stable: false, latest: 'bbbbbbb', latest_name: '', published: '2026-12-23T10:00:00Z', available: true, testmodus: false, reachable: true, broken: false, broken_version: '', channels: [{ kanal: 'dev', version: 'bbbbbbb', name: '', datum: '2026-12-23T10:00:00Z' }], result: '', result_time: 0 }
    await page.route('**/api/update**', (r) => {
      if (r.request().method() === 'POST') return r.fulfill({ json: { ok: true } })
      return r.fulfill({ json: new URL(r.request().url()).searchParams.has('stand') ? stand : info })
    })
    try {
      await geh('updates', 1500)
      await page.locator('[data-kanal-go]').click()
      await page.click('#c-yes')
      await page.evaluate(() => (window.__nochDa = true))
      // die alte Version antwortet noch: nicht neu laden
      await warte(16000)
      const zuFrueh = !(await page.evaluate(() => window.__nochDa === true))
      // die neue läuft: jetzt neu laden
      stand.installed = 'bbbbbbb'
      await warte(7000)
      const neuGeladen = !(await page.evaluate(() => window.__nochDa === true))
      return [!zuFrueh && neuGeladen, `zu früh neu geladen: ${zuFrueh}, danach neu geladen: ${neuGeladen}`]
    } finally {
      await page.unroute('**/api/update**')
    }
  })

  await fall('BUG-34 Keine Seite lässt sich seitlich schieben (390 und 320 px)', async () => {
    const breit = []
    for (const b of [390, 320]) {
      await page.setViewportSize({ width: b, height: 700 })
      for (const id of seiten) {
        await geh(id, 300).catch((e) => { throw new Error(`${id}@${b}: ${e.message}`) })
        await page.waitForLoadState('networkidle', { timeout: 4000 }).catch(() => {})
        await warte(300)
        const ueber = await page.evaluate(() => {
          const e = document.scrollingElement
          const c = document.querySelector('#content')
          return Math.max(e.scrollWidth - e.clientWidth, c ? c.scrollWidth - c.clientWidth : 0)
        })
        if (ueber > 1) breit.push(`${id}@${b}px +${ueber}`)
      }
    }
    await page.setViewportSize({ width: 390, height: 844 })
    return [breit.length === 0, breit.join(', ')]
  })

  // (260 px: wie ein Handy mit 150 % Zoom)
  await fall('Querformat und großer Zoom: nichts ragt heraus, der Hauptknopf ist erreichbar', async () => {
    const falsch = []
    for (const [b, h, welche] of [[844, 390, seiten], [260, 560, ['start', 'spielzeit', 'bibliothek', 'einstellungen', 'passwort']]]) {
      await page.setViewportSize({ width: b, height: h })
      for (const id of welche) {
        await geh(id, 300)
        await warte(300)
        const ueber = await page.evaluate(() => {
          const e = document.scrollingElement
          const c = document.querySelector('#content')
          return Math.max(e.scrollWidth - e.clientWidth, c ? c.scrollWidth - c.clientWidth : 0)
        })
        if (ueber > 1) falsch.push(`${id}@${b}px +${ueber}`)
      }
      await geh('passwort', 400)
      await page.locator('#others').click()
      const knopf = page.locator('#c-yes')
      await knopf.scrollIntoViewIfNeeded()
      const k = await knopf.boundingBox()
      if (!k || k.y < 0 || k.y + k.height > h || k.x < 0 || k.x + k.width > b) falsch.push(`Knopf im Fenster @${b}px ${JSON.stringify(k)}`)
      await page.keyboard.press('Escape')
      // … auch in einem langen Fenster (Eintrag bearbeiten)
      await geh('bibliothek', 900)
      await page.locator('#lib-list [data-group]', { hasText: 'Ivo' }).first().click()
      await warte(300)
      const s = await page.locator('#i-save').boundingBox()
      if (!s || s.y < 0 || s.y + s.height > h) falsch.push(`Speichern @${b}px ${JSON.stringify(s)}`)
      await page.keyboard.press('Escape')
    }
    await page.setViewportSize({ width: 390, height: 844 })
    return [falsch.length === 0, falsch.join(', ')]
  })

  await fall('Fehlermeldungen bleiben neun Sekunden stehen, ein Tipp räumt sie weg', async () => {
    await geh('passwort')
    await page.fill('#pw1', 'kurz')
    await page.click('#pw-save')
    const t = page.locator('.toast', { hasText: 'Mindestens 6 Zeichen' })
    await warte(5000)
    const steht = await t.count()
    await t.click({ timeout: 1000 }).catch(() => {})
    const weg = (await t.count()) === 0
    await page.click('#pw-save')
    await warte(9800)
    return [steht === 1 && weg && (await t.count()) === 0, JSON.stringify({ steht, weg, danach: await t.count() })]
  })

  await fall('Beschädigte Dateien: Jeder Hinweis steht auf „Start“ und führt weiter', async () => {
    const alle = { 'bibliothek-kopie abos-kopie': 'inhalte', bibliothek: 'backup', abos: 'spotify', 'spielzeit-kopie': 'spielzeit', zaehler: 'spielzeit', 'einstellungen-kopie': 'zustand', anmeldung: 'passwort' }
    await page.route('**/api/state', async (r) => {
      const antwort = await r.fetch()
      return r.fulfill({ response: antwort, json: { ...(await antwort.json()), schaden: Object.keys(alle).flatMap((x) => x.split(' ')), nicht_gespeichert: [{ was: 'wunsch', text: 'Ein neuer Wunsch ist nicht gespeichert.' }, { was: 'reihenfolge', text: 'Die neue Reihenfolge ist nicht gespeichert.' }] } })
    })
    await geh('zustand', 300)
    await geh('start', 1500)
    const falsch = []
    for (const [was, ziel] of Object.entries(alle)) {
      const z = page.locator(`[data-schaden="${was}"]`)
      if ((await z.count()) !== 1 || (await z.getAttribute('data-go')) !== ziel || !/beschädigt|weiß nicht mehr|Passwort neu/.test(await z.innerText())) falsch.push(was)
    }
    if ((await page.locator('[data-schaden="abos-kopie"]').count()) !== 0) falsch.push('Bibliothek und Abos doppelt')
    for (const was of ['wunsch', 'reihenfolge']) if (!(await text(`[data-schaden="${was}"]`)).includes('nicht gespeichert')) falsch.push(was)
    if (process.env.BILD) await page.screenshot({ path: `${process.env.BILD}/hinweise.png`, fullPage: true })
    await page.unroute('**/api/state')
    return [falsch.length === 0, falsch.join(', ')]
  })

  // Die Box führt es aus, antwortet aber wie bei voller Karte: Die Liste muss trotzdem zeigen, was gilt
  await fall('Entscheidung gilt, ist aber nicht gespeichert: Der Wunsch steht nicht mehr unter „offen“', async () => {
    const vollekarte = async (r) => {
      const antwort = await r.fetch()
      return r.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: antwort.ok() ? 'Deine Entscheidung gilt, ist aber nicht gespeichert.' : 'abgelehnt' }) })
    }
    await page.route('**/api/suche/wuensche', (r) => (r.request().method() === 'POST' ? vollekarte(r) : r.continue()))
    await geh('wuensche', 800)
    const offen = page.locator('#rows-open [data-w-no]')
    const vorher = await offen.count()
    await offen.first().click()
    // (auf die Antwort warten statt eine feste Zeit: Räumt der Test auf, solange sie noch unterwegs ist, bricht er ab)
    await page.locator('.toast', { hasText: 'gilt, ist aber nicht gespeichert' }).first().waitFor({ timeout: 20000 })
    for (let i = 0; i < 50 && (await offen.count()) === vorher; i++) await warte(100)
    const nachher = await offen.count()
    const meldung = await page.locator('.toast').allInnerTexts()
    await page.unroute('**/api/suche/wuensche')
    return [vorher > 0 && nachher === vorher - 1 && meldung.filter((t) => t.includes('gilt, ist aber nicht gespeichert')).length === 1, JSON.stringify({ vorher, nachher, meldung })]
  })

  await fall('Gleiche Meldungen stapeln sich nicht, Zwischenstände gehen von selbst', async () => {
    await geh('passwort')
    await page.fill('#pw1', 'kurz')
    for (let i = 0; i < 3; i++) await page.click('#pw-save')
    const gleich = await page.locator('.toast', { hasText: 'Mindestens 6 Zeichen' }).count()
    await geh('startbilder', 800)
    await page.route('**/api/bilder-foto', () => {})
    await page.setInputFiles('#boot-file', 'web/logo.svg')
    const stand = page.locator('.toast', { hasText: 'Foto wird übertragen' })
    await stand.waitFor({ timeout: 5000 })
    await warte(4200)
    const danach = await stand.count()
    await page.unroute('**/api/bilder-foto')
    return [gleich === 1 && danach === 0, JSON.stringify({ gleich, danach })]
  })

  await fall('Umschalten und gleich weitertippen: kein Fehler auf der nächsten Seite', async () => {
    const vorher = fehler.length
    const bt = { powered: true, paired: [{ name: 'Erfundener Kopfhörer', mac: '00:11:22:33:44:55', connected: true, battery: 80 }] }
    // (die Box antwortet erst, wenn die nächste Seite schon da ist)
    const spaet = async (r) => {
      if (r.request().method() !== 'GET') await warte(1200)
      await r.fulfill({ json: bt }).catch(() => {})
    }
    await page.route('**/api/bt', spaet)
    await geh('bluetooth')
    await page.locator('#bt-on').evaluate((e) => e.click())
    await geh('rechtliches', 400)
    const da = await text()
    await warte(1500)
    const btGut = da.length > 100 && (await text()) === da
    await page.unroute('**/api/bt')
    // Display: eine Rubrik ausblenden, die Antwort kommt nach dem Weitertippen
    await page.route('**/api/settings', async (r) => {
      if (r.request().method() !== 'GET') await warte(1200)
      await r.continue().catch(() => {})
    })
    await geh('display')
    const rubrik = page.locator('input[data-cat]').first()
    const gefunden = await rubrik.count()
    if (gefunden) await rubrik.evaluate((e) => e.click())
    await geh('rechtliches', 400)
    await warte(1800)
    if (gefunden) {
      await geh('display')
      await rubrik.evaluate((e) => e.click())
      await warte(1800)
    }
    await page.unroute('**/api/settings')
    return [btGut && gefunden > 0 && fehler.length === vorher, JSON.stringify({ btGut, gefunden, neu: fehler.slice(vorher) })]
  })
  await fall('Gast: Alltägliches geht, Heikles erst nach dem Anmelden', async () => {
    const aus = await api('/api/login-required', { method: 'POST', body: { required: false, confirmed: true } })
    const gastCtx = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'de-DE' })
    const g = await gastCtx.newPage()
    try {
      await g.goto(BASE)
      await g.waitForSelector('#tabbar .tab', { timeout: 10000 })
      const steuern = await g.evaluate(async () => {
        const csrf = (await (await fetch('/api/session')).json()).csrf
        return (await fetch('/api/control', { method: 'POST', headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: '{"action":"volume","value":20}' })).status
      })
      await g.evaluate(() => (location.hash = '#/passwort'))
      await g.waitForSelector('#gast-an', { timeout: 5000 })
      const gesperrt = (await g.locator('#pw1').count()) === 0 && (await g.locator('#content').innerText()).includes('So kann niemand sonst im Heimnetz das Passwort ändern.')
      // die anderen heiklen Aktionen erklären es beim Antippen
      await g.click('#others')
      await g.waitForSelector('#c-yes, #anmelden', { timeout: 5000 })
      await g.locator('#c-yes').click({ timeout: 1000 }).catch(() => {})
      await g.waitForSelector('#anmelden', { timeout: 5000 })
      const erklaert = gesperrt && (await g.locator('.toast').count()) === 0 && (await g.locator('#sheet').innerText()).includes('Dafür musst du dich anmelden. So kann das niemand sonst im Heimnetz ändern.')
      if (process.env.BILD) await g.screenshot({ path: `${process.env.BILD}/gast.png` })
      await g.click('#anmelden')
      const seite = await g.locator('#code-form').count()
      const passwort = (await api('/api/session')).b.hasPassword
      // zurück geht auch ohne Anmeldung; nach dem Anmelden dieselbe Seite, und nun geht es
      await g.click('#gast-back')
      await g.waitForSelector('#gast-an', { timeout: 5000 })
      await g.click('#gast-an')
      await g.route('**/api/login/code', async (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, csrf: 'x', hasPassword: false }) }))
      await g.fill('#code', '123456')
      await g.click('#code-form button')
      await g.waitForSelector('#pw-save', { timeout: 5000 })
      const dort = await g.evaluate(() => location.hash)
      return [aus.s === 200 && steuern === 200 && erklaert && seite === 1 && passwort === false && dort === '#/passwort', JSON.stringify({ aus: aus.s, steuern, erklaert, seite, passwort, dort })]
    } finally {
      await gastCtx.close()
      await api('/api/login-required', { method: 'POST', body: { required: true } })
    }
  })
} catch (e) {
  fehler.push(`Abbruch: ${e.message}`)
} finally {
  await browser.close()
}

console.log(`Behobene Fehler: ${bestanden} Prüfungen bestanden, ${fehler.length} Fehler`)
for (const f of fehler) console.log(`  FEHLER  ${f}`)
if (fehler.length) {
  if (process.env.GITHUB_ACTIONS) console.log(`::error title=Behobene Fehler::${fehler.join(' / ').slice(0, 900)}`)
  process.exit(1)
}
