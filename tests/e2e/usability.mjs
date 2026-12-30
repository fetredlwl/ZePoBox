// Browser-Test: Punkte aus dem Usability-Report vom 23.12.2026, die die Eltern-App betreffen (U-02, U-07, U-12,
// U-13, U-14, U-15), und vom 24.12.2026 (E-02 bis E-18). Jede Prüfung beschreibt das gewünschte Verhalten.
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

  await fall('E-04 Startseite: Wiedergabe mit Lautstärke ohne Scrollen, Hinweise darunter in „Für dich“', async () => {
    const lage = await page.evaluate(() => {
      const y = (s) => document.querySelector(s)?.getBoundingClientRect()
      return { ende: y('.card.now')?.bottom, reiter: y('#tabbar')?.top, you: y('#for-you')?.top, box: y('#box-tiles')?.top, sofort: y('#q-quiet')?.top, karten: document.querySelectorAll('#blocker, #unlock').length }
    })
    const zahl = await text('#tabbar .badge')
    const t = await text()
    return [lage.ende <= lage.reiter && lage.sofort < lage.you && lage.you < lage.box && lage.karten <= 1 && zahl === '2' && !t.includes('Hier tippen'), JSON.stringify({ ...lage, zahl })]
  })

  await fall('E-04 Kacheln der Box führen zu ihren Seiten', async () => {
    const falsch = []
    for (const [id, ziel] of [['tile-wlan', 'wlan'], ['tile-spotify', 'spotify'], ['tile-phones', 'bluetooth'], ['tile-vol', 'lautstaerke']]) {
      await geh('start', 900)
      await page.click(`#${id}`)
      await warte(400)
      if (!page.url().endsWith(`#/${ziel}`)) falsch.push(`${id}: ${page.url()}`)
    }
    return [falsch.length === 0, falsch.join(', ')]
  })

  await fall('E-03 Box antwortet nicht: Hinweis, jeder Tipp sagt es, danach von selbst wieder gut', async () => {
    await geh('start', 1200)
    const weg = 'Die Box antwortet nicht. Ist sie an und im WLAN?'
    await ctx.route('**/api/**', (r) => r.abort())
    // (vor dem Hinweis: ein Tipp, der ins Leere geht, meldet sich)
    await page.click('[data-sleep="15"]')
    const sofort = await page.locator('.toast', { hasText: weg }).first().waitFor({ timeout: 4000 }).then(() => true, () => false)
    await page.waitForSelector('#away', { timeout: 15000 })
    // (Fehler bleiben neun Sekunden stehen; ein Tipp räumt sie weg)
    for (const t of await page.locator('.toast').all()) await t.click({ timeout: 1000 }).catch(() => {})
    const weggetippt = (await page.locator('.toast').count()) === 0
    await page.locator('[data-ctl="toggle"], #q-quiet').first().click({ force: true })
    const gesperrt = await page.locator('.toast', { hasText: weg }).first().waitFor({ timeout: 2000 }).then(() => true, () => false)
    await geh('lautstaerke', 800)
    const andere = (await text()).includes(weg)
    await geh('start', 500)
    await ctx.unroute('**/api/**')
    const zurueck = await page.locator('#away').waitFor({ state: 'detached', timeout: 10000 }).then(() => true, () => false)
    return [sofort && gesperrt && andere && zurueck, JSON.stringify({ sofort, gesperrt, andere, zurueck })]
  })

  await fall('E-02 Wünsche: Der Name ist bei 320, 390 und 430 px ganz zu lesen', async () => {
    const schlecht = []
    for (const width of [320, 390, 430]) {
      await page.setViewportSize({ width, height: 844 })
      await geh('start', 300)
      await geh('wuensche', 900)
      const m = await page.locator('.hit', { hasText: 'Lumi 9: Der Wunsch' }).evaluate((z) => {
        const b = z.querySelector('b')
        return { frei: b.clientWidth, noetig: b.scrollWidth, hoch: b.scrollHeight - b.clientHeight, zeilen: Math.round(b.clientHeight / 22), darunter: z.querySelector('.btn').getBoundingClientRect().top >= z.querySelector('.lbl').getBoundingClientRect().bottom, quer: document.documentElement.scrollWidth - innerWidth }
      })
      if (m.noetig > m.frei || m.hoch > 1 || m.zeilen > 2 || !m.darunter || m.quer > 0) schlecht.push(`${width}: ${JSON.stringify(m)}`)
    }
    await page.setViewportSize({ width: 390, height: 844 })
    return [schlecht.length === 0 && (await text()).includes('gewünscht am'), schlecht.join(' / ')]
  })

  await fall('E-05 Einstellungen: alle 23 Seiten genau einmal, jede mit eigenem Zeichen', async () => {
    await geh('einstellungen', 600)
    const z = await page.locator('#set-all .navrow').evaluateAll((l) => l.map((e) => [e.dataset.go, e.querySelector('svg').innerHTML]))
    const seiten = new Set(z.map((x) => x[0])).size
    const zeichen = new Set(z.map((x) => x[1])).size
    return [z.length === 23 && seiten === 23 && zeichen === 23, `${z.length} Zeilen, ${seiten} Seiten, ${zeichen} Zeichen`]
  })

  await fall('E-06 Umgezogene Einstellungen stehen auf der neuen Seite und speichern', async () => {
    const st = async () => (await api('/api/settings')).b.display
    await geh('lautstaerke')
    const alt = await page.locator('#vol-back').count()
    await geh('display')
    await page.click('#vol-back [data-v="stop"]')
    await warte(600)
    const zurueck = (await st()).player_back
    await page.click('#vol-back [data-v="minimize"]')
    await geh('bluetooth')
    await page.locator('label.switch:has(#out-pick)').click()
    await warte(600)
    const waehlen = (await st()).output_picker
    await page.locator('label.switch:has(#out-pick)').click()
    await geh('backup')
    const zu = await page.locator('#mb-btns').isVisible()
    await page.click('details:has(#mb-btns) summary')
    const auf = await page.locator('#mb-btns').isVisible()
    return [alt === 0 && zurueck === 'stop' && waehlen === false && !zu && auf, JSON.stringify({ alt, zurueck, waehlen, zu, auf })]
  })

  await fall('E-07 Suche in den Einstellungen: Alltagswörter führen zur passenden Seite', async () => {
    const wort = {
      leiser: 'lautstaerke', laut: 'lautstaerke', ton: 'lautstaerke', schlafen: 'spielzeit', 'gute nacht': 'spielzeit', zeit: 'spielzeit', sperren: 'spielzeit', internet: 'wlan', dunkel: 'display', hell: 'display',
      'geht nicht': 'zustand', hilfe: 'handbuch', 'neues lied': 'bibliothek', löschen: 'bibliothek', sprache: 'sprachausgabe', sicherung: 'backup', akku: 'bluetooth', kopfhörer: 'bluetooth', code: 'passwort', name: 'ueber',
      vorrat: 'freigaben', konflikte: 'spotify', theme: 'aussehen', taster: 'autoaus',
    }
    await geh('einstellungen', 600)
    const fehlt = []
    for (const [w, seite] of Object.entries(wort)) {
      await page.fill('#set-q', w)
      if (!(await page.locator(`#set-hits [data-hit="${seite}"]`).count())) fehlt.push(`${w} → ${seite}`)
    }
    return [fehlt.length === 0, fehlt.join(', ')]
  })

  await fall('E-08 Spielzeit: Reihenfolge, aus = ein Satz, Tage in Stunden, Seltenes unter „Mehr“', async () => {
    const setze = (an) => api('/api/playtime', { method: 'PUT', body: { limit: { enabled: an, minutes: [120, 90, 0, 45, 60, 60, 60] }, quiet: { enabled: an } } })
    await setze(false)
    await geh('spielzeit', 1200)
    const aus = await text()
    const titel = await page.locator('#content h2').allInnerTexts()
    await setze(true)
    await geh('start', 300)
    await geh('spielzeit', 1200)
    const tage = await page.locator('.day .val').allInnerTexts()
    const zu = await page.locator('#reset-hour').isVisible()
    await page.click('[data-fold="limit"] summary')
    await page.selectOption('#reset-hour', '4')
    await warte(700)
    const stunde = (await api('/api/playtime')).b.rules.limit.reset_hour
    await setze(false)
    const gut = titel.join('|') === 'Heute|Sofort-Aktionen|Tageslimit|Ruhezeiten|Schlaftimer in min' && aus.includes('Aus. Dein Kind kann so lange hören, wie es will.') && !aus.includes('Neuer Tag beginnt') && tage.slice(0, 4).join('|') === '2 h|1:30 h|aus|45 min' && !zu && stunde === 4
    return [gut, JSON.stringify({ titel, tage, zu, stunde })]
  })

  await fall('E-09 Bibliothek: Sortieren und „Mehr“ stehen oben, ohne Scrollen, auch auf schmalen Handys; die Liste beginnt oben', async () => {
    const lagen = []
    for (const breite of [320, 360, 390]) {
      await page.setViewportSize({ width: breite, height: 700 })
      await geh('start', 300)
      await geh('bibliothek', 1200)
      lagen.push(
        await page.evaluate(() => {
          const y = (s) => document.querySelector(s)?.getBoundingClientRect()
          const passt = (s) => {
            const e = document.querySelector(s)
            return !!e && e.scrollWidth <= e.clientWidth && y(s).right <= innerWidth && y(s).height <= 50 && y(s).height >= 44
          }
          return { breite: innerWidth, liste: Math.round(y('#lib-list').top), gleich: y('#add').top === y('#folder-new').top, wunsch: !document.querySelector('#lib-wish').hidden, oben: y('#lib-sort')?.bottom < y('#lib-list').top && y('#lib-sort')?.top === y('#lib-manage')?.top, passt: passt('#lib-sort') && passt('#lib-manage'), quer: document.documentElement.scrollWidth > innerWidth }
        }),
      )
    }
    const zeile = await page.locator('#lib-list [data-group]', { hasText: 'Ivo' }).innerText()
    await page.setViewportSize({ width: 390, height: 844 })
    return [lagen.every((m) => m.liste < 500 && m.gleich && m.wunsch && m.oben && m.passt && !m.quer) && zeile.split('Ivo').length === 2, JSON.stringify({ lagen, zeile })]
  })

  await fall('E-09 Bibliothek auf schmalen Handys: kein Name bricht mitten im Wort, „Neuer Ordner“ steht in einer Zeile', async () => {
    const lagen = []
    for (const breite of [320, 340, 360, 390]) {
      await page.setViewportSize({ width: breite, height: 700 })
      await geh('start', 300)
      await geh('bibliothek', 1000)
      lagen.push(
        await page.evaluate(() => {
          // (steht ein Wort in zwei Zeilen, hat es zwei Kästen auf verschiedener Höhe)
          const zeilen = (knoten, von, bis) => {
            const r = document.createRange()
            r.setStart(knoten, von)
            r.setEnd(knoten, bis)
            return new Set([...r.getClientRects()].map((k) => Math.round(k.top))).size
          }
          const zerteilt = []
          for (const e of document.querySelectorAll('#lib-list .lbl b, #lib-list .lbl small'))
            for (const k of e.childNodes)
              if (k.nodeType === 3) for (const w of k.data.matchAll(/[\p{L}\p{N}]+/gu)) if (w[0].length <= 14 && zeilen(k, w.index, w.index + w[0].length) > 1) zerteilt.push(w[0])
          const raus = [...document.querySelectorAll('#lib-list .lib-row > *')].filter((e) => e.getBoundingClientRect().right > innerWidth - 16).length
          const ordner = [...document.querySelector('#folder-new').childNodes].find((k) => k.nodeType === 3)
          return { breite: innerWidth, zerteilt, raus, ordner: zeilen(ordner, 0, ordner.length), schilder: document.querySelectorAll('#lib-list .chip').length === document.querySelectorAll('#lib-list .lib-row').length }
        }),
      )
    }
    await page.setViewportSize({ width: 390, height: 844 })
    return [lagen.every((m) => !m.zerteilt.length && !m.raus && m.ordner === 1 && m.schilder), JSON.stringify(lagen)]
  })

  await fall('E-09 Bibliothek: jeder Weg führt auf seine Seite und mit „Zurück“ wieder in die Bibliothek', async () => {
    const wo = () => page.evaluate(() => location.hash.replace('#/', ''))
    await geh('bibliothek', 1000)
    const falsch = []
    const pruefe = async (id) => {
      await page.waitForFunction((s) => location.hash === `#/${s}`, id, { timeout: 3000 }).catch(() => falsch.push(`${id}: nicht erreicht`))
      await page.click('#back')
      await page.locator('#lib-manage').waitFor({ timeout: 5000 })
      if ((await wo()) !== 'bibliothek') falsch.push(`${id}: zurück auf ${await wo()}`)
    }
    await page.click('#lib-sort', { timeout: 3000 })
    await pruefe('reihenfolge')
    await page.click('#lib-manage')
    const ziele = await page.locator('#sheet [data-go]').evaluateAll((l) => l.map((b) => b.dataset.go))
    await schliessen()
    for (const id of ziele) {
      await page.click('#lib-manage')
      await page.click(`#sheet [data-go="${id}"]`)
      await pruefe(id)
    }
    return [ziele.join() === 'wuensche,freigaben,verwaltet,spotify' && !falsch.length, JSON.stringify({ ziele, falsch })]
  })

  await fall('E-09 „Startseite sortieren“ steht auch unter Einstellungen › Startseite & Player, mit Einfacher Ansicht genauso', async () => {
    await geh('einstellungen', 600)
    const hinweis = await page.locator('[data-go="ansicht"] small').innerText()
    const da = []
    for (const an of [true, false]) {
      await api('/api/settings', { method: 'PUT', body: { display: { simple_view: an } } })
      await geh('start', 300)
      await geh('ansicht', 900)
      da.push(await page.locator('#content [data-go="reihenfolge"]').count())
    }
    await page.click('#content [data-go="reihenfolge"]', { timeout: 3000 })
    await warte(700)
    const dort = await page.evaluate(() => location.hash)
    await page.click('#back')
    await warte(700)
    const zurueck = await page.evaluate(() => location.hash)
    return [da.join() === '1,1' && /sortieren/i.test(hinweis) && dort === '#/reihenfolge' && zurueck === '#/ansicht', JSON.stringify({ hinweis, da, dort, zurueck })]
  })

  await fall('E-10 Alte Namen stehen auf keiner Seite mehr', async () => {
    const alt = /Verwaltete Inhalte|Reiter am Display|Vorrat|Konflikte|Abgleich|abgleichen|Vom Sync|Zeitfenster|Taster|Ein-\/Ausschalter|\bThemes?\b|\bNetze?\b|Ordner oder Künstler|Letzter Tag|Eltern-Seite/
    const treffer = []
    for (const id of ['start', 'spielzeit', 'bibliothek', 'einstellungen', 'verwaltet', 'freigaben', 'wuensche', 'inhalte', 'spotify', 'suche', 'ansicht', 'aussehen', 'autoaus', 'wlan', 'ueber', 'updates', 'zustand', 'backup']) {
      await geh(id, 700)
      const m = alt.exec(await page.locator('#content').evaluate((e) => e.textContent))
      if (m) treffer.push(`${id}: ${m[0]}`)
    }
    return [treffer.length === 0, treffer.join(', ')]
  })

  await fall('E-11 „Ruhe sofort“ sagt, dass die Musik erst nach etwa 20 Sekunden stoppt', async () => {
    const medien = (await api('/api/media')).b.items
    await api('/api/control', { method: 'POST', body: { action: 'play', id: medien.find((i) => i.source.kind === 'radio').id } })
    await geh('spielzeit', 300)
    await geh('start', 2500)
    await page.click('#q-quiet')
    await page.locator('#sheet [data-ruhe]').first().waitFor({ timeout: 5000 })
    const frage = await text('#sheet')
    await page.click('#sheet [data-ruhe="1"]')
    await page.locator('.now-label', { hasText: /wird leiser/i }).waitFor({ timeout: 6000 }).catch(() => {})
    const lage = await text()
    await api('/api/playtime/action', { method: 'POST', body: { action: 'clear' } })
    return [frage.includes('stoppt nach etwa 20 Sekunden') && /wird leiser/i.test(lage) && /noch (59|60) min/.test(lage), `${frage} / ${lage.slice(0, 200)}`]
  })

  await fall('E-11 WLAN: Empfang in Worten, „Passwort ändern“ und „Löschen“ ausgeschrieben', async () => {
    await geh('wlan', 1500)
    const t = await text()
    return [/Empfang (gut|mittel|schwach)/.test(t) && !/Signal \d/.test(t) && t.includes('Passwort ändern') && t.includes('Löschen') && t.includes('müssen im selben WLAN sein'), t.slice(0, 300)]
  })

  await fall('E-12 Suche & Wünsche: je Schalter höchstens zwei Zeilen; Einzelheiten im Handbuch', async () => {
    await geh('suche', 900)
    const lang = await page.locator('.row small').evaluateAll((l) => l.filter((e) => e.getClientRects().length && e.getBoundingClientRect().height > 2.3 * parseFloat(getComputedStyle(e).lineHeight)).map((e) => e.textContent))
    const fett = await page.locator('small b', { hasText: 'ohne deine Freigabe' }).count()
    await geh('handbuch', 500)
    await page.click('[data-kap="suche"]')
    const buch = await text()
    await geh('inhalte', 900)
    const ideen = await text()
    return [lang.length === 0 && fett === 2 && buch.includes('radio-browser.info') && buch.includes('Ganz löschen') && ideen.includes('Radio suchen') && ideen.split('Treffer antippen').length === 2, JSON.stringify({ lang, fett })]
  })

  await fall('E-13 Hinzufügen und Bearbeiten: gleiche Reihenfolge, Hauptknopf immer zu sehen', async () => {
    const lage = () =>
      page.evaluate(() => {
        const s = document.querySelector('#sheet')
        const k = s.querySelector('.sheet-foot .btn.primary').getBoundingClientRect()
        const felder = [...s.querySelectorAll('.field > label, details.more > summary')].filter((e) => e.checkVisibility()).map((e) => e.firstChild.textContent.trim())
        return { felder: felder.join('|'), knopf: k.bottom <= innerHeight && k.top >= 0, adresse: s.querySelector('#f-cover').checkVisibility() }
      })
    await geh('bibliothek', 900)
    await page.locator('#lib-list [data-group]', { hasText: 'Ivo' }).first().click()
    await warte(300)
    const alt = await lage()
    const allein = await page.locator('#i-del').evaluate((b) => b.parentElement.querySelectorAll('button').length)
    await schliessen()
    await geh('podsuche', 1500)
    await page.locator('#d-results [data-i]').first().click()
    await warte(300)
    const neu = await lage()
    const soll = 'Name|Rubrik|Ordner|Cover|Mehr Einstellungen'
    return [alt.felder === soll && neu.felder === soll && alt.knopf && neu.knopf && !alt.adresse && !neu.adresse && allein === 1, JSON.stringify({ alt, neu, allein })]
  })

  await fall('Einfache Ansicht: fragt immer nach, Abbrechen ändert nichts, was nicht wirkt ist weg und kommt zurück', async () => {
    const st = async () => (await api('/api/settings')).b
    const setze = (body) => api('/api/settings', { method: 'PUT', body })
    const schalter = () => page.locator('label.switch:has(#vw-simple)').click()
    const da = async (...wo) => (await Promise.all(wo.map((w) => page.locator(w).count()))).map((n) => (n ? 1 : 0)).join('')
    // Aufbau einer Seite mit allen Ständen
    const bild = () => page.evaluate(() => {
      const el = document.querySelector('#content')
      return el.innerHTML + [...el.querySelectorAll('input, select')].map((e) => `${e.checked}|${e.value}|${e.disabled}`).join()
    })
    const seite = async (id) => {
      await geh('start', 300)
      await geh(id, 900)
      return bild()
    }
    const anfang = await st()
    const falsch = []
    const soll = (was, ok) => ok || falsch.push(was)
    try {
      for (const suche of [false, true]) {
        const name = suche ? 'mit Suche' : 'ohne Suche'
        const alle = { display: suche, wishes: suche, playlists: suche, sort_start: suche, playlist_sort: suche }
        await setze({ search: alle, display: { simple_view: false, stage: !suche, scrollbar: suche ? 'full' : 'standard' } })
        const vorher = JSON.stringify(await st())
        const aus = { suche: await seite('suche'), ansicht: await seite('ansicht') }
        soll(`${name}: aus, alles da`, (await da('#vw-stage', '#vw-bar')) === '11' && !(await text()).includes('solange ausgeblendet'))
        // die Frage kommt immer; Abbrechen ändert nichts
        await schalter()
        await warte(300)
        const frage = await text('#sheet')
        soll(`${name}: Frage „${frage}“`, ['Einfache Ansicht einschalten?', 'Auf der Box: große Bilder und Knöpfe, kaum Text. Suchen und Sortieren sind ausgeblendet.', 'In der Eltern-App: Einstellungen, die dann nicht wirken, sind ausgeblendet.', 'Alles bleibt gespeichert und kommt beim Ausschalten zurück.'].every((t) => frage.includes(t)))
        await page.click('#c-no')
        await warte(300)
        soll(`${name}: Abbrechen`, JSON.stringify(await st()) === vorher && !(await page.locator('#vw-simple').isChecked()))
        await schalter()
        await page.click('#c-yes')
        await warte(900)
        const an = await st()
        soll(`${name}: eingeschaltet, sonst nichts geändert`, an.display.simple_view && JSON.stringify({ ...an, display: { ...an.display, simple_view: false } }) === vorher)
        const t = await text()
        soll(`${name}: Startseite & Player`, (await da('#vw-stage', '#vw-bar', '#vw-band', '#vw-panel', '#vw-ohne')) === '00111' && t.includes('Cover im Bogen und Scrollleiste sind solange ausgeblendet.') && !t.includes('Gilt wieder'))
        await seite('suche')
        const s = await text()
        // „Nur in der Suche“ wirkt in der Bibliothek der Eltern-App: bleibt und lässt sich bedienen
        const schalterDa = await page.locator('[data-s]').evaluateAll((l) => l.map((e) => `${e.dataset.s}:${e.disabled}`).join())
        soll(`${name}: Suche & Wünsche ${schalterDa}`, s.includes('Dein Kind sieht gerade keine Suche.') && schalterDa === 'pool:false' && (await da('[data-go="wuensche"]', '[data-go="freigaben"]')) === '11')
        await page.locator('#content .btn', { hasText: 'Einfache Ansicht' }).click()
        await warte(900)
        soll(`${name}: Knopf führt hin`, page.url().endsWith('#/ansicht'))
        // Ausschalten: ohne Frage, beide Seiten wie zuvor
        await schalter()
        await warte(900)
        soll(`${name}: aus ohne Frage`, !(await page.locator('#c-yes').count()) && JSON.stringify(await st()) === vorher)
        soll(`${name}: Seite Suche wie vorher`, (await seite('suche')) === aus.suche)
        soll(`${name}: Seite Ansicht wie vorher`, (await seite('ansicht')) === aus.ansicht)
      }
      return [!falsch.length, falsch.join(' / ')]
    } finally {
      await schliessen()
      await setze({ search: anfang.search, display: { simple_view: false, stage: anfang.display.stage, scrollbar: anfang.display.scrollbar } })
    }
  })

  await fall('Einfache Ansicht: Wünsche lassen sich weiter freigeben, Suchwörter führen hin, auf jeder Breite passt alles', async () => {
    const setze = (body) => api('/api/settings', { method: 'PUT', body })
    const anfang = (await api('/api/settings')).b
    const schlecht = []
    try {
      await setze({ search: { display: true, wishes: true }, display: { simple_view: true } })
      await geh('wuensche', 900)
      if (!(await page.locator('.hit .btn').first().isEnabled())) schlecht.push('Wunsch gesperrt')
      await geh('einstellungen', 600)
      for (const wort of ['lesen', 'Kleinkind', 'Kindergarten', 'Vorschule', 'klein', 'einfach', 'große Knöpfe']) {
        await page.fill('#set-q', wort)
        if (!(await page.locator('#set-hits [data-hit="ansicht"]').count())) schlecht.push(`Suchwort ${wort}`)
      }
      for (const width of [320, 390, 430, 1280]) {
        await page.setViewportSize({ width, height: 844 })
        for (const id of ['ansicht', 'suche', 'frage']) {
          await geh('start', 300)
          if (id === 'frage') {
            // (die Rückfrage gibt es nur beim Einschalten)
            await setze({ display: { simple_view: false } })
            await geh('ansicht', 800)
            await page.locator('label.switch:has(#vw-simple)').click()
            await warte(300)
            const passt = await page.locator('#c-no').evaluate((e) => e.getBoundingClientRect().bottom <= innerHeight)
            if (!passt) schlecht.push(`Rückfrage ${width}`)
          } else await geh(id, 800)
          const m = await page.evaluate(() => ({ quer: document.documentElement.scrollWidth - innerWidth, ab: [...document.querySelectorAll('#content .btn, #content .seg button, #content .lbl b')].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline').map((e) => e.textContent) }))
          if (m.quer > 0 || m.ab.length) schlecht.push(`${id} ${width}: ${JSON.stringify(m)}`)
        }
        await schliessen()
        await setze({ display: { simple_view: true } })
      }
    } finally {
      await page.setViewportSize({ width: 390, height: 844 })
      await setze({ search: anfang.search, display: { simple_view: false } })
    }
    return [schlecht.length === 0, schlecht.join(' / ')]
  })

  await fall('N-03, N-04 Wünsche und Suche: ein Hinweis mit Knopf, der dorthin führt', async () => {
    const alt = (await api('/api/suche')).b
    const antwort = (aendern) => page.route('**/api/suche', (r) => r.fulfill({ json: { ...alt, ...aendern } }))
    try {
      await antwort({ settings: { ...alt.settings, display: true, wishes: false } })
      await geh('wuensche', 900)
      const w = await text()
      await page.locator('#content .btn', { hasText: 'Einstellen' }).click()
      await warte(700)
      const ziel1 = page.url().endsWith('#/suche')
      await page.unroute('**/api/suche')
      // ohne Zugang zur Spotify-Suche nur der erste Hinweis, mit Zugang nur der zweite
      const an = { ...alt.settings, display: true, wishes: true, tracks: true }
      await antwort({ settings: an, keys: false, missing: true, konto: true })
      await geh('start', 300)
      await geh('suche', 900)
      const ohne = await page.locator('#content .note').allInnerTexts()
      await page.locator('#content .btn', { hasText: 'Spotify-Suche einrichten' }).click()
      await warte(700)
      const ziel2 = page.url().endsWith('#/spotify')
      await page.unroute('**/api/suche')
      await antwort({ settings: an, keys: true, missing: true, konto: true })
      await geh('suche', 900)
      const mit = await page.locator('#content .note').allInnerTexts()
      return [w.includes('Dein Kind kann sich gerade nichts Neues wünschen.') && w.includes('Freigegebenes kommt auf die Startseite der Box.') && ziel1 && ohne.length === 1 && ohne[0].includes('zuerst die Spotify-Suche') && ziel2 && mit.length === 1 && mit[0].includes('einmal neu verbinden'), JSON.stringify({ ziel1, ziel2, ohne, mit, w: w.slice(0, 200) })]
    } finally {
      await page.unroute('**/api/suche')
    }
  })

  await fall('N-05 „Mehr Einstellungen“ geht sichtbar auf', async () => {
    const lage = () =>
      page.evaluate(() => {
        const s = document.querySelector('#sheet')
        const f = s.querySelector('details.more .field').getBoundingClientRect()
        return f.top >= s.getBoundingClientRect().top && f.bottom <= s.querySelector('.sheet-foot').getBoundingClientRect().top
      })
    const mass = []
    await geh('bibliothek', 900)
    await page.locator('#lib-list [data-group]', { hasText: 'Ivo' }).first().click()
    await warte(300)
    await page.locator('#sheet details.more > summary').click()
    await warte(900)
    mass.push(await lage())
    await schliessen()
    await geh('podsuche', 1500)
    await page.locator('#d-results [data-i]').first().click()
    await warte(300)
    await page.locator('#sheet details.more > summary').click()
    await warte(900)
    mass.push(await lage())
    return [mass.every(Boolean), mass.join()]
  })

  await fall('N-06 Helligkeit & Bedienung: „Abends dunkler“ öffnet seine Felder, Haltezeiten unter „Mehr“', async () => {
    const vorher = (await api('/api/settings')).b.display.night_dim
    await api('/api/settings', { method: 'PUT', body: { display: { night_dim: false } } })
    await geh('start', 300)
    await geh('display', 900)
    const zu = !(await page.locator('#night-from').isVisible()) && !(await page.locator('[data-key="listHold"]').isVisible())
    // (warten, bis es so ist, statt eine feste Zeit: Unter Last speichert die Box später)
    const bis = async (soll) => {
      for (let i = 0; i < 100; i++) {
        if ((await page.locator('#night-from').isVisible()) === soll && (await api('/api/settings')).b.display.night_dim === soll) return
        await warte(100)
      }
    }
    await page.locator('[data-card="night"] .switch').click()
    await bis(true)
    const offen = await page.locator('#night-from').isVisible()
    const an = (await api('/api/settings')).b.display.night_dim
    await page.locator('[data-card="night"] .switch').click()
    await bis(false)
    const wieder = !(await page.locator('#night-from').isVisible())
    await page.click('[data-fold="haltezeit"] summary')
    const halten = (await page.locator('[data-key="listHold"]').isVisible()) && (await page.locator('[data-key="setHold"]').isVisible())
    const titel = await page.locator('#content h2').allInnerTexts()
    await api('/api/settings', { method: 'PUT', body: { display: { night_dim: vorher } } })
    return [zu && offen && an && wieder && halten && titel.includes('Weiterhören') && !titel.some((t) => t.includes('Haltezeiten')), JSON.stringify({ zu, offen, an, wieder, halten, titel })]
  })

  await fall('N-07 Schlaftimer: fünf Knöpfe in einer Reihe, bei 320 px höchstens zwei', async () => {
    const reihen = {}
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 })
      await geh('spielzeit', 300)
      await geh('start', 900)
      const k = await page.locator('.sleep-row [data-sleep]').evaluateAll((l) => l.map((b) => ({ t: b.textContent, y: Math.round(b.getBoundingClientRect().top), h: b.getBoundingClientRect().height })))
      reihen[width] = [k.map((b) => b.t).join(' '), new Set(k.map((b) => b.y)).size, k.every((b) => b.h >= 44)]
    }
    await page.setViewportSize({ width: 390, height: 844 })
    return [reihen[390].join() === '15 30 45 60 90,1,true' && reihen[320][1] <= 2 && reihen[320][2], JSON.stringify(reihen)]
  })

  await fall('N-08 Wörter: Kopfhörer entfernen, Durchsage „Jetzt sagen“, Akku ohne Umbruch', async () => {
    await page.route('**/api/bt', (r) => r.fulfill({ json: { powered: true, paired: [{ name: 'Erfundener Kopfhörer', mac: '00:11:22:33:44:55', connected: true, battery: 80 }] } }))
    await geh('bluetooth', 900)
    const weg = await page.locator('[data-bt="remove"]').innerText().catch(() => '')
    await page.unroute('**/api/bt')
    await geh('sprachausgabe', 1200)
    const sagen = await page.locator('[data-say]').allInnerTexts()
    const s = (await api('/api/status')).b
    await page.route('**/api/status', (r) => r.fulfill({ json: { ...s, headphones: 'Erfundener Kopfhörer', headphones_battery: 80 } }))
    await geh('start', 2500)
    const akku = await page.locator('#tile-phones .tile-val small').evaluate((e) => [e.textContent, getComputedStyle(e).whiteSpace]).catch(() => [])
    await page.unroute('**/api/status')
    return [weg === 'Entfernen' && sagen.length > 0 && sagen.every((t) => t === 'Jetzt sagen') && akku.join() === '80\u00a0%,nowrap', JSON.stringify({ weg, sagen, akku })]
  })

  await fall('E-14 Updates: oben die Antwort, Kanäle und Prüfsummen zugeklappt', async () => {
    const info = (neu) => ({ installed: 'aaaaaaa', installed_date: '2026-12-20T10:00:00Z', installed_from: { kanal: 'dev', name: 'Entwicklung' }, channel: 'dev', only_stable: false, latest: 'bbbbbbb', latest_name: '', published: '2026-12-24T10:00:00Z', available: neu, testmodus: false, reachable: true, broken: false, broken_version: '', channels: [{ kanal: 'dev', version: neu ? 'bbbbbbb' : 'aaaaaaa', name: '', datum: neu ? '2026-12-24T10:00:00Z' : '2026-12-20T10:00:00Z' }], result: '', result_time: 0 })
    let neu = true
    await page.route('**/api/update**', (r) => r.fulfill({ json: info(neu) }))
    try {
      await geh('updates', 900)
      const a = await text('#upd-box')
      const knoepfe = await page.locator('#upd-box button:visible').count()
      neu = false
      await geh('start', 300)
      await geh('updates', 900)
      const b = await text('#upd-box')
      await page.click('[data-fold="versionen"] summary')
      const c = await text('#upd-box')
      return [a.includes('Neue Version vom 24.12.2026') && a.includes('Bitte nicht ausschalten') && !a.includes('bbbbbbb') && knoepfe === 1 && b.includes('Deine Box ist aktuell.') && c.includes('Fester Entwicklungsstand') && !c.includes('Entwicklung Entwicklung'), `${a} / ${b} / ${c}`]
    } finally {
      await page.unroute('**/api/update**')
    }
  })

  await fall('E-15 Fehlerberichte: „Ja“ und „Nein“ gleich gestaltet', async () => {
    await api('/api/settings', { method: 'PUT', body: { diagnose_gefragt: false } })
    await geh('zustand', 900)
    const k = await page.locator('[data-diag]').evaluateAll((l) => l.map((e) => [e.textContent, e.className, getComputedStyle(e).backgroundColor, Math.round(e.getBoundingClientRect().width)]))
    const t = await text()
    return [k.length === 2 && k[0][0] === 'Ja' && k[1][0] === 'Nein' && k[0].slice(1).join() === k[1].slice(1).join() && t.includes('Darf die Box anonyme Fehlerberichte senden? Ohne Namen, ohne Gehörtes.'), JSON.stringify(k)]
  })

  await fall('E-16 Player-Zeichen heißen für Vorleseprogramme richtig', async () => {
    const medien = (await api('/api/media')).b.items
    await api('/api/control', { method: 'POST', body: { action: 'play', id: medien.find((i) => i.source.kind === 'radio').id } })
    await geh('spielzeit', 300)
    await geh('start', 2500)
    const n = await page.locator('.now-ctrl [data-ctl]').evaluateAll((l) => l.map((e) => e.getAttribute('aria-label')))
    return [n[0] === 'Voriger Titel' && n[2] === 'Nächster Titel' && n[3] === 'Stopp', n.join('|')]
  })

  await fall('E-17 Anmeldung: erst die drei Schritte, dann das Feld', async () => {
    const c2 = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'de-DE' })
    const p2 = await c2.newPage()
    await p2.goto(`${BASE}/`)
    await p2.waitForSelector('#code')
    const m = await p2.evaluate(() => ({ schritte: document.querySelectorAll('#code-form li').length, davor: document.querySelector('#code-form ol').getBoundingClientRect().bottom <= document.querySelector('#code').getBoundingClientRect().top, knopf: document.querySelector('#code-form button').textContent }))
    await c2.close()
    return [m.schritte === 3 && m.davor && m.knopf === 'Mit Code anmelden', JSON.stringify(m)]
  })

  await fall('E-18 PC: zwei Spalten; hell: Hauptknopf mit Kontrast ab 4,5 : 1', async () => {
    await page.setViewportSize({ width: 1400, height: 900 })
    const spalten = {}
    for (const id of ['start', 'einstellungen']) {
      await geh(id, 900)
      spalten[id] = await page.locator('.stack.two > *').evaluateAll((l) => new Set(l.map((e) => Math.round(e.getBoundingClientRect().left))).size)
    }
    await geh('backup', 900)
    const kontrast = await page.evaluate(() => {
      const vorher = document.documentElement.dataset.theme
      document.documentElement.dataset.theme = 'light'
      const s = getComputedStyle(document.querySelector('.btn.primary'))
      const hell = (c) => c.match(/[\d.]+/g).slice(0, 3).map((x) => x / 255).map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)).reduce((a, x, i) => a + x * [0.2126, 0.7152, 0.0722][i], 0)
      const [a, b] = [hell(s.color), hell(s.backgroundColor)].sort((x, y) => y - x)
      document.documentElement.dataset.theme = vorher
      return (a + 0.05) / (b + 0.05)
    })
    await page.setViewportSize({ width: 390, height: 844 })
    return [spalten.start === 2 && spalten.einstellungen === 2 && kontrast >= 4.5, JSON.stringify({ spalten, kontrast })]
  })

  await fall('E-01 bis E-18 Bei 320, 390 und 430 px ist kein Knopf abgeschnitten und nichts läuft über den Rand', async () => {
    const schlecht = []
    await api('/api/playtime', { method: 'PUT', body: { limit: { enabled: true, minutes: [630, 90, 0, 45, 60, 60, 60] }, quiet: { enabled: true } } })
    for (const width of [320, 390, 430]) {
      await page.setViewportSize({ width, height: 844 })
      for (const id of ['start', 'spielzeit', 'bibliothek', 'einstellungen', 'wlan', 'suche', 'inhalte', 'updates', 'zustand', 'bluetooth', 'backup', 'ueber']) {
        await geh(id, 700)
        const m = await page.evaluate(() => {
          const aus = document.scrollingElement.scrollWidth - innerWidth
          const eng = [...document.querySelectorAll('#content button, #content a.btn, #content h2')].filter((e) => e.getClientRects().length && !e.closest('.pills') && (e.scrollWidth > e.clientWidth + 1 || e.getBoundingClientRect().right > innerWidth + 1)).map((e) => e.textContent.trim().slice(0, 30))
          return { aus, eng }
        })
        if (m.aus > 0 || m.eng.length) schlecht.push(`${id}@${width}: ${m.aus} ${m.eng.join(',')}`)
      }
    }
    // die Titel aller Seiten, auch am kleinsten Handy
    for (const width of [320, 375, 390, 430]) {
      await page.setViewportSize({ width, height: 844 })
      for (const id of ['spielzeit', 'bibliothek', 'einstellungen', 'lautstaerke', 'bluetooth', 'suche', 'sprachausgabe', 'texte', 'display', 'aussehen', 'ansicht', 'startbilder', 'wlan', 'spotify', 'ueber', 'autoaus', 'neustart', 'updates', 'backup', 'passwort', 'handbuch', 'zustand', 'rechtliches', 'https', 'homeassistant', 'inhalte', 'freigaben', 'verwaltet', 'wuensche', 'verlauf']) {
        await geh(id, 250)
        const zu = await page.locator('#topbar .title').evaluate((e) => (e.scrollHeight > e.clientHeight + 2 ? e.textContent : ''))
        if (zu) schlecht.push(`Titel „${zu}“@${width}`)
      }
    }
    await page.setViewportSize({ width: 390, height: 844 })
    await api('/api/playtime', { method: 'PUT', body: { limit: { enabled: false }, quiet: { enabled: false } } })
    return [schlecht.length === 0, schlecht.join(' / ')]
  })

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
    await page.click('[data-satz="text_hint"]')
    await warte(800)
    const st = (await api('/api/settings')).b.speech
    return [da === 1 && ab === 'Das geht gerade nicht. Hol bitte Mama oder Papa.' && st.text_hint === 'Ruf bitte Oma.' && st.hint === true, `Schalter ${da}, ab Werk „${ab}“, gespeichert „${st.text_hint}“`]
  })

  await fall('U-13 Schalter erklärt: gilt für die Folgenliste, „Weiterhören“ immer an der Stelle', async () => {
    await geh('display', 1500)
    const t = await text()
    return [t.includes('Unter „Weiterhören“ am Display geht es immer an der gemerkten Stelle weiter.'), 'Hinweis fehlt']
  })

  await fall('U-11 Spielzeit: erst die Dauer, dann sagt jeder Knopf, was er tut', async () => {
    const setze = (an) => api('/api/playtime', { method: 'PUT', body: { limit: { enabled: an, minutes: [120, 120, 120, 120, 120, 120, 120] } } })
    const knoepfe = async () => (await page.locator('.wirkung button').allInnerTexts()).map((t) => t.replace(/\s+/g, ' ').trim()).join('|')
    await setze(false)
    await geh('start', 300)
    await geh('spielzeit', 1200)
    await api('/api/playtime/action', { method: 'POST', body: { action: 'clear' } })
    const ohne = await knoepfe()
    await setze(true)
    await geh('start', 300)
    await geh('spielzeit', 1200)
    const mit = await knoepfe()
    const saetze = await text('.wirkung')
    await page.click('#cap-seg [data-v="60"]')
    const sechzig = await knoepfe()
    await page.click('#cap-seg [data-v="0"]')
    await page.fill('#cap-min', '45')
    const eigene = await knoepfe()
    // (ein leeres Feld: nicht heimlich die Zahl davor nehmen)
    await page.fill('#cap-min', '')
    await page.click('#pt-allow')
    await warte(500)
    const leer = (await api('/api/playtime')).b.status.allow_until
    await page.fill('#cap-min', '45')
    await page.click('#pt-allow')
    await warte(900)
    const frei = ((await api('/api/playtime')).b.status.allow_until - Date.now() / 1000) / 60
    // … die Wahl bleibt
    await geh('start', 300)
    await geh('spielzeit', 1200)
    const spaeter = await knoepfe()
    await page.click('#cap-seg [data-v="30"]')
    await page.click('#pt-bonus')
    await warte(900)
    const limit = (await api('/api/playtime')).b.status.limit_minutes
    await api('/api/playtime/action', { method: 'POST', body: { action: 'clear' } })
    await setze(false)
    const gut =
      ohne === '30 min ohne Sperre|30 min Pause' && mit === '30 min länger hören|30 min ohne Sperre|30 min Pause' && sechzig.startsWith('60 min länger hören|60 min ohne Sperre') &&
      eigene === '45 min länger hören|45 min ohne Sperre|45 min Pause' && spaeter === eigene && leer === 0 && frei > 43 && frei <= 45.1 && limit === 150 &&
      ['Verlängert das Tageslimit für heute.', 'Spielt trotz Limit und Ruhezeit.', 'Die Box spielt so lange nichts.'].every((s) => saetze.includes(s))
    return [gut, JSON.stringify({ ohne, mit, sechzig, eigene, spaeter, leer, frei, limit })]
  })

  await fall('F-01 Tageslimit für mehrere Tage: die anderen Tage bleiben', async () => {
    const setze = (an) => api('/api/playtime', { method: 'PUT', body: { limit: { enabled: an, minutes: [10, 20, 30, 40, 50, 60, 70] } } })
    const tage = async () => (await api('/api/playtime')).b.rules.limit.minutes.join()
    await setze(true)
    await geh('start', 300)
    await geh('spielzeit', 1200)
    await page.click('#days-many')
    await page.fill('#days-min', '45')
    await page.click('#sheet [data-ok]')
    await warte(300)
    const ohneTag = [await page.locator('#sheet').isVisible(), await tage()]
    await page.click('#sheet [data-tage="0"]')
    await page.click('#sheet [data-tag="2"]')
    await page.click('#sheet [data-ok]')
    await warte(900)
    const woche = await tage()
    await page.click('#days-many')
    await page.click('#sheet [data-tage="1"]')
    await page.click('#sheet [data-ok]')
    await warte(300)
    const leer = [await page.locator('#sheet').isVisible(), await tage()]
    await page.fill('#days-min', '0')
    await page.click('#sheet [data-ok]')
    await warte(900)
    const ende = await tage()
    await page.click('#days-many')
    await page.click('#sheet [data-tage="2"]')
    const alle = await page.locator('#sheet [data-tag][aria-pressed="true"]').count()
    await schliessen()
    await setze(false)
    const gut = ohneTag[0] && ohneTag[1] === '10,20,30,40,50,60,70' && woche === '45,45,30,45,45,60,70' && leer[0] && leer[1] === woche && ende === '45,45,30,45,45,0,0' && alle === 7
    return [gut, JSON.stringify({ ohneTag, woche, leer, ende, alle })]
  })

  await fall('F-02 „Ruhe sofort“ fragt nach der Dauer; „bis 7 Uhr“ nach der Uhr der Box', async () => {
    // (auf dem Prüfrechner von GitHub gilt die Uhr als nicht abgeglichen: Dann nennt die Box kein „bis 7 Uhr“, und der
    // Test rechnet es selbst aus)
    const { status, morgen: echt } = (await api('/api/playtime')).b
    if (!!echt !== status.clock_synced) return [false, `Uhr abgeglichen: ${status.clock_synced}, „bis 7 Uhr“: ${JSON.stringify(echt)}`]
    const ziel = new Date()
    const heute = ziel.getHours() < 7
    ziel.setDate(ziel.getDate() + (heute ? 0 : 1))
    ziel.setHours(7, 0, 0, 0)
    const morgen = echt || { minuten: Math.min(1440, Math.ceil((ziel - Date.now()) / 60000)), heute }
    const nenne = (m) =>
      page.route('**/api/playtime', async (r) => {
        const a = await r.fetch()
        return r.fulfill({ response: a, json: { ...(await a.json()), morgen: m } })
      })
    if (!echt) await nenne(morgen)
    await geh('spielzeit', 300)
    await geh('start', 1500)
    await page.click('#q-quiet')
    await page.locator('#sheet [data-ruhe]').first().waitFor({ timeout: 5000 })
    const namen = await page.locator('#sheet .wirkung button').allInnerTexts()
    await page.click('#sheet [data-close]')
    await warte(400)
    const nichts = (await api('/api/playtime')).b.status.block_until
    await page.click('#q-quiet')
    await page.click('#sheet [data-ruhe="2"]')
    await warte(900)
    const bis = new Date((await api('/api/playtime')).b.status.block_until * 1000)
    // (auf die Minute aufgerundet)
    const sieben = bis.getHours() === 7 && bis.getMinutes() <= 1
    await api('/api/playtime/action', { method: 'POST', body: { action: 'clear' } })
    await page.unroute('**/api/playtime')
    // nach Mitternacht ist es heute früh; stimmt die Uhr der Box nicht, fehlt der Knopf
    const anders = []
    for (const m of [{ minuten: 90, heute: true }, null]) {
      await nenne(m)
      await geh('spielzeit', 300)
      await geh('start', 1500)
      await page.click('#q-quiet')
      await page.locator('#sheet [data-ruhe]').first().waitFor({ timeout: 5000 })
      anders.push((await page.locator('#sheet [data-ruhe]').allInnerTexts()).join('|'))
      await schliessen()
      await page.unroute('**/api/playtime')
    }
    const wort = morgen.heute ? 'heute' : 'morgen'
    const gut = namen.join('|') === `30 Minuten|1 Stunde|Bis ${wort} früh (7 Uhr)|Abbrechen` && nichts === 0 && sieben && anders.join(' / ') === '30 Minuten|1 Stunde|Bis heute früh (7 Uhr) / 30 Minuten|1 Stunde'
    return [gut, JSON.stringify({ namen, nichts, bis: bis.toString(), morgen, anders })]
  })

  await fall('U-16 „Alle anderen abmelden“ fragt vorher', async () => {
    let rufe = 0
    await page.route('**/api/logout-others', (r) => (rufe++, r.continue()))
    await geh('passwort', 1200)
    await page.click('#others')
    const frage = await text('#sheet')
    await page.click('#c-no')
    await warte(300)
    const vorher = rufe
    await page.click('#others')
    await page.click('#c-yes')
    await warte(900)
    await page.unroute('**/api/logout-others')
    const da = (await api('/api/settings')).s
    return [frage.includes('Alle anderen Geräte abmelden?') && frage.includes('Sie müssen sich danach neu anmelden. Dieses Gerät bleibt angemeldet.') && vorher === 0 && rufe === 1 && da === 200, `${frage} / ${vorher} ${rufe} ${da}`]
  })

  await fall('U-17 Ansagen: Sätze gelten erst mit „Speichern“ und gehen beim Umschalten nicht verloren', async () => {
    await geh('sprachausgabe', 1500)
    const alt = (await api('/api/settings')).b.speech
    if (!alt.hint) await page.locator('#sp-hint').evaluate((e) => e.click())
    await page.fill('#text_hint', 'Ruf bitte Opa.')
    await page.locator('#sp-gong').evaluate((e) => e.click())
    await warte(700)
    await page.fill('#sp-tpl', 'Tisch decken!')
    await page.click('#sp-tpl-add')
    await warte(1500)
    const mitte = (await api('/api/settings')).b.speech
    const feld = await page.inputValue('#text_hint')
    await page.click('[data-satz="text_hint"]')
    await warte(700)
    const neu = (await api('/api/settings')).b.speech
    return [mitte.gong !== alt.gong && mitte.templates.includes('Tisch decken!') && mitte.text_hint === alt.text_hint && feld === 'Ruf bitte Opa.' && neu.text_hint === 'Ruf bitte Opa.', JSON.stringify({ mitte, feld, neu: neu.text_hint })]
  })

  await fall('U-24 Home Assistant: sagt, warum die Box dort „MuPiBox“ heißt', async () => {
    await page.route('**/api/ha', (r) => (r.request().method() === 'GET' ? r.fulfill({ json: { enabled: true, listening: true, fingerprint: 'ab'.repeat(32), clients: [] } }) : r.continue()))
    await geh('homeassistant', 1200)
    const t = await text()
    await page.unroute('**/api/ha')
    return [t.includes('In Home Assistant heißt sie „MuPiBox“, weil die ZePoBox dieselbe Integration nutzt.'), t.slice(0, 300)]
  })

  await fall('U-11, F-01, F-02 passen bei 320, 390, 430 und 1280 Punkten Breite', async () => {
    await api('/api/playtime', { method: 'PUT', body: { limit: { enabled: true, minutes: [60, 60, 60, 60, 60, 60, 60] } } })
    const schlecht = []
    const messen = async (was, wo) => {
      const m = await page.evaluate((wo) => {
        const eng = [...document.querySelectorAll(`${wo} button`)].filter((e) => e.getClientRects().length && (e.scrollWidth > e.clientWidth + 1 || e.getBoundingClientRect().right > innerWidth + 1 || e.getBoundingClientRect().height < 36)).map((e) => e.textContent.trim())
        return { aus: document.scrollingElement.scrollWidth - innerWidth, eng }
      }, wo)
      if (m.aus > 0 || m.eng.length) schlecht.push(`${was}: ${m.aus} ${m.eng.join(',')}`)
    }
    for (const width of [320, 390, 430, 1280]) {
      await page.setViewportSize({ width, height: 844 })
      await geh('start', 1200)
      await page.click('#q-quiet')
      await page.locator('#sheet [data-ruhe]').first().waitFor({ timeout: 5000 })
      await messen(`Ruhe@${width}`, '#sheet')
      if (process.env.BILDER) await page.screenshot({ path: `${process.env.BILDER}/ruhe-${width}.png` })
      await schliessen()
      await geh('spielzeit', 1200)
      await page.click('#cap-seg [data-v="0"]')
      await page.fill('#cap-min', '1440')
      await messen(`Spielzeit@${width}`, '#content')
      if (process.env.BILDER) await page.screenshot({ path: `${process.env.BILDER}/spielzeit-${width}.png`, fullPage: true })
      await page.click('#days-many')
      await messen(`Tage@${width}`, '#sheet')
      if (process.env.BILDER) await page.screenshot({ path: `${process.env.BILDER}/tage-${width}.png` })
      await schliessen()
      await page.click('#cap-seg [data-v="30"]')
    }
    await page.setViewportSize({ width: 390, height: 844 })
    await api('/api/playtime', { method: 'PUT', body: { limit: { enabled: false } } })
    return [schlecht.length === 0, schlecht.join(' / ')]
  })

  // Die Spotify-Seite, wie sie vor bzw. nach dem Einrichten der Suche aussieht (erfunden)
  const spotifySeite = (search) => page.route('**/api/spotify', (r) => r.fulfill({ json: { state: 'ready', detail: '', hasKey: true, search, deviceName: 'Wolkenschloss', konto: null, redirect: 'https://zepobox.local/spotify-callback', redirectChanged: false, sync: { enabled: true, prefix: 'Wolkenschloss', earlier: '', interval: 1440, abos: [], hidden: 0, items: 0 }, status: {}, conflicts: [], blocked_until: 0 } }))
  const ID = '0123456789abcdef0123456789abcdef'
  const GEHEIM = 'fedcba9876543210fedcba9876543210'

  await fall('U-09 Spotify-Suche: ein Schritt je Ansicht, der Schritt übersteht das Neuladen, nie das Client Secret', async () => {
    await spotifySeite(false)
    const antworten = ['Die Client ID sieht nicht richtig aus. Bitte sie ganz kopieren (32 Zeichen).', 'Client ID oder Client Secret stimmt nicht. Bitte beide noch einmal kopieren.', null]
    const rufe = []
    await page.route('**/api/spotify/search', (r) => {
      const fehlt = antworten[rufe.length]
      rufe.push(r.request().postDataJSON())
      return fehlt ? r.fulfill({ status: 400, json: { error: fehlt } }) : r.fulfill({ json: { ok: true } })
    })
    await page.evaluate(() => sessionStorage.removeItem('spSchritt'))
    await geh('spotify', 1200)
    const stand = () => page.locator('#sp-stand').innerText()
    const gesehen = []
    for (let i = 1; i <= 5; i++) {
      gesehen.push(`${await stand()}:${await page.locator('#sp-setup .skizze').count()}:${await page.locator('#sp-back').count()}`)
      if (i < 5) await page.click('#sp-next')
    }
    await page.click('#sp-back')
    await page.click('#sp-back')
    const kopieren = await page.locator('#sp-setup [data-copy]').evaluateAll((e) => e.map((x) => x.dataset.copy))
    await page.reload()
    await page.waitForSelector('#sp-stand', { timeout: 8000 })
    const nachNeuladen = await stand()
    await page.click('#sp-next')
    await page.click('#sp-next')
    // leer: ein Hinweis am Feld, keine Anfrage (sie würde die Suche ausschalten)
    await page.click('#sp-save')
    const leer = [await text('#sp-id-msg'), await text('#sp-secret-msg'), rufe.length]
    await page.fill('#sp-id', ID)
    await page.fill('#sp-secret', GEHEIM)
    // zurück und wieder vor: die Eingaben bleiben
    await page.click('#sp-back')
    await page.click('#sp-next')
    await page.click('#sp-save')
    await warte(400)
    const falsch1 = [await text('#sp-id-msg'), await text('#sp-secret-msg')]
    await page.click('#sp-save')
    await warte(400)
    const falsch2 = [await text('#sp-id-msg'), await text('#sp-secret-msg'), await page.inputValue('#sp-id'), await page.inputValue('#sp-secret')]
    const gemerkt = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]))
    await page.click('#sp-save')
    await warte(600)
    const danach = await page.evaluate(() => sessionStorage.getItem('spSchritt'))
    await page.unroute('**/api/spotify/search')
    await page.unroute('**/api/spotify')
    const gut =
      gesehen.join('|') === 'Schritt 1 von 5:1:0|Schritt 2 von 5:1:1|Schritt 3 von 5:1:1|Schritt 4 von 5:1:1|Schritt 5 von 5:1:1' &&
      kopieren.join('|') === 'ZePoBox Suche|Suche für meine ZePoBox|https://zepobox.local/spotify-callback' &&
      nachNeuladen === 'Schritt 3 von 5' && leer.join('|') === 'Bitte die Client ID einfügen.|Bitte das Client Secret einfügen.|0' &&
      falsch1[0].startsWith('Die Client ID sieht') && falsch1[1] === '' && falsch2[0] === '' && falsch2[1].startsWith('Client ID oder Client Secret') && falsch2[2] === ID && falsch2[3] === GEHEIM &&
      !gemerkt.includes(GEHEIM) && !gemerkt.includes(ID) && rufe.length === 3 && rufe[2].clientId === ID && rufe[2].clientSecret === GEHEIM && danach !== '5'
    return [gut, JSON.stringify({ gesehen, kopieren, nachNeuladen, leer, falsch1, falsch2, rufe: rufe.length, danach })]
  })

  await fall('U-09 Schon eingerichtet: „Neue Zugangsdaten“ öffnet dieselben Schritte, „Ich habe die Codes schon“ springt zu den Feldern', async () => {
    await page.evaluate(() => sessionStorage.removeItem('spSchritt'))
    await spotifySeite(true)
    await geh('start', 300)
    await geh('spotify', 1200)
    const vorher = [(await text()).includes('Die Suche ist eingerichtet'), await page.locator('#sp-stand').count()]
    await page.click('#sp-new')
    const eins = await text('#sp-stand')
    await page.click('#sp-have')
    const felder = await page.locator('#sp-id, #sp-secret').count()
    await page.unroute('**/api/spotify')
    return [vorher[0] && vorher[1] === 0 && eins === 'Schritt 1 von 5' && felder === 2, JSON.stringify({ vorher, eins, felder })]
  })

  await fall('U-09 Jeder Schritt passt bei 320, 390, 430 und 1280 Punkten', async () => {
    await spotifySeite(false)
    const schlecht = []
    for (const width of [320, 390, 430, 1280]) {
      await page.setViewportSize({ width, height: 844 })
      await page.evaluate(() => sessionStorage.removeItem('spSchritt'))
      await geh('start', 300)
      await geh('spotify', 1000)
      for (let i = 1; i <= 5; i++) {
        const m = await page.evaluate(() => {
          const raus = [...document.querySelectorAll('#sp-setup button, #sp-setup a, #sp-setup input')].filter((e) => e.scrollWidth > e.clientWidth + 1 || e.getBoundingClientRect().right > innerWidth + 1).map((e) => e.id || e.textContent.trim().slice(0, 25))
          // (jedes Wort der Skizze liegt in ihr)
          const wort = [...document.querySelectorAll('#sp-setup .skizze text')].filter((e) => {
            const [a, b] = [e.getBoundingClientRect(), e.closest('svg').getBoundingClientRect()]
            return a.left < b.left || a.right > b.right || a.bottom > b.bottom
          }).map((e) => e.textContent)
          return { aus: document.scrollingElement.scrollWidth - innerWidth, raus: raus.concat(wort) }
        })
        if (m.aus > 0 || m.raus.length) schlecht.push(`Schritt ${i}@${width}: ${m.aus} ${m.raus.join(',')}`)
        if (process.env.BILDER && width !== 430) await page.locator('#sp-setup').screenshot({ path: `${process.env.BILDER}/sp${i}-${width}.png` })
        if (i < 5) await page.click('#sp-next')
      }
    }
    await page.evaluate(() => sessionStorage.removeItem('spSchritt'))
    await page.setViewportSize({ width: 390, height: 844 })
    await page.unroute('**/api/spotify')
    return [schlecht.length === 0, schlecht.join(' / ')]
  })

  /* ---------- Rundgang: Sieht man, was ein Eintrag ist, woher er kommt und was man tun kann? ---------- */

  const medien = () => page.evaluate(async () => (await (await fetch('/api/media')).json()))
  const setzen = (items) =>
    page.evaluate(async (neu) => {
      const csrf = (await (await fetch('/api/session')).json()).csrf
      const { version } = await (await fetch('/api/media')).json()
      return (await fetch('/api/media', { method: 'PUT', headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: JSON.stringify({ items: neu, version }) })).status
    }, items)
  const vorherMedien = (await medien()).items
  const eintrag = (id, title, art, mehr = {}) => ({ id, title, category: 'music', cover: 'fixtures/covers/cover-1.svg', source: { kind: 'spotify', uri: `spotify:${art}:${id}` }, ...mehr })
  await setzen([
    ...vorherMedien,
    eintrag('rgParty', 'Tanzparty', 'playlist', { artist: 'Party' }),
    eintrag('rgMix1', 'Erstes Album', 'album', { artist: 'Gemischtes' }),
    eintrag('rgMix2', 'Zweites Album', 'album', { artist: 'Gemischtes', options: { sorting: 'za' } }),
    eintrag('rgMix3', 'Meine Playlist', 'playlist', { artist: 'Gemischtes', kid: { at: 1766500000 } }),
    eintrag('rgAlt1', 'Lied eins', 'album', { artist: 'Nur Alben' }),
    eintrag('rgAlt2', 'Lied zwei', 'album', { artist: 'Nur Alben' }),
    eintrag('rgAllein', 'Allein', 'playlist', { cover: '' }),
  ])
  let gefragt = 0
  await page.route('**/api/media/resolve', async (r) => {
    if (!r.request().postDataJSON().link?.endsWith('/rgAllein')) return r.fulfill({ status: 400, json: { error: 'nein' } })
    gefragt++
    await r.fulfill({ json: { title: 'Name bei Spotify', cover: 'https://bild.example/a.png', category: 'music', source: {} } })
  })
  await page.route('https://bild.example/**', (r) => r.fulfill({ contentType: 'image/svg+xml', body: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>' }))
  const zeileVon = (t) => page.locator('#lib-list [data-group]', { hasText: t }).first()
  const oeffne = async (t) => {
    await geh('bibliothek', 900)
    await zeileVon(t).click()
    await warte(400)
  }
  const blatt = async () => (await page.locator('#sheet').innerText()).replace(/\s+/g, ' ')

  await fall('R-01 Ein Ordner ist als Ordner zu sehen, auch mit einem Eintrag; die Alben eines Künstlers sind keiner', async () => {
    await geh('bibliothek', 900)
    const [einer, viele, kuenstler] = [await zeileVon('Party').innerText(), await zeileVon('Gemischtes').innerText(), await zeileVon('Nur Alben').innerText()]
    await zeileVon('Party').click()
    await warte(400)
    const innen = await blatt()
    await page.click('#sheet [data-folder]')
    await warte(300)
    const name = await page.inputValue('#fo-name')
    return [einer.includes('Ordner · 1 Eintrag') && !einer.includes('Tanzparty') && viele.includes('Ordner · 3 Einträge') && kuenstler.includes('2 Alben') && !kuenstler.includes('Ordner') && innen.includes('Tanzparty Playlist') && name === 'Party', JSON.stringify({ einer, viele, kuenstler, innen, name })]
  })

  await fall('R-02 Beim Suchen steht ein Treffer für sich und nennt seinen Ordner', async () => {
    await geh('bibliothek', 900)
    await page.fill('#lib-q', 'tanzp')
    await warte(300)
    const zeile = (await zeileVon('Tanzparty').innerText()).replace(/\s+/g, ' ')
    await zeileVon('Tanzparty').click()
    await warte(300)
    const direkt = await page.inputValue('#f-title')
    await page.click('#i-folder')
    await warte(300)
    const ordner = await page.inputValue('#fo-name')
    await geh('bibliothek', 500)
    await page.fill('#lib-q', '')
    return [zeile.includes('Playlist · Spotify · im Ordner „Party“') && direkt === 'Tanzparty' && ordner === 'Party', JSON.stringify({ zeile, direkt, ordner })]
  })

  await fall('R-03 Eintrag: Art, Herkunft, Link, Name und Bild von Spotify', async () => {
    await geh('bibliothek', 900)
    await zeileVon('Allein').scrollIntoViewIfNeeded()
    await zeileVon('Allein').locator('img').waitFor({ state: 'attached', timeout: 5000 })
    await zeileVon('Allein').click()
    await page.waitForSelector('#i-name:not([hidden])', { timeout: 5000 })
    const m = await page.evaluate(() => ({ art: document.querySelector('#i-art').textContent, name: document.querySelector('#i-name').textContent, link: document.querySelector('#i-open').href, bild: !!document.querySelector('[data-cover-show="f-cover"] img') || 'weg', kopieren: !!document.querySelector('#i-copy'), sort: !!document.querySelector('#f-sort'), ordnerbild: document.querySelector('#f-folder-cover').hidden }))
    await page.fill('#f-artist', 'Neu')
    const danach = await page.evaluate(() => document.querySelector('#f-folder-cover').hidden)
    return [m.art === 'Playlist · Spotify' && m.name.includes('Name bei Spotify') && m.link === 'https://open.spotify.com/playlist/rgAllein' && m.bild === true && m.kopieren && !m.sort && m.ordnerbild && !danach && gefragt === 1, JSON.stringify({ ...m, danach, gefragt })]
  })

  await fall('R-04 Reihenfolge: gilt für den Ordner, zeigt, was gilt, und wirkt', async () => {
    await oeffne('Gemischtes')
    await page.locator('#sheet [data-entry]', { hasText: 'Meine Playlist' }).click()
    await warte(300)
    const text = await page.evaluate(() => ({ label: document.querySelector('label[for="f-sort"]').textContent, wert: document.querySelector('#f-sort').value, art: document.querySelector('#i-art').textContent }))
    await page.evaluate(() => (document.querySelector('#sheet details').open = true))
    await page.selectOption('#f-sort', 'az')
    await page.click('#i-save')
    await warte(900)
    const nach = (await medien()).items.filter((i) => i.artist === 'Gemischtes').map((i) => i.options?.sorting || '').join('|')
    return [text.label.includes('im Ordner „Gemischtes“') && text.wert === 'za' && text.art.includes('vom Kind geholt') && nach === '||az', JSON.stringify({ ...text, nach })]
  })

  await fall('R-05 Speichern ohne Änderung lässt die Einstellungen, wie sie sind', async () => {
    const gleich = []
    for (const t of ['Beispiel-Podcast', 'Allein']) {
      const davor = JSON.stringify((await medien()).items.find((i) => i.title === t))
      await oeffne(t)
      await page.click('#i-save')
      await warte(700)
      gleich.push(JSON.stringify((await medien()).items.find((i) => i.title === t)) === davor)
    }
    return [gleich.every(Boolean), gleich.join()]
  })

  await fall('R-06 Bluetooth: Seite verlassen, während die Box noch sucht', async () => {
    await page.route('**/api/bt', async (r) => {
      if (r.request().method() === 'POST') await warte(700)
      await r.continue().catch(() => {})
    })
    const js = []
    const merken = (e) => js.push(e.message)
    page.on('pageerror', merken)
    await geh('bluetooth', 900)
    await page.click('#bt-scan')
    await geh('rechtliches', 1800)
    page.off('pageerror', merken)
    await page.unroute('**/api/bt')
    return [js.length === 0, js.join(' / ')]
  })
  await fall('R-07 Jede Seite verlassen, bevor die Box geantwortet hat', async () => {
    const js = []
    let seite = ''
    const merken = (e) => js.push(`${seite}: ${e.message}`)
    page.on('pageerror', merken)
    await page.route('**/api/**', async (r) => {
      await warte(350)
      await r.continue().catch(() => {})
    })
    const seiten = 'spielzeit bibliothek einstellungen verlauf spotifysuche podsuche radiosuche link verwaltet spotify wuensche freigaben inhalte einrichten aussehen ansicht startbilder texte display suche lautstaerke bluetooth sprachausgabe autoaus neustart wlan passwort ueber updates backup protokolle handbuch rechtliches zustand homeassistant'
    for (seite of seiten.split(' ')) {
      await geh(seite, 120)
      await geh('start', 500)
    }
    await page.unroute('**/api/**')
    await warte(600)
    page.off('pageerror', merken)
    return [js.length === 0, js.slice(0, 5).join(' / ')]
  })
  await fall('R-08 Backup für eine MuPiBox: sagt vor dem Laden, was nicht mitgeht', async () => {
    const lesen = async () => {
      await geh('start', 300)
      await geh('backup', 900)
      await page.click('#mb-fold summary')
      await warte(900)
      return (await page.locator('#mb-ohne').innerText()).replace(/\s+/g, ' ')
    }
    const da = (await medien()).items
    const podcast = { id: 'rgPod', title: 'Lose Sendung', category: 'other', cover: '', artist: 'Meine Sendungen', source: { kind: 'podcast', feed: 'https://pod.example/feed' } }
    await setzen([...da, eintrag('rgLied', 'Ein <b>Lied</b>', 'track'), podcast])
    const mit = await lesen()
    await setzen([eintrag('rgNur', 'Nur ein Album', 'album')])
    const ohne = await lesen()
    await setzen(da)
    return [mit.includes('„Ein <b>Lied</b>“ (Titel)') && mit.includes('„Lose Sendung“ (Ordner „Meine Sendungen“)') && ohne === '', JSON.stringify({ mit, ohne })]
  })
  await page.unroute('**/api/media/resolve')
  await geh('start', 300)
  if ((await setzen(vorherMedien)) !== 200) fehler.push('Rundgang: Beispiele nicht zurückgestellt')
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
