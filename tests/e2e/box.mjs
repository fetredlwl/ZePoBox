// Eltern-WebApp einer echten Box im Poweruser-Modus durchgehen, während die Box sich am Display selbst testet
// (tools/poweruser.ps1 -Browser). Umgebung: BASE, SITZUNG (Anmeldung), BROWSER, RUNDEN (Vorgabe 2).
//
// Die Box hat dann nur Testdaten. Trotzdem steht in der Ausgabe nichts vom Inhalt der Seiten: nur Namen der Seiten,
// feste Wörter und Zahlen. JavaScript-Fehler meldet die Seite außerdem selbst an die Diagnose der Box.
// Es wird nur gelesen und geblättert, dazu Lautstärke und Stopp; nichts, was WLAN, Anmeldung oder Konten ändert.

import { readFileSync } from 'node:fs'
import { chromium } from 'playwright'

const BASE = process.env.BASE
const SITZUNG = process.env.SITZUNG
if (!BASE || !/^[0-9a-f]{64}$/.test(SITZUNG || '')) {
  console.log('Bitte über tools\\poweruser.ps1 -Browser starten.')
  process.exit(1)
}
const appJs = readFileSync(new URL('../../web/app.js', import.meta.url), 'utf8')
const block = appJs.slice(appJs.indexOf('const PAGES = {'), appJs.indexOf('\n}\n', appJs.indexOf('const PAGES = {')))
const seiten = [...block.matchAll(/^ {2}([a-z]+): \{/gm)].map((m) => m[1]).filter((s) => s !== 'einrichten')

const befunde = new Map()
let seite = 'anmeldung'
const melde = (was) => befunde.set(`${seite}: ${was}`, (befunde.get(`${seite}: ${was}`) || 0) + 1)

const browser = await chromium.launch(process.env.BROWSER ? { channel: process.env.BROWSER } : {})
try {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'de-DE' })
  await context.addCookies([{ name: 'zepobox', value: SITZUNG, url: BASE, httpOnly: true, sameSite: 'Strict' }])
  const page = await context.newPage()

  // Erst nachsehen, ob es wirklich die Test-Box ist: Eine Box mit Daten der Familie wird nicht angefasst
  const modus = await context.request.get(`${BASE}/api/poweruser`)
  if (modus.status() !== 200) {
    console.log(modus.status() === 401 ? 'Anmeldung abgelaufen.' : 'Die Box ist nicht im Poweruser-Modus.')
    process.exitCode = 1
  } else {
    page.on('pageerror', () => melde('JavaScript-Fehler'))
    page.on('response', (r) => {
      const u = new URL(r.url())
      if (r.status() >= 500 && u.origin === new URL(BASE).origin) melde(`Status ${r.status()} von ${u.pathname.split('/').slice(0, 4).join('/')}`)
    })
    page.on('requestfailed', (r) => {
      const u = new URL(r.url())
      // (abgebrochen, weil die nächste Seite schon dran ist, ist kein Fehler)
      if (u.origin === new URL(BASE).origin && !/ERR_ABORTED/.test(r.failure()?.errorText || '')) melde('Box antwortet nicht')
    })
    await page.goto(`${BASE}/#/start`)
    await page.waitForSelector('#tabbar .tab', { timeout: 30000 })
    const zeiten = []
    for (let runde = 0; runde < Number(process.env.RUNDEN || 2); runde++) {
      for (const s of seiten) {
        seite = s
        const t0 = Date.now()
        await page.evaluate((x) => (location.hash = `#/${x}`), s)
        const da = await page.waitForFunction(() => (document.querySelector('#content')?.innerText || '').trim().length > 20 && !document.querySelector('#content .loading'), null, { timeout: 20000 }).then(() => true, () => false)
        zeiten.push([Date.now() - t0, s])
        if (!da) melde('bleibt leer')
        const text = await page.locator('#content').innerText().catch(() => '')
        if (/Das hat nicht geklappt|nicht erreichbar\. Ist|Bitte anmelden/.test(text)) melde('zeigt eine Fehlermeldung')
        // (breiter als das Handy: etwas steht über)
        if (await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth + 1)) melde('breiter als der Bildschirm')
        // beim zweiten Mal schnell weiterblättern
        if (runde === 0) await page.waitForTimeout(500)
      }
    }
    zeiten.sort((a, b) => b[0] - a[0])
    console.log(`${seiten.length} Seiten, langsamste: ${zeiten.slice(0, 3).map(([ms, s]) => `${s} ${ms} ms`).join(', ')}`)
    for (const [was, n] of befunde) console.log(`FEHLER  ${was} (${n}×)`)
    if (befunde.size) process.exitCode = 1
    else console.log('Alles in Ordnung')
  }
} finally {
  await browser.close()
}
