// Digitale Testbox: Geht der Weg zurück so, wie Eltern ihn gehen? Umgebung: BASE, ANMELDUNG, ZURUECK (Name der vorigen Version)
// Aufruf aus tests/e2e (dort liegt playwright)
import { createRequire } from 'node:module'

const { chromium } = createRequire(`${process.cwd()}/`)('playwright')
const { BASE, ANMELDUNG, ZURUECK } = process.env
const browser = await chromium.launch()
let liste = 'die Box hat nicht geantwortet'
try {
  const kontext = await browser.newContext({ viewport: { width: 390, height: 844 } })
  await kontext.addCookies([{ name: 'zepobox', value: ANMELDUNG, url: BASE }])
  const seite = await kontext.newPage()
  seite.on('response', async (r) => {
    if (r.url().endsWith('/api/update') && r.request().method() === 'GET') liste = `${r.status()} ${await r.text().catch(() => '')}`
  })
  seite.setDefaultTimeout(20000)
  await seite.goto(`${BASE}/#/updates`)
  await seite.click('[data-fold="zurueck"] summary')
  const zeile = await seite.locator('.entry', { has: seite.locator('[data-kanal-zurueck]') }).innerText()
  if (!zeile.includes('Vorige Version') || !zeile.includes(ZURUECK)) throw new Error(`Falsche Version in der Liste: ${zeile}`)
  await seite.click('[data-kanal-zurueck]')
  const antwort = seite.waitForResponse((r) => r.url().endsWith('/api/update') && r.request().method() === 'POST')
  await seite.click('#c-yes')
  const status = (await antwort).status()
  if (status !== 200) throw new Error(`Die Box lehnt den Rückweg ab (${status})`)
  await seite.getByText('Update läuft').waitFor()
  console.log(`In der Liste gefunden und angetippt: ${zeile.replace(/\s+/g, ' ')}`)
} catch (e) {
  // (als Hinweis am Lauf, das Protokoll sieht nur, wer angemeldet ist)
  console.log(`::error title=Rückweg::${`${e.message}\nListe der Versionen: ${liste}`.slice(0, 3000).replace(/%/g, '%25').replace(/\r?\n/g, '%0A')}`)
  process.exitCode = 1
} finally {
  await browser.close()
}
