// Hat jede Funktion einen Test? Läuft bei jedem Bau (docs/testkonzept.md, „Neue Funktion“).
// Aufruf im Projektordner: node tests/uebersicht.mjs

import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'

const lies = (f) => readFileSync(f, 'utf8').replaceAll('\r\n', '\n')
const rust = readdirSync('src', { recursive: true }).map(String).filter((f) => f.endsWith('.rs')).map((f) => {
  const name = join('src', f)
  return { name: name.replaceAll('\\', '/'), text: lies(name) }
})
const fehler = []

// ---------- Was es an Tests gibt ----------

const programmtests = new Set(rust.flatMap((d) => [...d.text.matchAll(/#\[(?:tokio::)?test\b[^\n]*\]\s*(?:#\[[^\n]*\]\s*)*(?:async )?fn (\w+)/g)].map((m) => m[1])))
const pruefungen = lies('src/poweruser/pruefungen.rs')
const alle = pruefungen.slice(pruefungen.indexOf('pub const ALLE'), pruefungen.indexOf('];', pruefungen.indexOf('pub const ALLE')))
const selbsttests = new Set([...alle.matchAll(/^ *Test::(\w+),/gm)].map((m) => m[1].replace(/([a-z])([A-Z])/g, '$1_$2').toLowerCase()))
const browser = readdirSync('tests/e2e').filter((f) => f.endsWith('.mjs')).map((f) => lies(join('tests/e2e', f))).join('\n')
const app = lies('web/app.js')
const seiten = new Set([...app.slice(app.indexOf('const PAGES = {'), app.indexOf('\n}\n', app.indexOf('const PAGES = {'))).matchAll(/^ {2}([a-z]+): \{/gm)].map((m) => m[1]))
const bilder = lies('src/shots.rs')

const gibtEs = {
  Test: (n) => programmtests.has(n),
  Selbsttest: (n) => selbsttests.has(n),
  Seite: (n) => seiten.has(n),
  // (Bilder der Themes heißen „design-NAME-SEITE“)
  Bild: (n) => bilder.includes(`"${n.replace(/^design-[a-z]+-/, '')}"`),
  Datei: (n) => existsSync(n),
  // (der Text einer Prüfung, bei `…${…}` nur sein Anfang)
  Browser: (n) => ["'", '`'].some((z) => browser.includes(`${z}${n}`)),
}

/** Eine Zelle „Geprüft durch“ prüfen */
function zelle(wo, inhalt) {
  if (!inhalt || inhalt === '–') return fehler.push(`${wo}: kein Test genannt (oder „von Hand: Grund“)`)
  for (const teil of inhalt.split(' · ')) {
    const [, art, rest] = teil.match(/^([^:]+): (.+)$/) || []
    if (art === 'von Hand') continue
    if (!gibtEs[art]) {
      fehler.push(`${wo}: „${teil}“ verstehe ich nicht`)
      continue
    }
    // (in den Texten der Browser-Prüfungen kommen selbst Kommas vor: so viel wie möglich zusammennehmen)
    const worte = rest.split(', ')
    while (worte.length) {
      let n = worte.length
      while (n > 0 && !gibtEs[art](worte.slice(0, n).join(', '))) n--
      if (!n) {
        fehler.push(`${wo}: ${art} „${worte[0]}“ gibt es nicht`)
        n = 1
      }
      worte.splice(0, n)
    }
  }
}

const zeilen = (text) => text.split('\n').filter((z) => z.startsWith('| ')).map((z) => z.slice(1, z.trimEnd().lastIndexOf('|')).split('|').map((x) => x.trim()))

// ---------- 1. Funktionsliste ----------

const liste = lies('docs/funktionsliste.md')
const funktionen = zeilen(liste.slice(liste.indexOf('\n## Display'), liste.indexOf('\n## Sicherheit'))).filter((z) => z[1] === '✅')
if (funktionen.length < 70) fehler.push(`Funktionsliste nicht gelesen (${funktionen.length} Zeilen)`)
for (const z of funktionen) zelle(`Funktion „${z[0].slice(0, 60)}“`, z[3])

// ---------- 2. „Erledigt“: jede Neuerung ab dem 23.12.2026 ----------

const fehlt = lies('docs/fehlt-gegenueber-mupibox.md')
const neu = zeilen(fehlt.slice(fehlt.indexOf('\n## Erledigt'))).filter((z) => /^\d\d\.\d\d\.\d{4}$/.test(z[0]))
if (neu.length < 20) fehler.push(`„Erledigt“ nicht gelesen (${neu.length} Zeilen)`)
for (const z of neu) if (z[0].split('.').reverse().join('') >= '20261223') zelle(`Neu „${z[1].slice(0, 60)}“`, z[2])

// ---------- 3. Adressen und Befehle, die kein Test anfasst ----------

// Bekannte Lücken: zurzeit keine. Hier gehört nur etwas hin, das sich wirklich nicht prüfen lässt, mit Grund
const LUECKEN = new Set([])

const testtext = browser + rust.map((d) => {
  if (d.name.endsWith('/tests.rs') || d.name === 'src/app/befund.rs' || d.name === 'src/poweruser/pruefungen.rs') return d.text
  const ab = d.text.search(/#\[cfg\(test\)\]\s*mod \w+ \{/)
  return ab < 0 ? '' : d.text.slice(ab)
}).join('\n')
const adressen = new Set(rust.filter((d) => /^src\/(web|ha)[./]/.test(d.name)).flatMap((d) => [...d.text.matchAll(/\.route\(\s*"([^"]+)"/g)].map((m) => m[1])))
// (Schriften, Zeichen und Skripte lädt der Browser-Test mit jeder Seite)
const fest = (a) => /\.(css|js|svg|png|woff2|webmanifest|ico)$/.test(a)
if (adressen.size < 90) fehler.push(`Adressen nicht gefunden (${adressen.size})`)
for (const a of adressen) {
  const muster = a.split(/\{[^}]*\}/).map((t) => t.replace(/[.*+?^$()|[\]\\]/g, '\\$&')).join('[^"\'`]+')
  const benutzt = new RegExp(`${muster}(?=["'\`?/])`).test(testtext)
  if (!benutzt && !fest(a) && !LUECKEN.has(a)) fehler.push(`Adresse ${a}: kommt in keinem Test vor`)
  if (benutzt && LUECKEN.has(a)) fehler.push(`Adresse ${a}: hat jetzt einen Test, bitte aus LUECKEN nehmen`)
}
for (const a of LUECKEN) if (!adressen.has(a)) fehler.push(`Adresse ${a}: gibt es nicht mehr, bitte aus LUECKEN nehmen`)

const ui = lies('src/ui.rs')
const befehle = [...ui.slice(ui.indexOf('pub enum Command {'), ui.indexOf('\n}\n', ui.indexOf('pub enum Command {'))).matchAll(/^ {4}([A-Z]\w+)/gm)].map((m) => m[1])
if (befehle.length < 40) fehler.push(`Befehle nicht gefunden (${befehle.length})`)
// Diese nennt kein Test beim Namen: zurzeit keiner. Hier gehört nur etwas hin, das sich nicht prüfen lässt, mit Grund
const UNGENANNT = new Set([])
for (const b of new Set([...befehle, ...UNGENANNT])) {
  const benutzt = new RegExp(`Command::${b}\\b`).test(testtext)
  if (!befehle.includes(b)) fehler.push(`Befehl ${b}: gibt es nicht mehr, bitte aus UNGENANNT nehmen`)
  else if (!benutzt && !UNGENANNT.has(b)) fehler.push(`Befehl ${b} am Display: kommt in keinem Test vor`)
  else if (benutzt && UNGENANNT.has(b)) fehler.push(`Befehl ${b}: hat jetzt einen Test, bitte aus UNGENANNT nehmen`)
}

// ---------- 4. Jeder Selbsttest gehört zu einer Funktion ----------

// (prüfen die Box als Ganzes)
const GANZES = new Set(['ohne_anmeldung', 'ohne_schutz', 'falsche_eingaben', 'seiten_lesen', 'ton_messbar', 'radio_spielt', 'spotify_spielt', 'aufwachen', 'schneller_wechsel', 'beide_zugleich', 'dauerlauf', 'speicher'])
const genannt = funktionen.map((z) => z[3]).join(' ')
for (const t of selbsttests) if (!GANZES.has(t) && !new RegExp(`\\b${t}\\b`).test(genannt)) fehler.push(`Selbsttest ${t}: steht in keiner Zeile der Funktionsliste`)

console.log(`${funktionen.length} Funktionen, ${adressen.size} Adressen, ${befehle.length} Befehle, ${programmtests.size} Programmtests, ${selbsttests.size} Selbsttests; bekannte Lücken: ${LUECKEN.size} Adressen, ${UNGENANNT.size} Befehle`)
for (const f of fehler) console.log(process.env.GITHUB_ACTIONS ? `::error title=Test fehlt::${f}` : `FEHLT  ${f}`)
if (fehler.length) process.exit(1)
console.log('Jede Funktion nennt ihren Test.')
