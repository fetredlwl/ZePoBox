// Browser-Test: „Nur sichere Verbindung“ an und wieder aus. Die Eltern bleiben angemeldet und gelten nicht als Gast (Punkt 27).
//
// Läuft wie eltern.mjs gegen eine frische Box ohne Display (tests/e2e/lauf.sh). Umgebung: BASE, LOGIN, BROWSER.
// Nicht über localhost: Dort schickt Chromium sichere Cookies auch über http, und der Fehler wäre nicht zu sehen.
// probe.local gibt es nur in diesem Browser, der Name führt auf diesen Rechner.

import { chromium } from 'playwright'

const NAME = 'probe.local'
for (const k of ['NO_PROXY', 'no_proxy']) process.env[k] = [process.env[k], NAME].filter(Boolean).join(',')
const u = new URL(process.env.BASE || 'http://localhost:8099')
const BASE = `http://${NAME}:${u.port}`
const SICHER = `https://${NAME}:${Number(u.port) + 1000}`
const fehler = []
let bestanden = 0
const pruefe = (ok, was) => (ok ? bestanden++ : fehler.push(was))
const browser = await chromium.launch({ ...(process.env.BROWSER ? { channel: process.env.BROWSER } : {}), args: [`--host-resolver-rules=MAP ${NAME} 127.0.0.1`] })
const geraet = async () => (await browser.newContext({ ignoreHTTPSErrors: true, locale: 'de-DE' })).newPage()
const api = (p, pfad, body) => p.evaluate(async ([pfad, body]) => {
  const csrf = (await (await fetch('/api/session')).json()).csrf || ''
  const r = await fetch(pfad, body ? { method: 'POST', headers: { 'content-type': 'application/json', 'X-CSRF': csrf }, body: JSON.stringify(body) } : {})
  return { s: r.status, b: await r.json().catch(() => null) }
}, [pfad, body])
const offen = async (p, wo) => { await p.goto('about:blank'); await p.goto(wo + '/'); await p.waitForTimeout(1200) }
const wer = async (p) => { const b = (await api(p, '/api/session')).b; return !b?.loggedIn ? 'abgemeldet' : b.guest ? 'Gast' : 'Eltern' }
const kekse = async (p) => (await p.context().cookies()).map((c) => c.name + (c.secure ? '(sicher)' : '')).sort().join(' ')
const only = async (p, on) => { const r = await api(p, '/api/tls', { action: 'only', on }); if (r.s !== 200) pruefe(false, `Schalter ${on}: ${r.s} ${JSON.stringify(r.b)}`) }
try {
  const a = await geraet()
  await a.goto(`${BASE}/${process.env.LOGIN}`); await a.waitForTimeout(1500)
  pruefe((await wer(a)) === 'Eltern', 'Anfang: Eltern über http')
  for (const [name, anmeldung] of [['ohne Anmeldepflicht', false], ['mit Anmeldepflicht', true]]) {
    const r = await api(a, '/api/login-required', anmeldung ? { required: true } : { required: false, confirmed: true })
    pruefe(r.s === 200, `${name}: gestellt (${r.s})`)
    await only(a, true)
    await offen(a, BASE)
    pruefe(a.url().startsWith('https'), `${name}: http leitet um`)
    let w = await wer(a); pruefe(w === 'Eltern', `${name}: an, über https: ${w} [${await kekse(a)}]`)
    await only(a, false)
    w = await wer(a); pruefe(w === 'Eltern', `${name}: wieder aus, noch über https: ${w}`)
    await offen(a, BASE)
    w = await wer(a); pruefe(w === 'Eltern', `${name}: wieder aus, über http: ${w} [${await kekse(a)}]`)
    await offen(a, SICHER)
    w = await wer(a); pruefe(w === 'Eltern', `${name}: danach https: ${w} [${await kekse(a)}]`)
    if (w !== 'Eltern') break
    await offen(a, BASE)
  }
  // ein echter Gast bleibt Gast
  await api(a, '/api/login-required', { required: false, confirmed: true })
  const g = await geraet(); await offen(g, BASE)
  pruefe((await wer(g)) === 'Gast', 'fremdes Gerät über http ist Gast')
  await offen(g, SICHER); pruefe((await wer(g)) === 'Gast', 'fremdes Gerät über https bleibt Gast')
} catch (e) {
  fehler.push(`Abbruch: ${e.message}`)
} finally {
  await browser.close()
}

console.log(`Sichere Verbindung: ${bestanden} Prüfungen bestanden, ${fehler.length} Fehler`)
for (const f of fehler) console.log(`  FEHLER  ${f}`)
if (fehler.length) {
  if (process.env.GITHUB_ACTIONS) console.log(`::error title=Sichere Verbindung::${fehler.join(' / ').slice(0, 900)}`)
  process.exit(1)
}
