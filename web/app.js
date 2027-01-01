// ZePoBox – Eltern-App. Aufbau und Aussehen wie die Eltern-App des MuPiBox-Forks (Bereiche unten bzw. links,
// Karten, Zeilen, Schalter, Blätter von unten). Ohne Build-Schritt, ohne fremde Bibliotheken, nur Deutsch.
import { icon } from './icons.js'
import { suchePages } from './suche.js'
import { mehrPages } from './mehr.js'
import { httpsPage, trusts } from './https.js'
import { bibliothekPages } from './bibliothek.js'
import { zeigeHandbuch } from './handbuch.js'

const $ = (s, el = document) => el.querySelector(s)
const $$ = (s, el = document) => [...el.querySelectorAll(s)]
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c])
const app = { csrf: '', hasPassword: false, snap: null, fails: 0, media: null, timers: new Set() }

const CATS = [
  ['audiobook', 'Hörspiele', 'book'],
  ['music', 'Musik', 'music'],
  ['other', 'Radio & Podcasts', 'wifi'],
]
// Was ein Eintrag ist und woher er kommt: „Playlist · Spotify“
const SP_ART = { album: 'Album', playlist: 'Playlist', show: 'Podcast', audiobook: 'Hörbuch', track: 'Titel', episode: 'Folge', artist: 'Künstler', search: 'Suche' }
const artOf = (i) => (i.source.kind === 'spotify' ? SP_ART[i.source.uri?.split(':')[1]] || 'Eintrag' : i.source.kind === 'radio' ? 'Radio' : 'Podcast')
const artText = (i) => artOf(i) + ({ spotify: ' · Spotify', ard: ' · ARD Sounds' }[i.source.kind] || '')
// Liegt der Eintrag in einem Ordner? (ein Podcast steht unter seinem eigenen Namen)
const inFolder = (i) => !!i.artist && i.artist !== i.title

/* ---------- Aussehen: dunkel (Vorgabe) oder hell ---------- */

const THEME_KEY = 'zepobox-theme'
function applyTheme() {
  let t = 'dark'
  try {
    t = localStorage.getItem(THEME_KEY) || 'dark'
  } catch {}
  document.documentElement.dataset.theme = t
  const meta = $('meta[name="theme-color"]')
  if (meta) meta.content = t === 'light' ? '#F3F6F9' : '#0F1522'
}
function toggleTheme() {
  const next = document.documentElement.dataset.theme === 'light' ? 'dark' : 'light'
  try {
    localStorage.setItem(THEME_KEY, next)
  } catch {}
  applyTheme()
  // (nicht neu zeichnen: das löschte, was gerade eingetippt ist; die Farben kommen aus CSS)
  const btn = $('#theme-btn')
  if (btn) btn.innerHTML = icon(next === 'light' ? 'moon' : 'sun')
}
applyTheme()

/* ---------- Verbindung zur Box ---------- */

// Ein Satz dafür, überall gleich
const WEG = 'Die Box antwortet nicht. Ist sie an und im WLAN?'
async function api(path, opts = {}) {
  const init = { method: opts.method || 'GET', credentials: 'same-origin', headers: {} }
  if (opts.body !== undefined) {
    init.headers['Content-Type'] = 'application/json'
    init.body = JSON.stringify(opts.body)
  }
  // (eine Datei, so wie sie ist)
  if (opts.raw) {
    init.headers['Content-Type'] = 'application/octet-stream'
    init.body = opts.raw
  }
  if (init.method !== 'GET') init.headers['X-CSRF'] = app.csrf
  // (ist die Box vom Strom, käme sonst minutenlang gar keine Antwort)
  const stop = opts.timeout ? new AbortController() : null
  const uhr = stop && setTimeout(() => stop.abort(), opts.timeout)
  if (stop) init.signal = stop.signal
  let res
  try {
    res = await fetch(path, init)
  } catch {
    return { ok: false, status: 0, body: { error: WEG } }
  } finally {
    clearTimeout(uhr)
  }
  seiteVergleichen(res.headers.get('x-seite'))
  const type = res.headers.get('content-type') || ''
  const body = type.includes('json') ? await res.json().catch(() => null) : await res.text()
  if (res.status === 401 && !path.startsWith('/api/login') && path !== '/api/session') {
    app.csrf = ''
    renderLogin()
  }
  if (res.status === 403 && body?.anmelden) ersteAnmelden(body.error)
  return { ok: res.ok, status: res.status, body }
}
/* Nach einem Update der Box ist diese Seite veraltet: neu laden. Nie mitten in einer Eingabe, dann beim nächsten
   Seitenwechsel */
const seite = { kennung: '', veraltet: false, eingabe: false }
function seiteVergleichen(kennung) {
  if (!kennung) return
  seite.kennung ||= kennung
  if (kennung === seite.kennung || seite.veraltet) return
  seite.veraltet = true
  // (kurz warten: eine Meldung zur letzten Aktion soll noch zu lesen sein)
  setTimeout(() => {
    if (!seite.eingabe && $('#sheet').hidden) location.reload()
  }, 1500)
}
addEventListener('input', () => (seite.eingabe = true))
addEventListener('hashchange', () => {
  seite.eingabe = false
  if (seite.veraltet) location.reload()
})
/* Programmfehler dieser Seite: Die Box vermerkt nur Datei und Zeile für die Diagnose, nie die Meldung selbst */
function reportError(e) {
  const at = /(app|suche|mehr|https|icons|bibliothek)\.js[^:\s]*:(\d+)/.exec(e?.stack || '')
  if (app.csrf && at) api('/api/diagnose/seite', { method: 'POST', body: { datei: at[1], zeile: Number(at[2]) } })
}
addEventListener('error', (e) => reportError(e.error))
addEventListener('unhandledrejection', (e) => reportError(e.reason))
// (Text statt JSON: Die Box versteht die Anfrage nicht, diese Seite ist älter oder neuer als die Box)
// Befehl an die Box (Wiedergabe, Lautstärke, Schlaftimer, Ausschalten …): Klappt er nicht, steht da, warum
async function control(body, okText = '', kind = 'ok') {
  const r = await api('/api/control', { method: 'POST', body, timeout: 12000 })
  if (!r.ok) toast(errText(r), 'info')
  else if (okText) toast(okText, kind)
  return r.ok
}
const errText = (r) => r.body?.error || ([400, 404, 405, 415, 422].includes(r.status) && typeof r.body === 'string' ? 'Diese Seite passt nicht mehr zur Box. Bitte neu laden.' : 'Das hat nicht geklappt.')
const suche = suchePages({ connectSpotify: (...a) => connectSpotify(...a), $, $$, esc, api, errText, toast, card: (...a) => card(...a), note: (...a) => note(...a), confirmSheet, go, refreshChrome: async () => (await loadSnap(), renderChrome(currentId())) })

const mehr = mehrPages({
  $, $$, esc, api, errText, toast, confirmSheet, stehen, openSheet, go, every, loadSettings, saveSettings, app, anmelden: () => renderLogin(),
  card: (...a) => card(...a),
  note: (...a) => note(...a),
  currentId: () => currentId(),
  pages: () => PAGES,
  navRow: (...a) => navRow(...a),
})
const pageHttps = httpsPage({ $, $$, esc, api, errText, toast, confirmSheet, every, card: (...a) => card(...a), note: (...a) => note(...a), currentId: () => currentId() })
const bib = bibliothekPages({
  route: () => route(),
  artOf, artText, inFolder, spInfo: (i) => spInfo(i),
  nochNichtAlle: (...a) => nochNichtAlle(...a),
  $, $$, esc, api, errText, toast, openSheet, confirmSheet, go, every, app, loadMedia, itemForm, readForm, wireSeg, openItemSheet, spotifySearchSetup,
  catSeg: (v) => catSeg(v),
  card: (...a) => card(...a),
  note: (...a) => note(...a),
  currentId: () => currentId(),
  newId: () => newId(),
  coverSrc: (c) => coverSrc(c),
  spotifyText: (s) => SPOTIFY_TEXT[s] || '',
  // (erst beim Gebrauch auflösen: hasEpisodes wird weiter unten festgelegt)
  hasEpisodes: (i) => hasEpisodes(i),
})
// Adresse eines Covers für die Eltern-App: aus dem Internet oder ein eigenes Bild (liegt auf der Box)
const coverSrc = (c) => (/^https?:\/\//.test(c || '') ? c : /^eigen:[0-9a-f]{16}\.(jpg|png)$/.test(c || '') ? `/api/cover/${c.slice(6)}` : '')

/* ---------- Bereiche und Seiten ---------- */

const AREAS = [
  { id: 'start', title: 'Start', icon: 'home' },
  { id: 'spielzeit', title: 'Spielzeit', icon: 'time' },
  { id: 'bibliothek', title: 'Bibliothek', icon: 'lib' },
  { id: 'einstellungen', title: 'Einstellungen', icon: 'gear' },
]
const PAGES = {
  start: { title: '', render: pageStart },
  spielzeit: { title: 'Spielzeit', render: pagePlaytime },
  bibliothek: { title: 'Bibliothek', render: bib.pageLibrary },
  einstellungen: { title: 'Einstellungen', render: pageSettings },
  verlauf: { parent: 'spielzeit', title: 'Hör-Verlauf', icon: 'hist', sub: 'Was wann wie lange lief', render: pageHistory },
  spotifysuche: { parent: 'bibliothek', title: 'Auf Spotify suchen', icon: 'search', render: bib.pageSpotifySearch },
  podsuche: { parent: 'bibliothek', title: 'Podcasts suchen', icon: 'globe', render: bib.pagePodcasts },
  radiosuche: { parent: 'bibliothek', title: 'Radiosender suchen', icon: 'vol', render: bib.pageRadio },
  link: { parent: 'bibliothek', title: 'Link einfügen', icon: 'link', render: bib.pageLink },
  verwaltet: { parent: 'bibliothek', title: 'Abos & Alben', icon: 'lib', render: bib.pageManaged },
  spotify: { parent: 'einstellungen', title: 'Spotify', icon: 'music', sub: 'Konto, Suche, automatisch holen', render: pageSpotify },
  wuensche: { parent: 'bibliothek', title: 'Wünsche', icon: 'bulb', sub: 'Was sich das Kind am Display wünscht', render: suche.pageWishes },
  reihenfolge: { parent: 'bibliothek', title: 'Startseite sortieren', icon: 'sort', sub: 'Was am Display zuerst kommt', render: bib.pageOrder },
  freigaben: { parent: 'bibliothek', title: 'Freigaben', icon: 'search', sub: 'Was das Kind selbst holen darf', render: suche.pageReleases },
  inhalte: { parent: 'bibliothek', title: 'Ideen und Anleitung', icon: 'bulb', sub: 'So kommt etwas auf die Box', render: pageContent },
  einrichten: { parent: 'start', title: 'Box einrichten', icon: 'check', render: pageSetup },
  aussehen: { parent: 'einstellungen', title: 'Farben', icon: 'pal', sub: 'Wie die Box aussieht', render: pageTheme },
  ansicht: { parent: 'einstellungen', title: 'Startseite & Player', icon: 'grid', sub: 'Cover sortieren, groß oder klein, Leiste', render: mehr.pageView },
  startbilder: { parent: 'einstellungen', title: 'Startbild', icon: 'image', sub: 'Beim Hochfahren, Update und Ausschalten', render: mehr.pageBoot },
  texte: { parent: 'einstellungen', title: 'Texte am Display', icon: 'text', sub: 'Was bei Limit und Ruhezeit dasteht', render: mehr.pageTexts },
  display: { parent: 'einstellungen', title: 'Helligkeit & Bedienung', icon: 'display', sub: 'Helligkeit, Rubriken, Weiterhören', render: pageDisplay },
  suche: { parent: 'einstellungen', title: 'Suche & Wünsche', icon: 'search', sub: 'Was das Kind selbst suchen und holen darf', render: suche.pageSearch },
  lautstaerke: { parent: 'einstellungen', title: 'Lautstärke', icon: 'vol', sub: 'Lauter, leiser, Hörschutz', render: pageVolume },
  bluetooth: { parent: 'einstellungen', title: 'Kopfhörer & Bluetooth', icon: 'bt', sub: 'Verbinden und neue finden', render: pageBt },
  sprachausgabe: { parent: 'einstellungen', title: 'Ansagen', icon: 'say', sub: 'Die Box spricht: Restzeit, Namen, Durchsagen', render: mehr.pageSpeech },
  autoaus: { parent: 'einstellungen', title: 'Von selbst ausschalten', icon: 'moon', sub: 'Nach wie viel Zeit, Knopf an der Box', render: pageAutoOff },
  neustart: { parent: 'einstellungen', title: 'Neu starten', icon: 'power', sub: 'Box, Spotify oder nur das Display', render: pagePower },
  wlan: { parent: 'einstellungen', title: 'WLAN', icon: 'wifi', sub: 'Verbinden, wechseln, Adresse der Box', render: pageWifi },
  passwort: { parent: 'einstellungen', title: 'Anmeldung & Passwort', icon: 'lock', sub: 'Wer in die Eltern-App darf', render: mehr.pageSecurity },
  https: { parent: 'einstellungen', title: 'Sichere Verbindung (HTTPS)', icon: 'shield', sub: 'Warnung im Browser abstellen', render: pageHttps },
  ueber: { parent: 'einstellungen', title: 'Name & Speicher', icon: 'info', sub: 'Name, Version, freier Platz', render: pageAbout },
  updates: { parent: 'einstellungen', title: 'Updates', icon: 'sync', sub: 'Neue Version holen', render: pageUpdates },
  backup: { parent: 'einstellungen', title: 'Backup & Zurücksetzen', icon: 'save', sub: 'Sichern und zurückholen', render: pageBackup },
  protokolle: { parent: 'einstellungen', title: 'Protokolle', icon: 'doc', sub: 'Technische Meldungen zur Fehlersuche', render: mehr.pageLogs },
  handbuch: { parent: 'einstellungen', title: 'Handbuch', icon: 'book', sub: 'Anleitung zu Box und App', render: (main) => zeigeHandbuch(main, { icon, esc }) },
  rechtliches: { parent: 'einstellungen', title: 'Rechtliches', icon: 'law', sub: 'Lizenzen, Datenschutz', render: mehr.pageLegal },
  zustand: { parent: 'einstellungen', title: 'Problem melden', icon: 'pulse', sub: 'Zustand der Box, Fehlerberichte', render: pageDiagnose },
  homeassistant: { parent: 'einstellungen', title: 'Home Assistant', icon: 'home2', sub: 'Box im Smart Home steuern', render: pageHa },
}
// (geordnet nach dem, was Eltern suchen, nicht nach der Technik dahinter)
const GROUPS = [
  ['Ton', ['lautstaerke', 'bluetooth']],
  ['Für das Kind', ['suche', 'sprachausgabe', 'texte']],
  ['Display', ['display', 'aussehen', 'ansicht', 'startbilder']],
  ['Verbindung', ['wlan', 'spotify']],
  ['Diese Box', ['ueber', 'autoaus', 'neustart', 'updates', 'backup', 'passwort']],
  ['Hilfe', ['handbuch', 'zustand', 'rechtliches']],
  ['Für Fortgeschrittene', ['https', 'homeassistant', 'protokolle']],
]

const currentId = () => {
  const id = decodeURIComponent(location.hash.replace(/^#\/?/, ''))
  return PAGES[id] ? id : 'start'
}
const areaOf = (id) => PAGES[id]?.parent || id
// Wie tief man in der Eltern-App ist (je Wechsel eins mehr): „Zurück“ geht nur innerhalb der Seite zurück, nicht
// auf eine fremde Seite davor (Lesezeichen, QR-Code)
function go(id) {
  if (location.hash !== `#/${id}`) history.pushState({ tiefe: (history.state?.tiefe || 0) + 1 }, '', `#/${id}`)
  route()
}
window.addEventListener('popstate', () => (location.hash.startsWith('#login=') ? boot() : route()))

// Ein Finger liegt gerade auf der Seite: dann nichts neu zeichnen (der Tipp ginge sonst ins Leere)
let pressing = false
addEventListener('pointerdown', () => (pressing = true), true)
addEventListener('pointerup', () => (pressing = false), true)
addEventListener('pointercancel', () => (pressing = false), true)

function every(ms, fn) {
  const t = setInterval(fn, ms)
  app.timers.add(t)
}
function stopTimers() {
  for (const t of app.timers) clearInterval(t)
  app.timers.clear()
}

async function route() {
  if (!app.csrf) return
  stopTimers()
  closeSheet()
  const id = currentId()
  renderChrome(id)
  // (jede Seite bekommt ein eigenes Feld: wer schnell weitertippt, dem schreibt die langsamere Seite von eben sonst in
  // die neue hinein)
  const before = $('#content')
  const main = before.cloneNode(false)
  delete main.dataset.html
  main.innerHTML = '<div class="loading"><p>Lade …</p></div>'
  before.replaceWith(main)
  try {
    await PAGES[id].render(main)
  } catch (e) {
    if (!main.isConnected) return
    console.error(e)
    // (ein einfacher Error ist eine Absage der Box, z. B. ohne Internet – kein Programmfehler)
    if (e?.constructor !== Error) reportError(e)
    main.innerHTML = `<div class="card"><div class="note warn">${icon('info', 18)}<span>${e?.message === WEG ? WEG : 'Die Seite lässt sich gerade nicht laden.'}</span></div><div class="btns"><button class="btn primary" id="again">Nochmal</button></div></div>`
    $('#again').onclick = () => route()
  }
  if (main.isConnected) window.scrollTo(0, 0)
}

function renderChrome(id) {
  const page = PAGES[id]
  const area = areaOf(id)
  const title = page.title || app.snap?.box_name || 'ZePoBox'
  $('#topbar').innerHTML = `
    ${page.parent ? `<button class="icon-btn" id="back" aria-label="Zurück">${icon('back')}</button>` : `<div class="brand-dot"><img src="logo.svg" alt=""></div>`}
    <div class="title">${esc(title)}</div>
    <button class="icon-btn" id="theme-btn" aria-label="Hell oder dunkel">${icon(document.documentElement.dataset.theme === 'light' ? 'moon' : 'sun')}</button>
    <button class="icon-btn soft" id="power-btn" aria-label="Neu starten oder ausschalten">${icon('power')}</button>
    <button class="icon-btn" id="logout-btn" aria-label="Abmelden">${icon('logout')}</button>`
  $('#back')?.addEventListener('click', () => (history.state?.tiefe > 0 ? history.back() : go(page.parent)))
  $('#theme-btn').onclick = toggleTheme
  $('#power-btn').onclick = openPowerSheet
  $('#logout-btn').onclick = () =>
    confirmSheet('Abmelden', 'Von der Eltern-App abmelden? Danach brauchst du wieder den QR-Code am Display oder das Passwort.', 'Abmelden', async () => {
      await api('/api/logout', { method: 'POST' })
      app.csrf = ''
      renderLogin()
    })
  // (offene Wünsche als kleine Zahl an der Bibliothek)
  const wishes = app.snap?.wishes_open || 0
  const badge = (a) => (a.id === 'bibliothek' && wishes ? `<i class="badge" aria-label="${wishes} offene Wünsche">${wishes > 9 ? '9+' : wishes}</i>` : '')
  $('#tabbar').innerHTML = AREAS.map(
    (a) => `<button class="tab" data-go="${a.id}" ${a.id === area ? 'aria-current="page"' : ''}><span class="pill">${icon(a.icon, 21)}${badge(a)}</span><span>${a.title}</span></button>`,
  ).join('')
  $('#sidebar').innerHTML = `<div class="brand"><span class="brand-dot"><img src="logo.svg" alt=""></span>${esc(app.snap?.box_name || 'ZePoBox')}</div>
    ${AREAS.map((a) => `<button class="side-link" data-go="${a.id}" ${a.id === area ? 'aria-current="page"' : ''}>${icon(a.icon)}${a.title}${badge(a)}</button>`).join('')}`
  for (const el of $$('[data-go]')) el.onclick = () => go(el.dataset.go)
}

/* ---------- Bausteine ---------- */

function navRow(id, sub = '') {
  const p = { ...PAGES[id], ...(typeof sub === 'string' && sub ? { sub } : {}) }
  return `<button class="navrow" data-go="${id}"><span class="tile">${icon(p.icon, 18)}</span>
    <span class="lbl"><b>${esc(p.title)}</b>${p.sub ? `<small>${esc(p.sub)}</small>` : ''}</span><span class="chev">${icon('chevron', 18)}</span></button>`
}
const card = (title, body, cls = '') => `<section class="card ${cls}">${title ? `<h2>${esc(title)}</h2>` : ''}${body}</section>`
const note = (text, warn = false) => `<div class="note${warn ? ' warn' : ''}">${icon('info', 18)}<span>${text}</span></div>`
// Version mit Datum daneben: „31df63a · 22.12.2026, 22:04“
const versionText = (version, date) => {
  const d = new Date(date || NaN)
  return Number.isNaN(d.getTime()) ? version : `${version} · ${d.toLocaleString('de-DE', { dateStyle: 'medium', timeStyle: 'short' })}`
}
// „Vom 24.12.2026. “ (leer, wenn das Datum fehlt)
const tagOf = (date) => {
  const d = new Date(date || NaN)
  return Number.isNaN(d.getTime()) ? '' : d.toLocaleDateString('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' })
}
const vomTag = (date) => (tagOf(date) ? `Vom ${tagOf(date)}. ` : '')
const kv = (rows) => `<dl class="kv">${rows.map(([k, v]) => `<div><dt>${esc(k)}</dt><dd>${esc(v || '–')}</dd></div>`).join('')}</dl>`
function slider(key, label, value, min, max, step, fmt = (v) => `${v} %`) {
  return `<div class="field"><div class="slider-head"><label for="k-${key}">${esc(label)}</label><span class="value-pill" data-out="${key}">${esc(fmt(value))}</span></div>
    <input type="range" id="k-${key}" data-key="${key}" min="${min}" max="${max}" step="${step}" value="${value}">
    <div class="range-ends"><span>${esc(fmt(min))}</span><span>${esc(fmt(max))}</span></div></div>`
}
function wireSlider(main, key, fmt, onChange) {
  const el = $(`[data-key="${key}"]`, main)
  if (!el) return
  const out = $(`[data-out="${key}"]`, main)
  el.addEventListener('input', () => {
    out.textContent = fmt(Number(el.value))
    el.style.setProperty('--fill', `${((el.value - el.min) / (el.max - el.min)) * 100}%`)
  })
  el.addEventListener('change', () => onChange(Number(el.value)))
}
// „ok“ gelungen, „info“ Fehler, „stand“ Zwischenstand (Foto wird übertragen …)
function toast(text, kind = 'ok') {
  // (steht schon im Fenster „Bitte erst anmelden“)
  if (kind !== 'ok' && $('#anmelden') && $('#sheet').textContent.includes(text)) return
  // (mehrmals getippt: dieselbe Meldung steht nur einmal da)
  for (const alt of $$('.toast')) if (alt.textContent === text) alt.remove()
  const fehler = kind === 'info'
  const el = document.createElement('div')
  el.className = `toast ${kind === 'ok' ? 'ok' : 'info'}`
  el.innerHTML = `${icon(kind === 'ok' ? 'check' : 'info', 18)}<span>${esc(text)}</span>`
  // (Fehler bleiben, bis man sie gelesen hat: neun Sekunden, ein Tipp darauf oder eine Taste)
  if (fehler) {
    el.setAttribute('role', 'alert')
    el.tabIndex = 0
    el.onkeydown = (e) => ['Enter', ' ', 'Escape'].includes(e.key) && (e.preventDefault(), el.remove())
  }
  el.onclick = () => el.remove()
  $('#toasts').append(el)
  setTimeout(() => el.remove(), fehler ? 9000 : 3500)
}
const mins = (s) => (s >= 60 ? `${Math.ceil(s / 60)} min` : `${s} s`)
const fmtTime = (ms) => {
  const s = Math.floor(ms / 1000)
  return s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}` : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
}
const newId = () => [...crypto.getRandomValues(new Uint8Array(6))].map((b) => b.toString(16).padStart(2, '0')).join('')

// Die strenge Sicherheitsregel der Seite (CSP) verbietet style-Attribute im HTML: Füllstände per Skript setzen
function paint(root = document) {
  for (const r of $$('input[type="range"]', root)) r.style.setProperty('--fill', `${((r.value - r.min) / (r.max - r.min || 1)) * 100}%`)
  for (const i of $$('[data-pct]', root)) i.style.width = `${i.dataset.pct}%`
  for (const i of $$('[data-hpct]', root)) i.style.height = `${i.dataset.hpct}%`
  for (const i of $$('[data-hfrac]', root)) i.style.height = `calc((100% - 18px) * ${Number(i.dataset.hfrac) || 0})`
}
new MutationObserver(() => paint()).observe(document.body, { childList: true, subtree: true })

/* ---------- Blatt von unten ---------- */

let sheetClose = null
let sheetVon = null
function openSheet(html, onOpen) {
  const sheet = $('#sheet')
  const scrim = $('#sheet-scrim')
  // (wer mit der Tastatur bedient, landet nach dem Schließen wieder dort, wo er war)
  if (sheet.hidden) sheetVon = document.activeElement
  sheet.innerHTML = `<div class="grip"></div>${html}`
  // (Vorlesehilfen nennen das Fenster nach seiner Überschrift)
  const titel = $('h2', sheet)
  if (titel) titel.id = 'sheet-titel'
  if (titel) sheet.setAttribute('aria-labelledby', 'sheet-titel')
  else sheet.removeAttribute('aria-labelledby')
  sheet.hidden = false
  scrim.hidden = false
  const close = () => {
    sheet.hidden = true
    scrim.hidden = true
    sheet.innerHTML = ''
    sheetClose = null
    // (nicht in ein Textfeld: am Handy spränge die Tastatur auf)
    if (sheetVon?.isConnected && !sheetVon.matches('input, textarea, body')) sheetVon.focus({ preventScroll: true })
    sheetVon = null
  }
  sheetClose = close
  scrim.onclick = close
  onOpen?.(sheet, close)
  // (am Handy nicht ins erste Feld: sonst springt gleich die Tastatur auf)
  $(matchMedia('(pointer: coarse)').matches ? 'button' : 'input, button', sheet)?.focus?.()
}
// „Mehr Einstellungen“ geht unter dem festen Knopf auf: so weit rollen, dass die ersten Felder zu sehen sind
$('#sheet').addEventListener(
  'toggle',
  (e) => {
    const sheet = $('#sheet')
    if (!e.target.open || !$('.sheet-foot', sheet)) return
    sheet.scrollTo({ top: sheet.scrollTop + e.target.getBoundingClientRect().top - sheet.getBoundingClientRect().top - 12, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' })
  },
  true,
)
function closeSheet() {
  sheetClose?.()
}
document.addEventListener('keydown', (e) => e.key === 'Escape' && closeSheet())
// Etwas ließ sich nicht speichern: bleibt oben auf der Seite stehen (eine kurze Meldung wäre zu schnell weg)
function stehen(main, text) {
  $('#steht', main)?.remove()
  main.insertAdjacentHTML('afterbegin', `<div id="steht" role="alert">${note(esc(text), true)}</div>`)
  $('#steht', main).scrollIntoView({ block: 'center' })
}
function confirmSheet(title, text, yes, onYes, danger = true) {
  openSheet(`<h2>${esc(title)}</h2>${[text].flat().map((t) => `<p class="help tight">${esc(t)}</p>`).join('')}
    <div class="btns"><button class="btn ${danger ? 'danger' : 'primary'}" id="c-yes">${esc(yes)}</button><button class="btn" id="c-no">Abbrechen</button></div>`, (s, close) => {
    $('#c-no', s).onclick = close
    $('#c-yes', s).onclick = async () => {
      close()
      await onYes()
    }
  })
}
function openPowerSheet() {
  openSheet(`<h2>Neu starten oder ausschalten</h2><p class="help tight">Die ganze Box. Was gerade läuft, merkt sie sich.</p>
    <div class="btns"><button class="btn primary" id="p-reboot">${icon('sync', 18)}Neu starten</button><button class="btn danger" id="p-off">${icon('power', 18)}Ausschalten</button></div>`, (s, close) => {
    $('#p-reboot', s).onclick = async () => {
      close()
      control({ action: 'reboot' }, 'Die Box startet neu …', 'info')
    }
    $('#p-off', s).onclick = async () => {
      close()
      control({ action: 'poweroff' }, 'Die Box geht aus.', 'info')
    }
  })
}

/* ---------- Anmeldung ---------- */

// Ohne Anmeldung geht nur Alltägliches: erklären, und von hier aus anmelden
function ersteAnmelden(text) {
  openSheet(`<h2>Bitte erst anmelden</h2><p class="help">${esc(text)}</p><div class="btns"><button class="btn primary" id="anmelden">Anmelden</button></div>`, (sheet) => {
    $('#anmelden', sheet).onclick = () => renderLogin()
  })
}

function renderLogin(message = '') {
  stopTimers()
  closeSheet()
  $('#shell').classList.add('no-nav')
  $('#tabbar').innerHTML = ''
  $('#sidebar').innerHTML = ''
  $('#topbar').innerHTML = `<div class="login-bar"><button class="icon-btn" id="manual-btn" aria-label="Handbuch">${icon('book')}</button><button class="icon-btn" id="theme-btn" aria-label="Hell oder dunkel">${icon(document.documentElement.dataset.theme === 'light' ? 'moon' : 'sun')}</button></div>`
  $('#theme-btn').onclick = toggleTheme
  // (ein Gast kann auch ohne Anmeldung zurück)
  if (app.guest) {
    $('.login-bar').insertAdjacentHTML('afterbegin', `<button class="icon-btn" id="gast-back" aria-label="Zurück">${icon('back')}</button>`)
    $('#gast-back').onclick = () => {
      $('#shell').classList.remove('no-nav')
      route()
    }
  }
  // (das Handbuch geht wie bei der MuPiBox auch ohne Anmeldung)
  $('#manual-btn').onclick = () => {
    $('#topbar').innerHTML = `<button class="icon-btn" id="back" aria-label="Zurück">${icon('back')}</button><div class="title">Handbuch</div>`
    $('#back').onclick = () => renderLogin(message)
    zeigeHandbuch($('#content'), { icon, esc })
  }
  $('#content').innerHTML = `<div class="login">
    <div class="logo"><img src="logo.svg" alt=""></div>
    <div class="login-head"><h1>ZePoBox</h1><p class="help">Die Eltern-App der Box</p></div>
    ${message ? `<p class="login-msg">${esc(message)}</p>` : ''}
    <form class="card" id="code-form"><ol class="help steps"><li>Am Display das WLAN-Zeichen 3 Sekunden halten.</li><li>„Eltern-App“ antippen.</li><li>QR-Code scannen oder den Code hier eingeben.</li></ol>
      <div class="field"><label for="code">Code vom Display</label>
      <div class="input-wrap"><input class="input mono" id="code" inputmode="numeric" autocomplete="one-time-code" maxlength="7" placeholder="123 456" required></div></div>
      <button class="btn primary block" type="submit">Mit Code anmelden</button></form>
    ${app.hasPassword ? `<form class="card" id="login-form"><div class="field"><label for="pw">Passwort</label>
      <div class="input-wrap"><input class="input" id="pw" type="password" autocomplete="current-password" required></div></div>
      <button class="btn block" type="submit">Mit Passwort anmelden</button></form>` : ''}
    </div>`
  $('#code-form').addEventListener('submit', async (e) => {
    e.preventDefault()
    const btn = $('#code-form button')
    btn.disabled = true
    const r = await api('/api/login/code', { method: 'POST', body: { code: $('#code').value } })
    btn.disabled = false
    if (!r.ok) return renderLogin(errText(r))
    loggedIn(r.body)
  })
  $('#login-form')?.addEventListener('submit', async (e) => {
    e.preventDefault()
    const btn = $('#login-form button')
    btn.disabled = true
    const r = await api('/api/login/password', { method: 'POST', body: { password: $('#pw').value } })
    btn.disabled = false
    if (!r.ok) return renderLogin(errText(r))
    loggedIn(r.body)
  })
}

async function loggedIn(body) {
  $('#shell').classList.remove('no-nav')
  app.csrf = body.csrf
  app.hasPassword = !!body.hasPassword
  app.guest = !!body.guest
  if (!PAGES[currentId()] || location.hash.startsWith('#login')) history.replaceState(null, '', '#/start')
  // Neue Box: gleich in den Assistenten
  if (currentId() === 'start') {
    const r = await api('/api/setup')
    if (r.ok && !r.body.done) history.replaceState(null, '', '#/einrichten')
  }
  route()
}

async function boot() {
  const back = /^#spotify-back\?(.{1,4000})$/.exec(location.hash)
  if (back) {
    sessionStorage.setItem('spBack', back[1])
    history.replaceState(null, '', '#/spotify')
  }
  const m = /^#login=([0-9a-f]{64})$/.exec(location.hash)
  if (m) {
    // (den Link sofort aus der Adresse nehmen: er gilt nur einmal)
    history.replaceState(null, '', '#/start')
    const r = await api('/api/login/link', { method: 'POST', body: { token: m[1] } })
    if (r.ok) {
      toast('Angemeldet')
      return loggedIn(r.body)
    }
    const s = await api('/api/session')
    app.hasPassword = !!s.body?.hasPassword
    if (s.body?.loggedIn) return loggedIn(s.body)
    return renderLogin(errText(r))
  }
  const s = await api('/api/session')
  if (!s.ok) {
    $('#content').innerHTML = `<div class="loading"><p>${WEG}</p><button class="btn primary" id="again">Nochmal</button></div>`
    $('#again').onclick = boot
    return
  }
  app.hasPassword = !!s.body.hasPassword
  if (s.body.loggedIn) loggedIn(s.body)
  else renderLogin(s.body.beschaedigt ? 'Bitte melde dich neu an. Die Datei mit den Anmeldungen war beschädigt. Hol dir dafür den Code am Display.' : '')
}

/* ---------- Start ---------- */

async function loadSnap() {
  const r = await api('/api/state', { timeout: 4000 })
  if (r.ok) app.snap = r.body
  // (erst beim zweiten Mal hintereinander gilt sie als weg: ein einzelner Aussetzer im WLAN ist keiner)
  app.fails = r.ok ? 0 : app.fails + 1
  return app.snap
}
const boxAway = () => app.fails >= 2

// „Ruhe sofort“: so viele Minuten noch
const quietLeft = (p) => Math.max(0, Math.ceil(((p?.block_until || 0) - Date.now() / 1000) / 60))
function nowCard(s) {
  if (!s.state) {
    return card('', `<div class="now-empty"><div class="mupi-circle"><img src="logo.svg" alt="" width="56" height="56"></div><b>Gerade läuft nichts</b>
      <small>Auf der Box ein Cover antippen oder unter „Bibliothek“ etwas abspielen.</small></div>
      <div class="btns"><button class="btn block" data-go="bibliothek">${icon('lib', 18)}Zur Bibliothek</button></div>`, 'now')
  }
  // („Ruhe sofort“: Die Box blendet noch aus)
  const fading = s.state === 'playing' && quietLeft(s.playtime) > 0
  const label = boxAway() ? 'Zuletzt' : fading ? 'Wird leiser …' : { playing: 'Läuft gerade', paused: 'Pause', loading: 'Verbinde …', idle: 'Zu Ende' }[s.state] || ''
  const progress = s.live
    ? ''
    : s.duration_ms > 0
      ? `<div class="now-progress"><div class="track"><i data-pct="${Math.min(100, (s.position_ms / s.duration_ms) * 100)}"></i></div>
         <div class="range-ends"><span>${fmtTime(s.position_ms)}</span><span>${fmtTime(s.duration_ms)}</span></div></div>`
      : ''
  return card('', `<div class="now-track"><div class="now-cover">${coverSrc(s.cover) ? `<img src="${esc(coverSrc(s.cover))}" alt="" referrerpolicy="no-referrer">` : icon('music', 36)}</div>
      <div class="now-text"><span class="now-label"><span class="dot"></span>${esc(label)}${s.live ? ' · Live' : ''}</span>
      <span class="now-title">${esc(s.album)}</span><span class="now-meta">${esc(s.track)}</span></div></div>
    ${progress}
    <div class="now-ctrl">
      <button class="cbtn" data-ctl="prev" aria-label="Voriger Titel">${icon('prev', 22)}</button>
      <button class="cbtn big" data-ctl="toggle" aria-label="${s.state === 'playing' ? 'Pause' : 'Weiter'}">${s.state === 'playing' ? pauseIcon : playIcon}</button>
      <button class="cbtn" data-ctl="next" aria-label="Nächster Titel">${icon('next', 22)}</button>
      <button class="cbtn" data-ctl="stop" aria-label="Stopp">${icon('stop', 22)}</button>
    </div>
    <div class="now-vol">${icon('vol', 20)}<div class="vol-wrap"><input type="range" id="vol" min="0" max="${s.volume_max}" step="5" value="${s.volume}" aria-label="Lautstärke"></div><b id="vol-out">${s.volume} %</b></div>`, 'now')
}
const playIcon = `<svg class="ic" width="30" height="30" viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5.2v13.6c0 .8.9 1.3 1.6.8l9.8-6.6c.6-.4.6-1.6 0-2L9.6 4.4C8.9 3.9 8 4.4 8 5.2z" fill="currentColor"/></svg>`
const pauseIcon = `<svg class="ic" width="30" height="30" viewBox="0 0 24 24" aria-hidden="true"><path d="M6.5 5h3v14h-3zM14.5 5h3v14h-3z" fill="currentColor"/></svg>`

function sleepCard(s) {
  const left = s.sleep_left
  return `<section class="card"><h2>Schlaftimer <small>in min</small></h2><p class="help">Danach wird die Musik leiser und die Box geht aus.</p>
    ${left ? `<p class="sleep-line"><b>Die Box geht in ${esc(mins(left))} aus.</b></p>` : ''}
    <div class="sleep-row">${[15, 30, 45, 60, 90].map((m) => `<button class="qbtn${left ? '' : ' blue'}" data-sleep="${m}" aria-label="${m} Minuten">${m}</button>`).join('')}</div>
    ${left ? `<div class="btns"><button class="btn" data-sleep="0">${icon('close', 18)}Stoppen</button></div>` : ''}</section>`
}

function wireNow(main) {
  for (const b of $$('[data-ctl]', main)) {
    b.onclick = async () => {
      await control({ action: b.dataset.ctl })
      setTimeout(refreshStart, 400)
    }
  }
  const vol = $('#vol', main)
  if (vol) {
    vol.onpointerdown = () => (volDragging = true)
    vol.oninput = () => {
      volDragging = true
      $('#vol-out').textContent = `${vol.value} %`
      vol.style.setProperty('--fill', `${(vol.value / vol.max) * 100}%`)
    }
    vol.onchange = async () => {
      // (losgelassen: die Seite darf wieder nachsehen, auch wenn der Regler den Fokus behält)
      volDragging = false
      // (nicht angekommen: der Regler zeigt wieder, was gilt)
      if (!(await control({ action: 'volume', value: Number(vol.value) }))) main.dataset.html = ''
    }
  }
  for (const b of $$('[data-sleep]', main)) {
    b.onclick = async () => {
      const m = Number(b.dataset.sleep)
      await control({ action: 'sleep', value: m }, m ? `Schlaftimer: ${m} Minuten` : 'Schlaftimer aus')
      setTimeout(refreshStart, 300)
    }
  }
}

const SPOTIFY_TEXT = {
  ready: 'verbunden',
  starting: 'startet …',
  nokey: 'noch nicht eingerichtet',
  notpaired: 'mit keinem Konto gekoppelt',
  offline: 'wartet auf das Internet',
  off: 'ausgeschaltet',
  broken: 'geht gerade nicht',
}

// Spielzeit auf der Startseite (wie die Kacheln „Heute gehört“ und „Ruhezeit“ im Fork); ein Tipp führt hin
function ptTiles(p) {
  if (!p) return ''
  const tiles = []
  if (p.limit_enabled) {
    const used = Math.floor(p.used_seconds / 60)
    const left = Math.ceil(p.remaining_seconds / 60)
    const pct = p.limit_minutes > 0 ? Math.min(100, (used / p.limit_minutes) * 100) : 100
    tiles.push(`<button class="tile-card" id="tile-spielzeit" data-go="spielzeit"><span class="tile-head">${icon('time', 16)}Heute gehört</span><span class="tile-val">${used} von ${p.limit_minutes} min</span>
      <span class="tile-bar" data-kind="${left <= 10 ? 'warn' : 'accent'}"><i data-pct="${pct}"></i></span></button>`)
  }
  if (p.quiet_enabled || p.block_source === 'override') {
    const val = p.block_source === 'override' ? (quietLeft(p) ? `noch ${quietLeft(p)} min` : 'gleich vorbei') : p.in_window ? (p.quiet_label || 'läuft') : p.next_window ? `ab ${p.next_window}` : 'heute keine'
    tiles.push(`<button class="tile-card" id="tile-quiet" data-go="spielzeit"><span class="tile-head">${icon('moon', 16)}Ruhezeit</span><span class="tile-val">${esc(val)}</span></button>`)
  }
  return tiles.length ? `<div class="tiles" id="child-tiles">${tiles.join('')}</div>` : ''
}

const day = (secs) => new Date(secs * 1000).toLocaleDateString('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' })
// Spotify lässt eine Anmeldung 180 Tage gelten. Verlängern kann die Box sie nicht, das muss ein Mensch tun
const LOGIN_TITLE = { soon: 'Spotify-Anmeldung läuft bald ab', urgent: 'Spotify-Anmeldung läuft in wenigen Tagen ab', refused: 'Spotify-Anmeldung abgelaufen' }
const loginText = (l) => (l.state === 'refused' ? 'Das automatische Holen von Spotify und die Playlists des Kindes stehen still. Bitte neu verbinden.' : `Sie gilt bis ${day(l.until)}. Einmal neu verbinden, dann hält sie wieder ein halbes Jahr.`)

// Bis wann, ohne zu rechnen: „heute, 23:40 Uhr“, „morgen, 1:15 Uhr“, „So., 27.12., 8:00 Uhr“ (auf die volle Minute
// aufgerundet, sonst wäre es kurz zu früh)
const whenText = (secs) => {
  const d = new Date(Math.ceil(secs / 60) * 60000)
  const days = Math.round((new Date(d).setHours(0, 0, 0, 0) - new Date().setHours(0, 0, 0, 0)) / 864e5)
  const tag = { '-1': 'gestern', 0: 'heute', 1: 'morgen' }[days] ?? d.toLocaleDateString('de-DE', { weekday: 'short', day: 'numeric', month: 'numeric' })
  return `${tag}, ${d.toLocaleTimeString('de-DE', { hour: 'numeric', minute: '2-digit' })} Uhr`
}
// Spotify nimmt eine Weile keine Anfragen an (wie „Spotify-Sperre“ im Fork)
// Ruht bei Spotify nur ein Teil: welcher und bis wann (leer: alles oder nichts)
const SP_RUHT = { suche: 'die Suche', kuenstler_alben: 'die Alben von Künstlern', playlists: 'die Playlists', rest: 'einzelne Alben und Podcasts' }
const spRuht = (pausen) => pausen.map((p) => `${SP_RUHT[p.was] || SP_RUHT.rest} bis ${whenText(p.bis)}`).join(', ')
const blockText = (until, pausen = []) => pausen.length ? `Bei Spotify ruht gerade nur ein Teil: ${spRuht(pausen)}. Diese Zeit gibt Spotify vor, danach geht es von selbst weiter. Alles andere geht.` : `Spotify nimmt bis ${whenText(until)} keine Anfragen an, weil es zu viele waren. Diese Zeit gibt Spotify vor, danach geht es von selbst weiter. Was auf der Box ist, spielt weiter.`

// (im privaten Modus mancher Browser geht das Merken nicht)
const remember = (key, value) => {
  try {
    localStorage.setItem(key, value)
  } catch {}
}
const remembered = (key) => {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}
// Gibt es eine neue Version? Höchstens alle sechs Stunden nachsehen
let newVersion = null
let versionAt = 0
async function checkVersion() {
  if (Date.now() - versionAt < 6 * 3600 * 1000) return
  versionAt = Date.now()
  const r = await api('/api/update')
  if (!r.ok || !r.body.reachable) versionAt = Date.now() - 5.5 * 3600 * 1000
  else newVersion = r.body.available && !r.body.broken && !r.body.left && !r.body.testmodus ? r.body : null
  const sys = await api('/api/system-update')
  systemStand = sys.ok && !(r.ok && r.body.testmodus) ? sys.body : null
}
// Sicherheits-Updates des Betriebssystems: ab 30 Tagen (oder noch nie) steht es wie eine neue Version auf der Startseite
let systemStand = null
const systemAlt = (s) => !s.erfolg || Date.now() / 1000 - s.erfolg > 30 * 86400
const systemTag = (s) => new Date(s.erfolg * 1000).toLocaleDateString('de-DE', { day: 'numeric', month: 'long', year: 'numeric' })
function systemNotice() {
  const s = systemStand
  if (!s || !systemAlt(s) || s.wartet || s.zustand === 'laeuft' || remembered('zb-system-weg') === String(s.erfolg || 0)) return ''
  const text = s.erfolg ? `Zuletzt geholt am ${systemTag(s)}.` : 'Noch nie geholt.'
  return `<div class="you-row">${youRow('updates', 'sync', 'Sicherheits-Updates', text)}<button class="notice-x" id="sys-close" aria-label="Hinweis schließen">${icon('close', 18)}</button></div>`
}
function updateNotice() {
  const v = newVersion
  if (!v || remembered('zb-update-weg') === v.latest) return systemNotice()
  return `<div class="you-row">${youRow('updates', 'sync', 'Neue Version', `${vomTag(v.published)}Dauert 5 bis 15 Minuten.`)}<button class="notice-x" id="up-close" aria-label="Hinweis schließen">${icon('close', 18)}</button></div>`
}

let startBusy = false
// Der Lautstärke-Regler wird gerade bewegt (zwischen Berühren und Loslassen)
let volDragging = false
// (nur angetippt, ohne zu verschieben, kommt kein „change“; abgebrochene Berührung beim Wischen ebenso: auch dann
// darf die Startseite wieder nachsehen, sonst friert sie ein)
for (const ende of ['pointerup', 'pointercancel']) addEventListener(ende, () => (volDragging = false), true)
async function refreshStart() {
  const main = $('#content')
  if (currentId() !== 'start' || startBusy) return
  // (nicht neu zeichnen, während der Lautstärke-Regler bewegt wird)
  if (volDragging) return
  startBusy = true
  const s = await loadSnap()
  startBusy = false
  if (!app.csrf || currentId() !== 'start') return
  // (noch nie etwas von der Box gehört: es gibt nichts zu zeigen)
  if (!s) return void (main.innerHTML = awayCard())
  const away = boxAway()
  const zeilen = away ? '' : forYou(s)
  const html = `${away ? awayCard() : blocker(s)}<div class="stack two">
    ${nowCard(s)}
    ${ptTiles(s.playtime)}
    ${quickCard(s)}
    ${sleepCard(s)}
    ${zeilen ? card('Für dich', `<div class="navlist" id="for-you">${zeilen}</div>`, 'nav-card') : ''}
    ${boxTiles(s)}
    ${card('', `<div class="navlist">${navRow('handbuch')}</div>`, 'nav-card')}</div>`
  // (nur bei einer Änderung neu: sonst ginge ein Tipp ins Leere, wenn der Knopf gerade ersetzt wird)
  if (main.dataset.html === html || pressing) return
  main.dataset.html = html
  main.innerHTML = html
  renderChrome('start')
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  for (const el of $$('[data-schaden]', main))
    el.onclick = () => {
      for (const was of el.dataset.schaden.split(' ')) api('/api/schaden', { method: 'POST', body: { was } })
      go(el.dataset.go)
    }
  $('#sys-close', main)?.addEventListener('click', () => {
    remember('zb-system-weg', String(systemStand.erfolg || 0))
    refreshStart()
  })
  $('#up-close', main)?.addEventListener('click', () => {
    remember('zb-update-weg', newVersion.latest)
    main.dataset.html = ''
    refreshStart()
  })
  if (away) return lockStart(main)
  wireNow(main)
  wireQuick(main)
}

/* Startseite: zuerst, was die Box am Spielen hindert (nur das Wichtigste), dann Musik, Kind, Technik. */

const awayCard = () => `<div class="note warn" id="away" role="status">${icon('info', 18)}<span>${WEG}</span></div>`
// Solange die Box weg ist, geht hier nichts: Ein Tipp sagt es, statt ins Leere zu gehen
function lockStart(main) {
  for (const el of $$('[data-ctl], [data-sleep], #q-bonus, #q-quiet, #q-say', main)) {
    el.setAttribute('aria-disabled', 'true')
    el.onclick = () => toast(WEG, 'info')
  }
  const vol = $('#vol', main)
  if (vol) vol.disabled = true
}

// (einen Schlüssel hat die Box dann schon, sonst hieße es „noch nicht eingerichtet“)
const OHNE_INTERNET = 'Spotify verbindet sich danach von selbst.'
const noticeCard = (page, ic, title, text) =>
  `<button class="notice-body notice" id="blocker" data-go="${page}">${icon(ic, 20)}<span class="lbl"><b>${esc(title)}</b><small>${esc(text)}</small></span><span class="chev">${icon('chevron', 18)}</span></button>`
function blocker(s) {
  if (s.schaden?.includes('spielzeit')) return noticeCard('spielzeit', 'time', 'Spielzeit einstellen', 'Die Regeln für die Spielzeit sind beschädigt. Gerade gilt keine Begrenzung. Bitte stelle sie neu ein.')
  if (limitReached(s.playtime)) return unlockCard(s)
  if (s.setup) return noticeCard('einrichten', 'check', 'Einrichtung fortsetzen', 'Noch ein paar Schritte, dann ist die Box bereit.')
  if (s.spotify === 'offline') return noticeCard('wlan', 'info', 'Die Box hat kein Internet', OHNE_INTERNET)
  if (!['ready', 'off', 'starting'].includes(s.spotify)) return noticeCard('spotify', 'music', `Spotify: ${SPOTIFY_TEXT[s.spotify] || s.spotify}`, 'Ansehen und einrichten.')
  if (!s.items) return noticeCard('inhalte', 'bulb', 'Noch keine Hörspiele auf der Box', 'So kommen Hörspiele, Musik und Radio drauf.')
  return ''
}

// Was auf die Eltern wartet, aber nichts aufhält: je eine Zeile
const youRow = (page, ic, title, text) =>
  `<button class="navrow" data-go="${page}"><span class="tile">${icon(ic, 18)}</span><span class="lbl"><b>${esc(title)}</b><small>${esc(text)}</small></span><span class="chev">${icon('chevron', 18)}</span></button>`
// Beschädigte Dateien (SD-Karte): einmal sagen, angetippt ist es weg. Verlorene Spielzeit-Regeln stehen ganz oben
// (blocker), bis neue gespeichert sind oder jemand auf ihrer Seite „So lassen“ wählt
const kopieText = (was) => `Eine Datei war beschädigt. Die Box nutzt jetzt einen früheren Stand. Bitte prüfe kurz, ob ${was}. Passiert das öfter, ist vielleicht die Speicherkarte defekt.`
const SCHADEN = {
  'bibliothek-kopie': ['inhalte', 'shield', 'Bibliothek aus der Sicherungskopie', kopieText('die Bibliothek noch stimmt')],
  bibliothek: ['backup', 'shield', 'Bibliothek verloren', 'Die Datei war beschädigt, und es gab keine Kopie. Hast du ein Backup, kannst du es einspielen.'],
  // (beide zugleich: ein Hinweis für beide)
  'bibliothek-kopie abos-kopie': ['inhalte', 'shield', 'Bibliothek und Abos aus der Sicherungskopie', kopieText('die Bibliothek und die Abos noch stimmen')],
  'abos-kopie': ['spotify', 'shield', 'Spotify-Abos aus der Sicherungskopie', kopieText('die Abos noch stimmen')],
  abos: ['spotify', 'shield', 'Spotify-Abos verloren', 'Neues von Spotify kommt gerade nicht. Die Liste deiner Abos ist beschädigt. Deine Einträge bleiben auf der Box.'],
  'spielzeit-kopie': ['spielzeit', 'time', 'Spielzeit aus der Sicherungskopie', kopieText('die Spielzeit noch stimmt')],
  zaehler: ['spielzeit', 'time', 'Spielzeit zählt heute neu', 'Die Box weiß nicht mehr, wie viel heute schon gehört wurde. Die Spielzeit zählt ab jetzt neu.'],
  'einstellungen-kopie': ['zustand', 'shield', 'Einstellungen aus der Sicherungskopie', kopieText('die Einstellungen noch stimmen')],
  anmeldung: ['passwort', 'shield', 'Anmeldung zurückgesetzt', 'Die Datei mit den Anmeldungen war beschädigt. Bitte lege dein Passwort neu fest.'],
  einstellungen: ['backup', 'shield', 'Einstellungen verloren', 'Die Datei war beschädigt. Es gelten die Werte ab Werk, auch bei der Lautstärke. Hast du ein Backup, kannst du es einspielen. Es ersetzt auch die Einträge.'],
  hoerstaende: ['zustand', 'shield', 'Hörstände verloren', 'Die Datei war beschädigt. Hörspiele und Podcasts beginnen einmal von vorn, danach merkt sich die Box die Stellen wieder. Passiert das öfter, ist vielleicht die Speicherkarte defekt.'],
}
const schadenRow = (was) => (SCHADEN[was] ? youRow(...SCHADEN[was]).replace('<button ', `<button data-schaden="${was}" `) : '')
function schadenRows(alle) {
  const beide = ['bibliothek-kopie', 'abos-kopie']
  if (!beide.every((x) => alle.includes(x))) return alle.map(schadenRow)
  return [schadenRow(beide.join(' ')), ...alle.filter((x) => !beide.includes(x)).map(schadenRow)]
}
// Gilt, steht aber nicht auf der Karte: bis es klappt oder jemand den Hinweis antippt
const UNGESPEICHERT = { wunsch: ['wuensche', 'Wunsch nicht gespeichert'], entscheidung: ['wuensche', 'Entscheidung nicht gespeichert'], zurueck: ['wuensche', 'Nicht gespeichert'], aufraeumen: ['wuensche', 'Nicht gespeichert'], reihenfolge: ['zustand', 'Reihenfolge nicht gespeichert'] }
const ungespeichertRow = ({ was, text }) => {
  const [page, title] = UNGESPEICHERT[was] || ['zustand', 'Nicht gespeichert']
  return youRow(page, 'shield', title, text).replace('<button ', `<button data-schaden="${esc(was)}" `)
}
function forYou(s) {
  return [
    ...schadenRows(s.schaden || []),
    ...(s.nicht_gespeichert || []).map(ungespeichertRow),
    s.wishes_open ? youRow('wuensche', 'bulb', s.wishes_open === 1 ? 'Ein Wunsch wartet' : `${s.wishes_open} Wünsche warten`, 'Ansehen und freigeben') : '',
    s.spotify_pausen?.length ? youRow('spotify', 'time', 'Spotify macht zum Teil Pause', `Es ruht: ${spRuht(s.spotify_pausen)}. Alles andere geht.`) : s.spotify_blocked_until ? youRow('spotify', 'time', `Spotify macht Pause bis ${whenText(s.spotify_blocked_until)}`, 'So lange keine Suche und nichts Neues. Was auf der Box ist, spielt weiter.') : '',
    s.spotify_login ? youRow('spotify', 'music', LOGIN_TITLE[s.spotify_login.state] || '', loginText(s.spotify_login)) : '',
    updateNotice(),
    !s.setup && !s.diagnose_gefragt ? youRow('zustand', 'pulse', 'Anonyme Fehlerberichte', 'Ansehen und ja oder nein sagen') : '',
    s.tls_warning ? youRow('https', 'shield', 'Zertifikat', s.tls_warning) : '',
  ].join('')
}

function boxTiles(s) {
  const tile = (id, page, ic, title, value, cls = '') =>
    `<button class="tile-card" id="${id}" data-go="${page}"><span class="tile-head">${icon(ic, 16)}${title}</span><span class="tile-val ${cls}">${value}</span></button>`
  const akku = s.headphones && s.headphones_battery != null ? ` <small class="${s.headphones_battery <= 20 ? 'bt-low' : 'help'}">${s.headphones_battery}\u00a0%</small>` : ''
  return `<div class="tiles" id="box-tiles">
      ${tile('tile-wlan', 'wlan', 'wifi', 'WLAN', esc(s.ssid || 'nicht verbunden'), 'two')}
      ${tile('tile-spotify', 'spotify', 'music', 'Spotify', esc(SPOTIFY_TEXT[s.spotify] || s.spotify), 'two')}
      ${tile('tile-phones', 'bluetooth', 'phones', 'Hören mit', `${esc(s.headphones || 'Lautsprecher')}${akku}`, 'two')}
      ${tile('tile-vol', 'lautstaerke', 'vol', 'Lautstärke', `${s.volume} % <small class="help">(max. ${s.volume_max} %)</small>`)}
    </div>`
}

// Tageslimit aufgebraucht: nur eine Frage, die immer wirkt (gibt für so lange frei, wie „Sperren aufheben“)
const limitReached = (p) => p?.state === 'blocked' && p.block_source === 'playtime'
function unlockCard(s) {
  if (!limitReached(s.playtime)) return ''
  return `<section class="card unlock" id="unlock"><h2>Für heute ist Schluss</h2><p class="help">Das Tageslimit ist aufgebraucht. Weiter hören lassen?</p>
    <div class="btns">${[15, 30, 60].map((m) => `<button class="btn primary" data-unlock="${m}">${m} min</button>`).join('')}</div></section>`
}

// Sofort-Aktionen wie auf der Startseite des Forks: +15 min, Ruhe sofort (bzw. beenden), Durchsage
function quickCard(s) {
  const p = s.playtime || {}
  const now = Date.now() / 1000
  const quiet = p.block_until > now
  // (+15 min nur mit Tageslimit, wie die MuPiBox: ohne Limit gäbe es nichts zu verlängern; ist es aufgebraucht,
  // fragt oben „Weiter hören lassen?“)
  const bonus = p.limit_enabled && !limitReached(p) ? `<button class="btn" id="q-bonus">${icon('time', 18)}+15 min</button>` : ''
  return card(
    'Sofort-Aktionen',
    `<div class="btns">${bonus}
      <button class="btn" id="q-quiet" data-on="${quiet ? 1 : 0}">${icon('moon', 18)}${quiet ? 'Ruhe beenden' : 'Ruhe sofort'}</button>
      <button class="btn" id="q-say">${icon('say', 18)}Durchsage</button></div>`,
  )
}

// „Ruhe sofort“: wie lange? Wie weit es bis 7 Uhr ist, sagt die Box (ihre Uhr gilt, nicht die des Handys)
async function quietSheet(act) {
  const r = await api('/api/playtime')
  const morgen = r.ok ? r.body.morgen : null
  const wahl = [[30, '30 Minuten', 'Ruhe für 30 Minuten'], [60, '1 Stunde', 'Ruhe für eine Stunde']]
  if (morgen) wahl.push([morgen.minuten, `Bis ${morgen.heute ? 'heute' : 'morgen'} früh (7 Uhr)`, 'Ruhe bis 7 Uhr früh'])
  openSheet(
    `<h2>Ruhe sofort</h2><p class="help tight">Die Musik wird leiser und stoppt nach etwa 20 Sekunden. Danach spielt die Box so lange nichts.</p>
    <div class="wirkung">${wahl.map(([, name], i) => `<button class="btn primary" data-ruhe="${i}">${esc(name)}</button>`).join('')}<button class="btn" data-close>Abbrechen</button></div>`,
    (sheet, close) => {
      $('[data-close]', sheet).onclick = close
      for (const b of $$('[data-ruhe]', sheet))
        b.onclick = () => {
          const [minuten, , meldung] = wahl[Number(b.dataset.ruhe)]
          close()
          act('quiet', minuten, meldung)
        }
    },
  )
}

function wireQuick(main) {
  const act = async (action, minutes, okText) => {
    const r = await api('/api/playtime/action', { method: 'POST', body: { action, minutes } })
    toast(r.ok ? okText : errText(r), r.ok ? 'ok' : 'info')
    main.dataset.html = ''
    refreshStart()
  }
  const bonus = $('#q-bonus', main)
  if (bonus) bonus.onclick = () => act('bonus', 15, '15 Minuten mehr für heute')
  for (const b of $$('[data-unlock]', main)) b.onclick = () => act('allow', Number(b.dataset.unlock), `Die Box spielt jetzt ${b.dataset.unlock} Minuten weiter`)
  const quiet = $('#q-quiet', main)
  if (quiet)
    quiet.onclick = () =>
      quiet.dataset.on === '1'
        ? act('clear', 0, 'Ruhe beendet')
        : quietSheet(act)
  const say = $('#q-say', main)
  if (say)
    say.onclick = async () => {
      const templates = (await loadSettings().catch(() => null))?.speech?.templates || []
      openSheet(
        `<h2>Durchsage</h2><p class="help tight">Die Box sagt den Text laut (z. B. „Abendessen ist fertig!“).</p>
        <div class="field"><label for="say-text">Text</label><textarea class="input say" id="say-text" maxlength="300" rows="3"></textarea></div>
        ${templates.length ? `<div class="pills">${templates.map((x, i) => `<button type="button" data-tpl="${i}">${esc(x)}</button>`).join('')}</div>` : ''}
        <div class="btns"><button class="btn primary" id="say-go">Sagen</button></div>`,
        (sheet, close) => {
          for (const b of $$('[data-tpl]', sheet)) b.onclick = () => ($('#say-text', sheet).value = templates[Number(b.dataset.tpl)])
          $('#say-go', sheet).onclick = async () => {
            const r = await api('/api/announce', { method: 'POST', body: { text: $('#say-text', sheet).value } })
            if (!r.ok) return toast(errText(r), 'info')
            close()
            toast('Die Box sagt es gleich')
          }
        },
      )
    }
}

async function pageStart() {
  await refreshStart()
  checkVersion().then(refreshStart)
  every(3000, refreshStart)
}

/* ---------- Spielzeit (wie im Fork: Ring „Heute“, Sofort-Aktionen, Schlaftimer, Tageslimits, Ruhezeiten) ---------- */

const DAY_SHORT = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So']
const DAY_LONG = ['Montag', 'Dienstag', 'Mittwoch', 'Donnerstag', 'Freitag', 'Samstag', 'Sonntag']
const GRACE = [
  ['stop', 'Sofort stoppen'],
  ['track', 'Titel zu Ende spielen'],
  ['album', 'Album zu Ende spielen'],
]
const GRACE_MAX = [5, 10, 15, 20, 30, 45, 60, 90, 120, 180]
const graceMaxText = (m) => (m < 60 ? `${m} min` : m % 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m / 60} h`)
const hhmmOf = (secs) => new Date(secs * 1000).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' })
const pt = { rules: null, status: null, capMin: 30, capOther: false }

async function loadPlaytime() {
  const r = await api('/api/playtime')
  if (!r.ok) throw new Error(errText(r))
  pt.rules = r.body.rules
  pt.status = r.body.status
}

// Was sich von `alt` zu `neu` geändert hat; in Listen gleicher Länge nur die geänderten Stellen ({"1": 33}), damit
// zwei Handys verschiedene Tage ändern können, ohne sich zu überschreiben (die Box arbeitet es ein)
function aenderung(alt, neu) {
  if (JSON.stringify(alt) === JSON.stringify(neu)) return undefined
  const liste = Array.isArray(alt) && Array.isArray(neu)
  if (liste ? alt.length !== neu.length : !(alt && neu && typeof alt === 'object' && typeof neu === 'object' && !Array.isArray(alt) && !Array.isArray(neu))) return neu
  const out = {}
  for (const k of Object.keys(neu)) {
    const d = aenderung(alt[k], neu[k])
    if (d !== undefined) out[k] = d
  }
  return out
}

// Der Hinweis auf verlorene Regeln hat sich erledigt
function spielzeitDa() {
  if (app.snap?.schaden) app.snap.schaden = app.snap.schaden.filter((x) => x !== 'spielzeit')
  $('#pt-schaden')?.remove()
}
async function savePlaytime(rules, okText) {
  const r = await api('/api/playtime', { method: 'PUT', body: aenderung(pt.rules, rules) ?? {} })
  if (!r.ok) {
    toast(errText(r), 'info')
    return false
  }
  if (r.body?.status) pt.status = r.body.status
  spielzeitDa()
  // (der Stand der Box: darin auch, was ein anderes Handy inzwischen geändert hat)
  await loadPlaytime().catch(() => (pt.rules = rules))
  toast(okText)
  return true
}

// der Ring von heute: Minuten übrig vom Limit, und was die Box gerade sonst anhält
function drawRing(hero, s) {
  const st = pt.status || {}
  const now = Date.now() / 1000
  const limited = !!st.limit_enabled
  const used = Math.floor((st.used_seconds || 0) / 60)
  const left = limited ? Math.ceil((st.remaining_seconds || 0) / 60) : null
  const pct = limited ? (st.limit_minutes > 0 ? Math.min(1, used / st.limit_minutes) : 1) : 0
  const blocked = st.state === 'blocked' && st.block_source === 'playtime'
  const kind = blocked ? 'danger' : limited && left <= 10 ? 'warn' : 'accent'
  const r = 54
  const len = 2 * Math.PI * r
  const chips = []
  if (st.block_until > now) chips.push(['danger', `Ruhe sofort bis ${hhmmOf(st.block_until)}`])
  else if (st.allow_until > now) chips.push(['ok', `Sperren aufgehoben bis ${hhmmOf(st.allow_until)}`])
  if (st.quiet_enabled && st.in_window) chips.push(['warn', `Ruhezeit${st.quiet_label ? ` · ${st.quiet_label}` : ''}`])
  else if (st.quiet_enabled && st.next_window) chips.push(['', `Ruhezeit ab ${st.next_window}`])
  if (st.state === 'grace') chips.push(['warn', 'Läuft noch zu Ende'])
  if (s?.sleep_left) chips.push(['', `Schlaftimer: noch ${Math.ceil(s.sleep_left / 60)} min`])
  const override = st.block_until > now || st.allow_until > now
  const html = `<div class="ring-wrap">
      <svg class="ring" viewBox="0 0 128 128" aria-hidden="true"><circle cx="64" cy="64" r="${r}" class="ring-bg"/>
        <circle cx="64" cy="64" r="${r}" class="ring-fg" data-kind="${kind}" stroke-dasharray="${len}" stroke-dashoffset="${len * (1 - pct)}"/></svg>
      <div class="ring-text">${limited ? `<b>${left}</b><small>min übrig</small>` : `<b>${used}</b><small>min gehört</small>`}</div>
    </div>
    <div class="ring-side"><h2>Heute</h2>
      <p class="ring-line">${limited ? `${used} von ${st.limit_minutes} min gehört${blocked ? ' – aufgebraucht' : ''}` : 'Kein Tageslimit aktiv'}</p>
      <div class="chips">${chips.map(([k, t]) => `<span class="chip${k ? ` ${k}` : ''}">${esc(t)}</span>`).join('')}</div>
      ${override ? `<button class="btn sm" id="ov-clear">${st.block_until > now ? 'Ruhe beenden' : 'Aufhebung beenden'}</button>` : ''}
    </div>`
  // (nur bei einer Änderung neu: sonst ginge ein Tipp ins Leere, wenn der Knopf gerade ersetzt wird)
  if (hero.dataset.html === html || pressing) return
  hero.dataset.html = html
  hero.innerHTML = html
  const clear = $('#ov-clear', hero)
  if (clear) clear.onclick = () => ptAction('clear', 0, 'Beendet – es gelten wieder die normalen Zeiten')
}

async function ptAction(action, minutes, okText) {
  const r = await api('/api/playtime/action', { method: 'POST', body: { action, minutes } })
  toast(r.ok ? okText : errText(r), r.ok ? 'ok' : 'info')
  if (r.ok && r.body?.status) pt.status = r.body.status
  refreshPlaytime()
}

// Sofort-Aktionen: erst die Dauer, dann nennt jeder Knopf, was er tut
const CAP_MIN = [15, 30, 60, 120]
function capCard(l) {
  const other = pt.capOther || !CAP_MIN.includes(pt.capMin)
  const tun = (id, wirkung, satz) =>
    `<div><button class="btn" id="${id}"><span data-cap>${pt.capMin} min</span> ${wirkung}</button><small>${satz}</small></div>`
  return card(
    'Sofort-Aktionen',
    `<div class="field cap-seg"><label>Für wie lange</label>${mehr.seg('cap-seg', [...CAP_MIN.map((m) => [m, `${m} min`]), [0, 'Andere']], other ? 0 : pt.capMin)}</div>
    <div class="field" id="cap-other" ${other ? '' : 'hidden'}><label for="cap-min">Minuten (1–1440)</label><div class="input-wrap"><input class="input has-unit" id="cap-min" type="number" inputmode="numeric" min="1" max="1440" value="${pt.capMin}"><span class="unit">min</span></div></div>
    <div class="wirkung">${l.enabled ? tun('pt-bonus', 'länger hören', 'Verlängert das Tageslimit für heute.') : ''}
      ${tun('pt-allow', 'ohne Sperre', 'Spielt trotz Limit und Ruhezeit.')}
      ${tun('pt-quiet', 'Pause', 'Die Box spielt so lange nichts.')}</div>`,
  )
}

function wireCap(main) {
  const zeigen = (m) => {
    pt.capMin = m
    for (const el of $$('[data-cap]', main)) el.textContent = `${m} min`
  }
  const feld = $('#cap-min', main)
  mehr.onSeg(main, 'cap-seg', (v) => {
    pt.capOther = Number(v) === 0
    $('#cap-other', main).hidden = !pt.capOther
    if (pt.capOther) feld.value = pt.capMin
    else zeigen(Number(v))
  })
  feld.oninput = () => {
    const m = ganzeZahl(feld.value, 1, 1440)
    if (m) zeigen(m)
  }
  const wire = (id, tun) => {
    const b = $(`#${id}`, main)
    if (!b) return
    b.onclick = () => {
      // (steht im Feld gerade nichts Gültiges, gilt nicht heimlich die Zahl davor)
      const m = $('#cap-other', main).hidden ? pt.capMin : ganzeZahl(feld.value, 1, 1440)
      if (!m) return toast('Bitte 1 bis 1440 Minuten eintragen', 'info')
      tun(m)
    }
  }
  wire('pt-bonus', (m) => ptAction('bonus', m, `${m} Minuten mehr für heute`))
  wire('pt-allow', (m) => ptAction('allow', m, `${m} Minuten ohne Sperre`))
  wire('pt-quiet', (m) =>
    confirmSheet(`${m} min Pause`, `Die Musik wird leiser und stoppt nach etwa 20 Sekunden. Danach spielt die Box ${m} Minuten lang nichts.`, `${m} min Pause`, () => ptAction('quiet', m, `${m} Minuten Pause`), false),
  )
}

const selectField = (key, label, text, help = '') =>
  `<div class="field"><label>${esc(label)}</label><button class="input select-btn" data-select="${key}"><span>${esc(text)}</span>${icon('chevron', 18)}</button>${help ? `<small>${esc(help)}</small>` : ''}</div>`
const toggle = (key, label, on) => `<label class="switch"><input type="checkbox" data-toggle="${key}" ${on ? 'checked' : ''} aria-label="${esc(label)}"><span></span></label>`
const toggleRow = (key, label, on) => `<div class="row"><span class="lbl"><b>${esc(label)}</b></span>${toggle(key, label, on)}</div>`
// Karte mit dem Schalter in der Überschrift
const toggleCard = (key, label, on, body) => `<section class="card" data-card="${key}"><div class="card-head"><h2>${esc(label)}</h2>${toggle(key, label, on)}</div>${body}</section>`
// Seltenes zugeklappt; bleibt offen, wenn die Seite nach dem Speichern neu gezeichnet wird
const moreOpen = new Set()
const moreFold = (key, body) => `<details class="fold" data-fold="${key}" ${moreOpen.has(key) ? 'open' : ''}><summary>Mehr</summary>${body}</details>`
const wireFolds = (root) => {
  for (const d of $$('[data-fold]', root)) d.ontoggle = () => (d.open ? moreOpen.add(d.dataset.fold) : moreOpen.delete(d.dataset.fold))
}

// Auswahl in einem Blatt (wie openSelect im Fork)
function openOptions(label, options, current, onPick) {
  openSheet(
    `<h2>${esc(label)}</h2><div class="opts" role="listbox">${options
      .map(([v, t]) => `<button class="opt" role="option" aria-selected="${v === current}" data-v="${esc(String(v))}"><span>${esc(t)}</span>${v === current ? icon('check', 18) : ''}</button>`)
      .join('')}</div>`,
    (sheet, close) => {
      for (const b of $$('.opt', sheet)) {
        b.onclick = () => {
          close()
          const v = options.find(([x]) => String(x) === b.dataset.v)?.[0]
          if (v !== undefined && v !== current) onPick(v)
        }
      }
    },
  )
}

// Minuten eines Tages, kurz: „45 min“, „1:30 h“, „2 h“; 0: „aus“
const dayText = (m) => (m === 0 ? 'aus' : m < 60 ? `${m} min` : m % 60 ? `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')} h` : `${m / 60} h`)
function renderDays(rules) {
  const today = (new Date().getDay() + 6) % 7
  const vals = rules.limit.minutes
  const max = Math.max(60, ...vals)
  return `<div class="days">${DAY_SHORT.map(
    (n, i) => `<button class="day${i === today ? ' today' : ''}" data-day="${i}" aria-label="${DAY_LONG[i]}: ${vals[i]} Minuten"><span class="col"><i data-hpct="${(vals[i] / max) * 100}"></i></span><b>${n}</b><span class="val">${dayText(vals[i])}</span></button>`,
  ).join('')}</div>`
}

// Ganze Zahl aus einem Eingabefeld, sonst null (leer, Komma, Minus, außerhalb der Grenzen)
function ganzeZahl(text, min, max) {
  const t = String(text ?? '').trim()
  if (!/^\d+$/.test(t)) return null
  const v = Number(t)
  return v >= min && v <= max ? v : null
}

function openDay(i, main) {
  openSheet(
    `<h2>${DAY_LONG[i]}</h2><div class="field"><label for="day-min">Minuten (0 = gesperrt)</label>
      <div class="input-wrap"><input class="input has-unit" id="day-min" type="number" inputmode="numeric" min="0" max="1440" value="${pt.rules.limit.minutes[i]}"><span class="unit">min</span></div></div>
     <div class="btns"><button class="btn" data-close>Abbrechen</button><button class="btn primary" data-ok>Übernehmen</button></div>`,
    (sheet, close) => {
      $('[data-close]', sheet).onclick = close
      $('[data-ok]', sheet).onclick = async () => {
        // (ein leeres Feld oder „-30“ darf den Tag nicht still sperren; eine eingetippte 0 schon)
        const v = ganzeZahl($('#day-min', sheet).value, 0, 1440)
        if (v === null) return toast('Bitte eine Zahl von 0 bis 1440 eingeben.', 'info')
        close()
        const rules = structuredClone(pt.rules)
        rules.limit.minutes[i] = v
        if (await savePlaytime(rules, `${DAY_LONG[i]}: ${v === 0 ? 'gesperrt' : `${v} min`}`)) drawPlaytime(main)
      }
    },
  )
}

// Ein Wert für mehrere Tage: Tage antippen, dann in einem Schritt speichern
const TAGE_WAHL = [['Mo–Fr', [0, 1, 2, 3, 4]], ['Sa/So', [5, 6]], ['Alle', [0, 1, 2, 3, 4, 5, 6]]]
function openDays(main) {
  openSheet(
    `<h2>Mehrere Tage auf einmal</h2><div class="field"><label>Für welche Tage</label>
      <div class="tage" role="group" aria-label="Tage">${DAY_SHORT.map((n, i) => `<button type="button" data-tag="${i}" aria-pressed="false" aria-label="${DAY_LONG[i]}">${n}</button>`).join('')}</div>
      <div class="btns">${TAGE_WAHL.map(([n], i) => `<button type="button" class="btn sm" data-tage="${i}">${n}</button>`).join('')}</div></div>
     <div class="field"><label for="days-min">Minuten (0 = gesperrt)</label>
      <div class="input-wrap"><input class="input has-unit" id="days-min" type="number" inputmode="numeric" min="0" max="1440"><span class="unit">min</span></div><small>Die anderen Tage bleiben, wie sie sind.</small></div>
     <div class="btns"><button class="btn" data-close>Abbrechen</button><button class="btn primary" data-ok>Übernehmen</button></div>`,
    (sheet, close) => {
      const tage = $$('[data-tag]', sheet)
      const an = (b, ja) => b.setAttribute('aria-pressed', String(ja))
      for (const b of tage) b.onclick = () => an(b, b.getAttribute('aria-pressed') !== 'true')
      for (const b of $$('[data-tage]', sheet)) b.onclick = () => tage.forEach((x, i) => an(x, TAGE_WAHL[Number(b.dataset.tage)][1].includes(i)))
      $('[data-close]', sheet).onclick = close
      $('[data-ok]', sheet).onclick = async () => {
        const wahl = tage.flatMap((b, i) => (b.getAttribute('aria-pressed') === 'true' ? [i] : []))
        if (!wahl.length) return toast('Bitte mindestens einen Tag antippen.', 'info')
        const v = ganzeZahl($('#days-min', sheet).value, 0, 1440)
        if (v === null) return toast('Bitte eine Zahl von 0 bis 1440 eingeben.', 'info')
        close()
        const rules = structuredClone(pt.rules)
        for (const i of wahl) rules.limit.minutes[i] = v
        if (await savePlaytime(rules, `${wahl.map((i) => DAY_SHORT[i]).join(', ')}: ${v === 0 ? 'gesperrt' : `${v} min`}`)) drawPlaytime(main)
      }
    },
  )
}

// Ruhezeiten: ein Eintrag für gleiche Zeit und Bezeichnung an mehreren Tagen
function quietRules() {
  const map = new Map()
  pt.rules.quiet.schedule.forEach((day, i) => {
    for (const w of day) {
      const key = `${w.from}|${w.to}|${w.label || ''}`
      if (!map.has(key)) map.set(key, { from: w.from, to: w.to, label: w.label || '', days: [] })
      map.get(key).days.push(i)
    }
  })
  return [...map.values()].sort((a, b) => a.days[0] - b.days[0] || a.from.localeCompare(b.from))
}

// "Mo–Fr", "Sa, So", "Täglich"
function dayRange(days) {
  if (days.length === 7) return 'Täglich'
  const runs = []
  for (const d of days) {
    const last = runs.at(-1)
    if (last && d === last[1] + 1) last[1] = d
    else runs.push([d, d])
  }
  return runs.map(([a, b]) => (a === b ? DAY_SHORT[a] : b === a + 1 ? `${DAY_SHORT[a]}, ${DAY_SHORT[b]}` : `${DAY_SHORT[a]}–${DAY_SHORT[b]}`)).join(', ')
}

function renderRules() {
  const rules = quietRules()
  if (!rules.length) return `<p class="help rules-empty">Noch keine Ruhezeit. Leg eine an, z. B. Schlafenszeit 19:30–7:00.</p>`
  return `<div class="rules">${rules
    .map(
      (r, i) => `<button class="rule" data-rule="${i}"><span class="rule-time">${esc(r.from)}–${esc(r.to)}</span>
        <span class="lbl"><b>${esc(r.label || 'Ruhezeit')}</b><small>${esc(dayRange(r.days))}${r.to <= r.from ? ' · über Mitternacht' : ''}</small></span><span class="chev">${icon('chevron', 18)}</span></button>`,
    )
    .join('')}</div>`
}

const TIMES = Array.from({ length: 96 }, (_, i) => `${String(Math.floor(i / 4)).padStart(2, '0')}:${String((i % 4) * 15).padStart(2, '0')}`)
function timeSelect(id, value) {
  const opts = TIMES.includes(value) ? TIMES : [...TIMES, value].sort()
  return `<select class="input" id="${id}">${opts.map((t) => `<option${t === value ? ' selected' : ''}>${t}</option>`).join('')}</select>`
}

// Das Blatt einer Ruhezeit (rule = null: ein neues)
function openRule(rule, main) {
  const r = rule ?? { from: '19:30', to: '07:00', label: '', days: [0, 1, 2, 3, 4, 5, 6] }
  const days = new Set(r.days)
  openSheet(
    `<h2>${rule ? 'Ruhezeit bearbeiten' : 'Neue Ruhezeit'}</h2>
     <div class="field"><label for="rule-label">Bezeichnung</label><input class="input" id="rule-label" maxlength="80" placeholder="z. B. Schlafenszeit" value="${esc(r.label)}">
       <small>Steht auf dem Display als Überschrift, solange diese Ruhezeit läuft – z. B. „Hausaufgaben“ oder „Gute Nacht“.</small></div>
     <div class="rule-times"><div class="field"><label for="rule-from">Von</label>${timeSelect('rule-from', r.from)}</div>
       <div class="field"><label for="rule-to">Bis</label>${timeSelect('rule-to', r.to)}</div></div>
     <div class="field"><label>Tage</label><div class="daypick" id="rule-days">${DAY_SHORT.map((d, i) => `<button aria-pressed="${days.has(i)}" data-d="${i}" aria-label="${DAY_LONG[i]}">${d}</button>`).join('')}</div></div>
     <p class="help" id="rule-hint"></p>
     <div class="btns">${rule ? `<button class="btn danger" data-del>Löschen</button>` : ''}<button class="btn" data-close>Abbrechen</button><button class="btn primary" data-ok>Speichern</button></div>`,
    (sheet, close) => {
      const hint = () => {
        const f = $('#rule-from', sheet).value
        const t = $('#rule-to', sheet).value
        $('#rule-hint', sheet).textContent = f === t ? 'Von und Bis dürfen nicht gleich sein.' : t < f ? 'Geht über Mitternacht bis zum nächsten Morgen.' : ''
      }
      hint()
      $('#rule-from', sheet).onchange = hint
      $('#rule-to', sheet).onchange = hint
      $('#rule-days', sheet).onclick = (e) => {
        const b = e.target.closest('button')
        if (!b) return
        const d = Number(b.dataset.d)
        if (days.has(d)) days.delete(d)
        else days.add(d)
        b.setAttribute('aria-pressed', String(days.has(d)))
      }
      $('[data-close]', sheet).onclick = close
      const del = $('[data-del]', sheet)
      if (del) {
        del.onclick = async () => {
          close()
          await saveRule(rule, null, main)
        }
      }
      $('[data-ok]', sheet).onclick = async () => {
        const next = { from: $('#rule-from', sheet).value, to: $('#rule-to', sheet).value, label: $('#rule-label', sheet).value.trim(), days: [...days].sort() }
        if (next.from === next.to) return toast('Von und Bis dürfen nicht gleich sein', 'info')
        if (!next.days.length) return toast('Bitte mindestens einen Tag wählen', 'info')
        close()
        await saveRule(rule, next, main)
      }
    },
  )
}

// Ersetzt die Fenster des alten Eintrags durch den neuen (null: löscht ihn) und speichert alles
async function saveRule(old, next, main) {
  const rules = structuredClone(pt.rules)
  rules.quiet.schedule = rules.quiet.schedule.map((day, i) => {
    const same = (w) => old && old.days.includes(i) && w.from === old.from && w.to === old.to && (w.label || '') === old.label
    const list = day.filter((w) => !same(w))
    if (next?.days.includes(i)) list.push({ from: next.from, to: next.to, ...(next.label ? { label: next.label } : {}) })
    return list.sort((a, b) => a.from.localeCompare(b.from))
  })
  if (await savePlaytime(rules, next ? 'Ruhezeit gespeichert' : 'Ruhezeit gelöscht')) drawPlaytime(main)
}

function drawPlaytime(main) {
  const s = app.snap || {}
  const l = pt.rules.limit
  const q = pt.rules.quiet
  const graceText = (m) => GRACE.find(([v]) => v === m)?.[1] || ''
  const verloren = s.schaden?.includes('spielzeit')
  main.innerHTML = `
    ${verloren ? `<section class="card" id="pt-schaden">${note('Die Regeln für die Spielzeit sind beschädigt. Gerade gilt keine Begrenzung. Bitte stelle sie neu ein.', true)}<div class="btns"><button class="btn" id="pt-schaden-weg">So lassen</button></div></section>` : ''}
    <section class="card hero pt-hero" id="pt-hero"></section>
    ${capCard(l)}
    ${toggleCard(
      'limit',
      'Tageslimit',
      l.enabled,
      l.enabled
        ? `<div class="field">${renderDays(pt.rules)}<small>Tag antippen und ändern. Orange ist heute.</small></div>
      <div class="btns"><button class="btn" id="days-many">Mehrere Tage auf einmal</button></div>
      ${moreFold(
        'limit',
        `<div class="field"><label for="reset-hour">Neuer Tag beginnt um</label><select class="input" id="reset-hour">${Array.from({ length: 24 }, (_, h) => `<option value="${h}" ${h === l.reset_hour ? 'selected' : ''}>${h} Uhr</option>`).join('')}</select>
        <small>Z. B. 4 Uhr, damit spätes Hören nicht mittendrin abbricht.</small></div>
      ${selectField('limit-grace', 'Wenn die Zeit um ist', graceText(l.grace_mode), 'Podcasts dürfen die Folge beenden, Radio stoppt sofort.')}
      ${selectField('limit-max', 'Höchstens noch', graceMaxText(l.grace_max_minutes), 'Danach stoppt die Box auch mitten im Titel oder Album.')}`,
      )}`
        : '<p class="help">Aus. Dein Kind kann so lange hören, wie es will.</p>',
    )}
    ${toggleCard(
      'quiet',
      'Ruhezeiten',
      q.enabled,
      q.enabled
        ? `${renderRules()}
      <div class="btns"><button class="btn" id="rule-new">${icon('plus', 18)}Ruhezeit hinzufügen</button></div>
      ${moreFold(
        'quiet',
        `${selectField('quiet-grace', 'Wenn eine Ruhezeit beginnt', graceText(q.grace_mode))}
      ${selectField('quiet-max', 'Höchstens noch', graceMaxText(q.grace_max_minutes), 'Danach stoppt die Box auch mitten im Titel oder Album.')}`,
      )}`
        : '<p class="help">Aus. Die Box spielt zu jeder Uhrzeit.</p>',
    )}
    ${sleepCard(s)}
    ${card('', `<div class="navlist">${navRow('verlauf')}${navRow('autoaus')}</div>`, 'nav-card')}`
  wireFolds(main)
  drawRing($('#pt-hero', main), s)
  pt.sleepHtml = sleepCard(s)
  wireNow(main)
  for (const b of $$('[data-sleep]', main)) b.addEventListener('click', () => setTimeout(refreshPlaytime, 400))
  wireCap(main)
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  const weg = $('#pt-schaden-weg', main)
  if (weg)
    weg.onclick = async () => {
      const r = await api('/api/schaden', { method: 'POST', body: { was: 'spielzeit' } })
      if (r.ok) spielzeitDa()
      else toast(errText(r), 'info')
    }
  for (const el of $$('[data-day]', main)) el.onclick = () => openDay(Number(el.dataset.day), main)
  $('#days-many', main)?.addEventListener('click', () => openDays(main))
  for (const el of $$('[data-rule]', main)) el.onclick = () => openRule(quietRules()[Number(el.dataset.rule)], main)
  $('#rule-new', main)?.addEventListener('click', () => openRule(null, main))
  for (const el of $$('[data-toggle]', main)) {
    el.onchange = async () => {
      const rules = structuredClone(pt.rules)
      const part = el.dataset.toggle === 'limit' ? rules.limit : rules.quiet
      part.enabled = el.checked
      const what = el.dataset.toggle === 'limit' ? 'Tageslimit' : 'Ruhezeiten'
      if (await savePlaytime(rules, `${what} ${el.checked ? 'an' : 'aus'}`)) drawPlaytime(main)
      else el.checked = !el.checked
    }
  }
  $('#reset-hour', main)?.addEventListener('change', async (e) => {
    const rules = structuredClone(pt.rules)
    rules.limit.reset_hour = Number(e.target.value)
    if (!(await savePlaytime(rules, `Neuer Tag beginnt um ${e.target.value} Uhr`))) drawPlaytime(main)
  })
  const selects = {
    'limit-grace': ['Wenn die Zeit um ist', GRACE, (r) => r.limit, 'grace_mode'],
    'limit-max': ['Höchstens noch', GRACE_MAX.map((m) => [m, graceMaxText(m)]), (r) => r.limit, 'grace_max_minutes'],
    'quiet-grace': ['Wenn eine Ruhezeit beginnt', GRACE, (r) => r.quiet, 'grace_mode'],
    'quiet-max': ['Höchstens noch', GRACE_MAX.map((m) => [m, graceMaxText(m)]), (r) => r.quiet, 'grace_max_minutes'],
  }
  for (const el of $$('[data-select]', main)) {
    const [label, options, part, field] = selects[el.dataset.select]
    el.onclick = () =>
      openOptions(label, options, part(pt.rules)[field], async (v) => {
        const rules = structuredClone(pt.rules)
        part(rules)[field] = v
        if (await savePlaytime(rules, 'Gespeichert')) drawPlaytime(main)
      })
  }
}

// alle paar Sekunden nur den Ring und den Schlaftimer neu (das Formular bleibt, wie es ist)
async function refreshPlaytime() {
  const main = $('#content')
  if (currentId() !== 'spielzeit') return
  const [r, s] = await Promise.all([api('/api/playtime'), loadSnap()])
  if (r.ok) pt.status = r.body.status
  const hero = $('#pt-hero', main)
  if (!hero || currentId() !== 'spielzeit') return
  drawRing(hero, s)
  // (der Schlaftimer zeigt, ob er läuft)
  const sleep = $('[data-sleep]', main)?.closest('.card')
  if (sleep && s && pt.sleepHtml !== sleepCard(s)) {
    pt.sleepHtml = sleepCard(s)
    sleep.outerHTML = pt.sleepHtml
    wireNow(main)
    for (const b of $$('[data-sleep]', main)) b.addEventListener('click', () => setTimeout(refreshPlaytime, 400))
  }
}

async function pagePlaytime(main) {
  await Promise.all([loadPlaytime(), loadSnap()])
  drawPlaytime(main)
  every(5000, refreshPlaytime)
}

/* ---------- Hör-Verlauf (wie im Fork: Heute, letzte 7 Tage, meistgehört) ---------- */

const initials = (t) => {
  const w = String(t).replace(/[^\p{L}\p{N} ]/gu, ' ').trim().split(/\s+/)
  return ((w[0]?.[0] ?? '') + (w[1]?.[0] ?? '')).toUpperCase() || '·'
}

async function pageHistory(main) {
  const r = await api('/api/history')
  if (!r.ok) throw new Error(errText(r))
  const h = r.body
  const max = Math.max(1, ...h.week.map((d) => d.minutes))
  const day = (date) => ['So', 'Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa'][new Date(`${date}T12:00:00`).getDay()]
  const rows = (list, titles) =>
    list.length
      ? `<div class="rows">${list
          .map(
            (x) => `<div class="entry"><span class="avatar">${esc(initials(x.name))}</span><span class="lbl"><b>${esc(x.name || 'Ohne Namen')}</b>${titles && x.artist ? `<small>${esc(x.artist)}</small>` : ''}</span><span class="chip">${x.minutes} min · ${x.count}×</span></div>`,
          )
          .join('')}</div>`
      : note('Noch nichts gehört.')
  main.innerHTML = `
    ${card('Heute', `<div><div class="big">${h.today_minutes} min</div><small>${h.today_count ? (h.today_top ? `${h.today_count} gestartet · meistgehört: ${esc(h.today_top)}` : `${h.today_count} gestartet`) : 'Heute wurde noch nichts gehört.'}</small></div>`)}
    ${card(
      'Letzte 7 Tage',
      `<div class="chart vals">${h.week
        .map((d, i) => `<div class="col${i === h.week.length - 1 ? ' today' : ''}"><div class="bar-area"><b>${d.minutes}</b><i data-hfrac="${d.minutes / max}"></i></div><span>${day(d.date)}</span></div>`)
        .join('')}</div>`,
    )}
    ${card('Meistgehört (7 Tage)', rows(h.artists, false))}
    ${card('Top-Titel (7 Tage)', rows(h.titles, true))}
    <p class="help">Die Box merkt sich 30 Tage. Gezählt wird nur, was wirklich lief. Die Daten bleiben auf der Box.</p>`
}

/* ---------- Bibliothek ---------- */

async function loadMedia() {
  const r = await api('/api/media')
  if (!r.ok) throw new Error(errText(r))
  app.media = r.body
  app.media.items ||= []
  return app.media
}

async function saveMedia(items, okText) {
  const r = await api('/api/media', { method: 'PUT', body: { items, version: app.media.version } })
  if (!r.ok) {
    toast(errText(r), 'info')
    // (inzwischen hat der Spotify-Abgleich gespeichert: neu laden, damit nichts verloren geht)
    if (r.status === 409) {
      closeSheet()
      await loadMedia().catch(() => {})
      route()
    }
    return false
  }
  app.media.items = items
  app.media.version = r.body?.version
  toast(okText)
  return true
}

// Ordner der Startseite in einer Kategorie: die Künstler der Einträge, die häufigsten zuerst
function folders(category, max = 12) {
  const count = new Map()
  for (const i of app.media.items) if (i.category === category && i.artist) count.set(i.artist, (count.get(i.artist) ?? 0) + 1)
  return [...count].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0], 'de', { numeric: true })).slice(0, max).map(([name]) => name)
}
// die Ordner als Knöpfe unter einem Namensfeld: antippen trägt den Namen ein
function folderChips(box, input, category) {
  box.innerHTML = folders(category).map((f) => `<button type="button" class="chip${f === input.value.trim() ? ' on' : ''}">${esc(f)}</button>`).join('')
  for (const c of box.children)
    c.onclick = () => {
      input.value = c.textContent
      input.dispatchEvent(new Event('input'))
    }
}

// Überall dieselbe Reihenfolge: Name, Rubrik, Ordner, Cover, dann Seltenes
const catSeg = (value) => `<div class="field"><label>Rubrik</label><div class="seg" id="f-cat">${CATS.map(([id, name]) => `<button type="button" data-v="${id}" aria-pressed="${id === value}">${name}</button>`).join('')}</div></div>`
function itemForm(i) {
  return `<div class="field"><label for="f-title">Name</label><input class="input" id="f-title" maxlength="200" value="${esc(i.title)}"></div>
    ${catSeg(i.category)}
    <div class="field"><label for="f-artist">Ordner <small>(leer: eigenes Cover auf der Startseite)</small></label>
      <input class="input" id="f-artist" maxlength="200" autocomplete="off" value="${esc(i.artist || '')}">
      <div class="place-chips" id="f-folders"></div>
      <p class="help tight">Einträge im selben Ordner liegen am Display hinter einem Cover.</p></div>
    ${coverField('f-cover', 'Cover', i.cover)}
    <details class="fold more"><summary>Mehr Einstellungen</summary>${optionFields(i)}</details>`
}
// Cover: suchen oder ein eigenes Bild vom Handy; die Internet-Adresse steht als eigenes Feld unter „Mehr Einstellungen“
const coverField = (id, label, value) => `<div class="field"><label>${label}</label>
    <div class="cover-field"><span class="hit-cover" data-cover-show="${id}">${icon('image', 20)}${coverSrc(value) ? `<img src="${esc(coverSrc(value))}" alt="" referrerpolicy="no-referrer">` : ''}</span>
    <button type="button" class="btn sm" data-cover-find="${id}">${icon('search', 16)}Cover suchen</button><label class="btn sm">${icon('image', 16)}Eigenes Bild<input type="file" accept="image/*" data-cover-file="${id}" hidden></label></div>
    <div data-cover-box="${id}" hidden></div></div>`
const coverUrl = (id, label, hint, value) => `<div class="field"><label for="${id}">${label} <small>(${hint})</small></label><input class="input" id="${id}" maxlength="2000" value="${esc(value || '')}" placeholder="https://…"></div>`
// Reihenfolge: zuerst, was ohne Einstellung gilt. `wie`: der gespeicherte Wert, der dasselbe bedeutet
const SORT_FOLGEN = { wie: 'new', werte: [['', 'Neueste zuerst'], ['old', 'Älteste zuerst'], ['az', 'A–Z'], ['za', 'Z–A']] }
const SORT_ALBEN = { wie: 'az', werte: [['', 'A–Z'], ['za', 'Z–A'], ['new', 'Neueste zuerst'], ['old', 'Älteste zuerst']] }
const SORT_ORDNER = { wie: 'old', werte: [['', 'Wie hinzugefügt'], ['new', 'Zuletzt hinzugefügt zuerst'], ['az', 'A–Z'], ['za', 'Z–A']] }
// ein Album, eine Playlist, ein Titel: Die Reihenfolge gilt nicht für ihn, sondern für den ganzen Ordner
const isPlain = (i) => i.source.kind === 'spotify' && !hasEpisodes(i) && !artistIdOf(i) && !searchOf(i)
const folderOf = (i) => (i.artist ? app.media.items.filter((x) => x.artist === i.artist && x.category === i.category) : [])
function sortOf(i) {
  if (i.source.kind === 'radio') return null
  if (!isPlain(i)) return { ...(hasEpisodes(i) ? SORT_FOLGEN : SORT_ALBEN), label: hasEpisodes(i) ? 'Reihenfolge der Folgen' : artistIdOf(i) ? 'Reihenfolge der Alben dieses Künstlers' : 'Reihenfolge der Alben', value: i.options?.sorting || '' }
  const all = folderOf(i)
  if (all.length < 2 || !all.some((x) => x.id === i.id)) return null
  // (am Display entscheidet der erste Eintrag, der etwas eingestellt hat)
  const first = all.find((x) => x.options?.sorting)
  if (first && !isPlain(first)) return null
  return { ...SORT_ORDNER, folder: true, label: `Reihenfolge der Einträge im Ordner „${i.artist}“`, value: first?.options.sorting || '' }
}
const sortField = (s) => `<div class="field" id="f-sort-box"><label for="f-sort">${esc(s.label)}</label><select class="input" id="f-sort">${s.werte.map(([v, l]) => `<option value="${v}" ${v === (s.value === s.wie ? '' : s.value) ? 'selected' : ''}>${l}</option>`).join('')}</select>${s.folder ? '<small>Gilt für den ganzen Ordner.</small>' : ''}</div>`
const PICKS = [['', 'Alle'], ['newest', 'Nur die neuesten …'], ['oldest', 'Nur die ältesten …'], ['span', 'Von … bis …']]
const hasEpisodes = (i) => i.source.kind === 'podcast' || i.source.kind === 'ard' || !!showIdOf(i)
// die Kachel eines Spotify-Künstlers: öffnet sich auf der Box und zeigt seine Alben
const showIdOf = (i) => /^spotify:show:([A-Za-z0-9]{1,64})$/.exec(i.source?.uri || '')?.[1]
// eine Kachel mit festem Suchbegriff bei Spotify
const searchOf = (i) => (i.source?.uri?.startsWith('spotify:search:') ? decodeURIComponent(i.source.uri.slice(15)) : '')
const artistIdOf = (i) => /^spotify:artist:([A-Za-z0-9]{1,64})$/.exec(i.source?.uri || '')?.[1]
// Reihenfolge und Auswahl der Folgen bzw. Alben
function pickFields(i) {
  const o = i.options || {}
  const [kind, rest = ''] = (o.pick || '').split(':')
  const [a, b] = kind === 'span' ? rest.split('-').map((n) => Number(n) + 1) : [rest || 10, '']
  const albums = artistIdOf(i) || searchOf(i)
  const [what, newest] = albums ? ['Alben', 'vom neuesten Album an'] : ['Folgen', 'ab der neuesten Folge']
  const sort = sortOf(i)
  return `${sort ? sortField(sort) : ''}
    ${hasEpisodes(i) || albums ? `<div class="field"><label for="f-pick">Welche ${what} das Display zeigt</label><select class="input" id="f-pick">${(kind === 'range' ? [...PICKS, ['range', 'Von … bis … (gezählt ab der ältesten)']] : PICKS).map(([v, l]) => `<option value="${v}" ${v === kind ? 'selected' : ''}>${l}</option>`).join('')}</select>
      <div class="rule-times" id="f-pick-nums" ${kind ? '' : 'hidden'}><input class="input" id="f-pick-a" type="number" min="1" max="9999" value="${esc(a)}" aria-label="Anzahl bzw. von"><input class="input" id="f-pick-b" type="number" min="1" max="9999" value="${esc(b)}" aria-label="bis" ${kind === 'span' || kind === 'range' ? '' : 'hidden'}></div>
      <small>Gezählt wird ${newest} (1 = ${what === 'Alben' ? 'das' : 'die'} neueste).</small></div>` : ''}
    ${i.source.kind === 'podcast' || i.source.kind === 'ard' ? offlineField(i) : ''}`
}
// So viele der neuesten Folgen bleiben auf der Karte („Auf der Box speichern“ im Fork)
const KEEP = [[0, 'Aus'], [1, 'Die neueste Folge'], [3, 'Die 3 neuesten Folgen'], [5, 'Die 5 neuesten Folgen'], [10, 'Die 10 neuesten Folgen'], [20, 'Die 20 neuesten Folgen'], [50, 'Alle gezeigten Folgen (höchstens 50)']]
function offlineField(i) {
  const n = i.options?.offline || 0
  const list = KEEP.some(([v]) => v === n) ? KEEP : [...KEEP, [n, `Die ${n} neuesten Folgen`]]
  return `<div class="field"><label for="f-offline">Auf der Box speichern (ohne Internet hören)</label><select class="input" id="f-offline">${list.map(([v, l]) => `<option value="${v}" ${v === n ? 'selected' : ''}>${l}</option>`).join('')}</select>
      <small>Neue Folgen kommen von selbst, ältere gehen wieder. Einzelne Folgen merkst du dir unter „Folgen ansehen“.${i.source.kind === 'ard' ? ' Nur Folgen, die die ARD zum Herunterladen freigibt. Nimmt die ARD eine Folge aus ihrem Angebot, wird sie auch auf der Box gelöscht.' : ''}</small></div>`
}
const bytes = (n) => (n >= 1e9 ? `${(n / 1e9).toFixed(1).replace('.', ',')} GB` : `${Math.round(n / 1e6)} MB`)
const offlineText = (o) => [o.files ? `${o.files === 1 ? 'Eine Folge' : `${o.files} Folgen`} gespeichert (${bytes(o.bytes)})` : 'Noch keine Folge gespeichert', o.queued ? `${o.queued} in der Warteschlange` : '', o.error].filter(Boolean).join(' · ')

// Die Folgen einer Sendung: antippen spielt sie auf der Box, der Knopf rechts behält sie auf der Karte oder löscht sie
async function openEpisodes(item) {
  let shown = 40
  openSheet(`<h2>${esc(item.title)}</h2><div id="ep-list"><p class="help">Lade die Folgen …</p></div><div class="btns"><button class="btn" data-close>Schließen</button></div>`, async (s, close) => {
    $('[data-close]', s).onclick = close
    const box = $('#ep-list', s)
    const r = await api(`/api/episodes?id=${encodeURIComponent(item.id)}`)
    if (!box.isConnected) return
    if (!r.ok) return (box.innerHTML = `<p class="help">${esc(errText(r))}</p>`)
    const list = r.body.episodes
    let offline = r.body.offline
    const act = (e, action) => api('/api/episodes', { method: 'POST', body: { id: item.id, episode: e.id, action } })
    const heard = (e) => (e.done ? 'gehört' : e.position > 0 ? `gehört bis ${Math.max(1, Math.round(e.position / 60))} min` : '')
    const draw = () => {
      if (!list.length) return (box.innerHTML = '<p class="help">Keine Folgen gefunden.</p>')
      box.innerHTML = `<p class="help tight">${list.length} Folgen${item.source.kind === 'spotify' ? '' : ` · ${esc(offlineText(offline))}`}</p><div class="rows">${list
        .slice(0, shown)
        .map((e, i) => {
          const sub = [e.date, e.duration ? `${Math.max(1, Math.round(e.duration / 60))} min` : '', heard(e)].filter(Boolean).join(' · ')
          const save = item.source.kind === 'spotify' ? '' : !e.saveable && !e.saved
            ? `<button class="icon-btn" data-locked aria-label="Nur mit Internet: ${esc(e.title)}">${icon('lock', 18)}</button>`
            : `<button class="icon-btn" data-save="${i}" aria-pressed="${e.saved}" aria-label="${e.saved ? 'Von der Box löschen' : 'Auf der Box speichern'}: ${esc(e.title)}">${icon(e.saved ? 'check' : e.queued ? 'sync' : 'download', 18)}</button>`
          return `<div class="entry"><button class="lib-row ep-play" data-ep="${i}"><span class="lbl"><b>${esc(e.title)}</b><small>${esc(sub)}</small></span></button>${save}</div>`
        })
        .join('')}</div>${shown < list.length ? '<div class="btns"><button class="btn" data-more>Weitere Folgen anzeigen</button></div>' : ''}`
      for (const b of $$('[data-ep]', box))
        b.onclick = async () => {
          const r = await act(list[Number(b.dataset.ep)], 'play')
          toast(r.ok ? 'Läuft auf der Box' : errText(r), r.ok ? 'ok' : 'info')
        }
      for (const b of $$('[data-locked]', box)) b.onclick = () => toast('Diese Folge gibt die ARD nicht zum Herunterladen frei – sie spielt nur mit Internet.', 'info')
      for (const b of $$('[data-save]', box))
        b.onclick = async () => {
          const e = list[Number(b.dataset.save)]
          const keep = !e.saved && !e.queued
          b.disabled = true
          const r = await act(e, keep ? 'keep' : 'delete')
          b.disabled = false
          if (!r.ok) return toast(errText(r), 'info')
          offline = r.body.offline
          e.saved = false
          e.queued = keep
          toast(keep ? 'Wird auf die Box geladen' : 'Von der Box gelöscht')
          draw()
        }
      const more = $('[data-more]', box)
      if (more) more.onclick = () => ((shown += 40), draw())
    }
    draw()
  })
}
// dazu Zufall und das Bild des Ordners (wie „Inhalte verwalten“ im Fork)
function optionFields(i) {
  const o = i.options || {}
  return `${pickFields(i)}
    ${i.source.kind === 'spotify' && !hasEpisodes(i) ? mehr.sw('f-shuffle', 'Titel in zufälliger Reihenfolge', 'Für Musik; Hörspiele besser ohne.', !!o.shuffle) : ''}
    ${coverUrl('f-cover', 'Internet-Adresse des Covers', 'leer: von der Quelle', i.cover)}
    <div id="f-folder-cover" ${inFolder(i) ? '' : 'hidden'}>${coverField('f-artist-cover', 'Bild des Ordners', o.artist_cover)}
    ${coverUrl('f-artist-cover', 'Internet-Adresse dieses Bildes', 'leer: das Cover des ersten Eintrags', o.artist_cover)}</div>`
}
function readOptions(s, i) {
  const o = { ...(i.options || {}) }
  const num = (id) => Math.min(9999, Math.max(1, Math.floor(Number($(id, s).value)) || 1))
  const sort = sortOf(i)
  if ($('#f-sort', s) && !sort?.folder) o.sorting = $('#f-sort', s).value || (sort?.value === sort?.wie ? sort?.value || '' : '')
  if ($('#f-shuffle', s)) o.shuffle = $('#f-shuffle', s).checked
  const kind = $('#f-pick', s)?.value
  if (kind !== undefined) o.pick = !kind ? '' : kind === 'span' ? `span:${num('#f-pick-a') - 1}-${num('#f-pick-b') - 1}` : kind === 'range' ? `range:${num('#f-pick-a')}-${num('#f-pick-b')}` : `${kind}:${num('#f-pick-a')}`
  if ($('#f-offline', s)) o.offline = Number($('#f-offline', s).value) || 0
  if ($('#f-artist-cover', s)) o.artist_cover = $('#f-artist', s).value.trim() ? $('#f-artist-cover', s).value.trim() : ''
  return o
}
// Cover im Internet suchen, gleich im Formular; `done` bekommt das übernommene Bild
function findCover(box, words, done) {
  box.innerHTML = `<div class="field-pick"><input class="input" data-q type="search" maxlength="100" value="${esc(words)}" aria-label="Cover suchen" autocomplete="off"><button type="button" class="btn" data-go-find>Suchen</button></div>
    <small>Sucht bei iTunes, Deezer und Spotify – dorthin geht nur der Suchbegriff.</small><div class="covers cover-pick" data-list></div>`
  const list = $('[data-list]', box)
  const say = (t) => (list.innerHTML = `<p class="help covers-empty">${esc(t)}</p>`)
  const run = async () => {
    say('Suche …')
    const r = await api('/api/cover-suche', { method: 'POST', body: { q: $('[data-q]', box).value } })
    if (!r.ok) return say(errText(r))
    const found = r.body.found
    if (!found.length) return say('Nichts gefunden – anders suchen oder ein eigenes Bild nehmen.')
    list.innerHTML = found
      .map((c, i) => `<button type="button" class="cover-tile" data-take="${i}"><span class="cover-img"><img src="${esc(c.thumb)}" alt="" loading="lazy" referrerpolicy="no-referrer"><span class="cover-badge">${esc(c.source)}</span></span><b>${esc(c.title)}</b><small>${esc(c.artist)}</small></button>`)
      .join('')
    for (const b of $$('[data-take]', list))
      b.onclick = async () => {
        for (const x of $$('[data-take]', list)) x.disabled = true
        const got = await api('/api/cover-holen', { method: 'POST', body: { image: found[Number(b.dataset.take)].image } })
        if (got.ok) return done(got.body.cover)
        for (const x of $$('[data-take]', list)) x.disabled = false
        toast(errText(got), 'info')
      }
  }
  $('[data-go-find]', box).onclick = run
  $('[data-q]', box).onkeydown = (e) => {
    if (e.key !== 'Enter') return
    e.preventDefault()
    run()
  }
  run()
}
// ein eigenes Bild an die Box schicken; sie verkleinert es
async function uploadCover(file) {
  if (file.size > 11 * 1024 * 1024) return toast('Das Bild ist zu groß (höchstens 11 MB).', 'info')
  const res = await fetch('/api/cover', { method: 'POST', credentials: 'same-origin', headers: { 'X-CSRF': app.csrf, 'Content-Type': 'application/octet-stream' }, body: file }).catch(() => null)
  const body = await res?.json().catch(() => null)
  if (!res?.ok) return toast(body?.error || 'Das Bild ließ sich nicht hochladen.', 'info')
  return body.cover
}
function readForm(s, i) {
  return {
    ...i,
    title: $('#f-title', s).value.trim(),
    artist: $('#f-artist', s).value.trim(),
    category: $('#f-cat [aria-pressed="true"]', s)?.dataset.v || i.category,
    cover: $('#f-cover', s).value.trim(),
    options: readOptions(s, i),
  }
}
function wireSeg(s) {
  const ordner = $('#f-artist', s)
  if (ordner && $('#f-folder-cover', s)) {
    const vorher = ordner.value.trim()
    ordner.addEventListener('input', () => {
      const name = ordner.value.trim()
      $('#f-folder-cover', s).hidden = !name || name === $('#f-title', s)?.value.trim()
      // (in einem anderen Ordner gilt dessen Reihenfolge)
      const box = $('#f-sort-box', s)
      if (box && s.querySelector('#f-sort-box small')) box.hidden = name !== vorher
    })
  }
  for (const f of $$('[data-cover-file]', s)) {
    const input = $(`#${f.dataset.coverFile}`, s)
    const show = () => {
      const src = coverSrc(input.value.trim())
      $(`[data-cover-show="${input.id}"]`, s).innerHTML = icon('image', 20) + (src ? `<img src="${esc(src)}" alt="" referrerpolicy="no-referrer">` : '')
    }
    input.onchange = show
    const box = $(`[data-cover-box="${input.id}"]`, s)
    $(`[data-cover-find="${input.id}"]`, s).onclick = () => {
      box.hidden = !box.hidden
      if (box.hidden) return
      const artist = $('#f-artist', s)?.value.trim() || ''
      const title = $('#f-title', s)?.value.trim() || ''
      const words = input.id === 'f-artist-cover' && artist ? artist : title.toLowerCase().includes(artist.toLowerCase()) ? title : `${artist} ${title}`
      findCover(box, words, (cover) => {
        input.value = cover
        show()
        box.hidden = true
        toast('Bild geladen – jetzt speichern')
      })
    }
    f.onchange = async () => {
      const cover = f.files?.[0] && (await uploadCover(f.files[0]))
      if (!cover) return
      input.value = cover
      show()
      toast('Bild geladen – jetzt speichern')
    }
  }
  wirePick(s)
  const chips = () => $('#f-folders', s) && folderChips($('#f-folders', s), $('#f-artist', s), $('#f-cat [aria-pressed="true"]', s)?.dataset.v)
  for (const b of $$('#f-cat button', s))
    b.onclick = () => {
      $$('#f-cat button', s).forEach((x) => x.setAttribute('aria-pressed', String(x === b)))
      chips()
    }
  $('#f-artist', s)?.addEventListener('input', chips)
  chips()
}

function wirePick(s) {
  const pick = $('#f-pick', s)
  if (!pick) return
  pick.onchange = () => {
    $('#f-pick-nums', s).hidden = !pick.value
    $('#f-pick-b', s).hidden = pick.value !== 'span' && pick.value !== 'range'
  }
}

// Was vom ältesten Album an zählt, geht erst, wenn die Box alle kennt
const nochNichtAlle = (da, alle) => `Die Box kennt erst ${da} von ${alle} Alben. Einzelne Alben und „Folge von–bis“ gehen, sobald alle da sind. Das kann ein paar Tage dauern.`

// die Alben eines ganzen Künstlers in seinem Eintrag: die ersten zehn, die übrigen auf Wunsch
async function loadArtistAlbums(id, box, s) {
  const r = await api('/api/spotify/artist', { method: 'POST', body: { id, tile: true } })
  if (!box.isConnected) return
  if (!r.ok) return (box.innerHTML = note(esc(errText(r)), true))
  const albums = r.body.albums || []
  const rest = r.body.complete === false ? ` Davon kennt die Box ${albums.length}, den Rest holt sie nach und nach.` : ''
  const total = rest ? r.body.total : albums.length
  const pick = $('#f-pick', s)
  const von = $('#f-pick-a', s)
  const vomAeltesten = () => ['oldest', 'range'].includes(pick?.value) || (pick?.value === 'span' && Number(von.value) > 1)
  const draw = (n) => {
    box.innerHTML = `${rest && vomAeltesten() ? note(nochNichtAlle(albums.length, total)) : ''}<p class="help">${total === 1 ? 'Ein Album' : `${total} Alben`} bei Spotify.${rest}</p>${albums
      .slice(0, n)
      .map((a) => `<div class="hit"><span class="hit-cover">${icon('music', 20)}${a.cover ? `<img src="${esc(a.cover)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''}</span><span class="lbl"><b>${esc(a.name)}</b><small>${esc((a.release || '').slice(0, 4))}</small></span></div>`)
      .join('')}${albums.length > n ? `<div class="btns"><button type="button" class="btn" data-all>${rest ? `Diese ${albums.length}` : `Alle ${albums.length}`} Alben zeigen</button></div>` : ''}`
    const all = $('[data-all]', box)
    if (all) all.onclick = () => draw((shown = albums.length))
  }
  let shown = 10
  draw(shown)
  if (rest) for (const e of [pick, von]) e?.addEventListener('change', () => draw(shown))
}

// Der Link zu einem Eintrag: Spotify öffnet ihn, bei Podcast und Radio ist es die Adresse
const spLink = (i) => {
  const [, kind, id] = /^spotify:([a-z]+):([A-Za-z0-9]+)$/.exec(i.source.uri || '') || []
  return id ? `https://open.spotify.com/${kind}/${id}` : ''
}
const linkOf = (i) => (i.source.kind === 'spotify' ? spLink(i) : i.source.feed || i.source.stream || '')
// Name und Bild, wie Spotify sie öffentlich angibt (oEmbed, zählt nicht zu den Anfragen); null: keine Antwort
const spInfos = new Map()
function spInfo(i) {
  const link = spLink(i)
  if (!link) return Promise.resolve(null)
  if (!spInfos.has(link)) {
    const frage = api('/api/media/resolve', { method: 'POST', body: { link } }).then(
      (r) => (r.ok && r.body?.title ? r.body : null),
      () => null,
    )
    spInfos.set(link, frage)
    frage.then((r) => r || spInfos.delete(link))
  }
  return spInfos.get(link)
}
async function showSpInfo(s, item) {
  const info = await spInfo(item)
  const name = $('#i-name', s)
  if (!info || !name) return
  if (info.title !== item.title) {
    name.textContent = `Bei Spotify: „${info.title}“`
    name.hidden = false
  }
  const show = $('[data-cover-show="f-cover"]', s)
  if (!item.cover && info.cover && show && !$('img', show)) {
    show.insertAdjacentHTML('beforeend', `<img src="${esc(info.cover)}" alt="" referrerpolicy="no-referrer">`)
    $('img', show).addEventListener('error', (e) => e.target.remove(), { once: true })
  }
}
// Die Reihenfolge des Ordners steht danach nur noch an diesem Eintrag
function withFolderSort(items, item, s) {
  const sort = sortOf(item)
  const box = $('#f-sort-box', s)
  if (!sort?.folder || !box || box.hidden) return items
  const value = $('#f-sort', s).value
  if (value === (sort.value === sort.wie ? '' : sort.value)) return items
  const all = new Set(folderOf(item).map((x) => x.id))
  return items.map((x) => (all.has(x.id) && isPlain(x) ? { ...x, options: { ...(x.options || {}), sorting: x.id === item.id ? value : '' } } : x))
}

// after: danach (Liste neu); back: { title, open } – die Gruppe, aus der er geöffnet wurde
function openItemSheet(item, after, back = null) {
  if (!item) return
  const playable = !hasEpisodes(item)
  const artist = artistIdOf(item)
  openSheet(`${back ? `<button class="sheet-back" id="i-back">${icon('back', 18)}${esc(back.title)}</button>` : ''}<h2>${esc(item.title)}</h2><p class="help tight" id="i-art">${esc([artText(item), item.sync ? 'automatisch geholt' : '', item.kid ? 'vom Kind geholt' : ''].filter(Boolean).join(' · '))}</p><p class="help tight" id="i-name" hidden></p>
    <div class="btns">${playable ? `<button class="btn primary" id="i-play">${icon('play', 18)}Auf der Box abspielen</button>` : `<button class="btn" id="i-eps">${icon('text', 18)}Folgen ansehen</button>`}${spLink(item) ? `<a class="btn" id="i-open" href="${esc(spLink(item))}" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}Bei Spotify öffnen</a>` : ''}${linkOf(item) ? '<button class="btn" id="i-copy">Link kopieren</button>' : ''}</div>
    ${searchOf(item) ? `<div class="field"><label for="f-query">Suchbegriff</label><input class="input" id="f-query" maxlength="200" value="${esc(searchOf(item))}"></div>` : ''}${itemForm(item)}
    ${artist ? '<h3 class="hits-title">Alben</h3><div id="i-albums"><p class="help">Alben werden geladen …</p></div>' : ''}
    <div class="btns"><button class="btn danger" id="i-del">Löschen</button></div>
    <div class="sheet-foot"><button class="btn primary block" id="i-save">Speichern</button></div>`, (s, close) => {
    wireSeg(s)
    if (artist) loadArtistAlbums(artist, $('#i-albums', s), s)
    if (item.source.kind === 'spotify') showSpInfo(s, item)
    $('#i-copy', s)?.addEventListener('click', () => copyText(linkOf(item)))
    if (inFolder(item) && !item.sync) {
      const edit = document.createElement('button')
      edit.className = 'btn sm'
      edit.id = 'i-folder'
      edit.textContent = `Ordner „${item.artist}“ ändern`
      edit.onclick = () => bib.openFolder(item.artist, item.category)
      $('#f-folders', s).after(edit)
    }
    $('#i-back', s)?.addEventListener('click', () => back.open())
    $('#i-save', s).onclick = async () => {
      const changed = readForm(s, item)
      if (!changed.title) return toast('Bitte einen Namen eingeben.', 'info')
      const query = $('#f-query', s)?.value.trim()
      if (query !== undefined && query !== searchOf(item)) {
        if (query.length < 2) return toast('Bitte einen Suchbegriff eingeben.', 'info')
        const r = await api('/api/media/resolve', { method: 'POST', body: { query } })
        if (!r.ok) return toast(errText(r), 'info')
        changed.source = r.body.source
      }
      if (await saveMedia(withFolderSort(app.media.items.map((x) => (x.id === item.id ? changed : x)), item, s), 'Gespeichert')) {
        close()
        after()
      }
    }
    if ($('#i-eps', s)) $('#i-eps', s).onclick = () => openEpisodes(item)
    $('#i-play', s)?.addEventListener('click', async () => {
      const r = await api('/api/control', { method: 'POST', body: { action: 'play', id: item.id } })
      close()
      toast(r.ok ? 'Läuft auf der Box' : errText(r), r.ok ? 'ok' : 'info')
    })
    $('#i-del', s).onclick = () =>
      confirmSheet('Löschen', `„${item.title}“ von der Box nehmen?`, 'Löschen', async () => {
        if (await saveMedia(app.media.items.filter((x) => x.id !== item.id), 'Gelöscht')) after()
      })
  })
}

/* ---------- Spotify-Suche einrichten: eigene App im Spotify-Entwicklerbereich (wie die MuPiBox) ---------- */

const SP_CREATE = 'https://developer.spotify.com/dashboard/create'
// (Redirect URI: die verschlüsselte Adresse der Box; dorthin schickt Spotify nach dem Verbinden des Kontos zurück)
const spApp = (redirect) => [
  ['App name', 'ZePoBox Suche'],
  ['App description', 'Suche für meine ZePoBox'],
  ['Redirect URIs (Rücksprung-Adresse)', redirect],
]

// Selbst gezeichnete Skizzen: wo man auf der Spotify-Seite tippt (die englischen Wörter stehen dort genau so)
const skText = (x, y, t, k = '') => `<text x="${x}" y="${y}" class="${k}">${esc(t)}</text>`
const skFeld = (x, y, w, h = 20) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="5" class="feld"/>`
const skHier = (x, y, w, t) =>
  `<rect x="${x}" y="${y}" width="${w}" height="28" rx="14" class="hier"/><text x="${x + w / 2}" y="${y + 19}" text-anchor="middle" class="auf">${esc(t)}</text><circle cx="${x + w - 4}" cy="${y + 25}" r="11" class="finger"/><circle cx="${x + w - 4}" cy="${y + 25}" r="5" class="punkt"/>`
const skHaken = (x, y) => `<rect x="${x}" y="${y}" width="18" height="18" rx="4" class="hier"/><path d="M${x + 4} ${y + 9}l4 4 7-8" class="haken"/>`
const skizze = (label, inhalt) =>
  `<svg class="skizze" viewBox="0 0 320 190" role="img" aria-label="${esc(label)}"><rect x="1" y="1" width="318" height="188" rx="14" class="fenster"/><path d="M1 24H319" class="linie"/><circle cx="16" cy="13" r="3.5" class="feld"/><circle cx="28" cy="13" r="3.5" class="feld"/><circle cx="40" cy="13" r="3.5" class="feld"/>${inhalt}</svg>`

const SP_SCHRITTE = [
  {
    titel: 'Was du brauchst',
    bild: () =>
      `<svg class="skizze" viewBox="0 0 320 130" role="img" aria-label="Skizze: Die Box bekommt zwei Codes von der Spotify-Seite"><rect x="16" y="26" width="96" height="78" rx="14" class="fenster"/><circle cx="64" cy="65" r="22" class="hier"/><path d="M58 54v22l18-11z" class="voll"/><path d="M204 65H132m12-10-12 10 12 10" class="pfeil"/><rect x="208" y="14" width="96" height="102" rx="12" class="fenster"/>${skText(256, 40, 'Client ID', 'mitte')}${skFeld(220, 47, 72, 14)}${skText(256, 80, 'Client Secret', 'mitte klein')}${skFeld(220, 87, 72, 14)}</svg>`,
    text: () =>
      '<p class="help">Das <b>Spotify-Konto der Box</b> (mit Premium) und einige Minuten Zeit. Du legst bei Spotify einmal eine kostenlose „App“ an und kopierst zwei Codes hierher: Client ID und Client Secret.</p>',
    weiter: 'Los geht’s',
  },
  {
    titel: 'Bei Spotify anmelden',
    bild: () => skizze('Skizze: auf der Spotify-Seite anmelden', `${skFeld(60, 48, 200, 26)}${skFeld(60, 84, 200, 26)}${skText(72, 102, '••••••••')}${skHier(100, 130, 120, 'Log in')}`),
    text: () =>
      `<p class="help">Die Spotify-Seite öffnen und mit dem <b>Spotify-Konto der Box</b> anmelden, wie beim Schlüssel für den Player. Es öffnet sich ein neuer Tab. Danach hierher zurückkommen und „Weiter“ tippen.</p>
      <div class="btns"><a class="btn" id="sp-open" href="${SP_CREATE}" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}Spotify-Seite öffnen</a></div>`,
  },
  {
    titel: 'Drei Felder ausfüllen',
    bild: () =>
      skizze('Skizze: drei Felder ausfüllen, nach der Adresse auf „Add“ tippen', `${skText(20, 44, 'App name')}${skFeld(20, 50, 280)}${skText(20, 90, 'App description')}${skFeld(20, 96, 280)}${skText(20, 138, 'Redirect URIs')}${skFeld(20, 145, 190, 28)}${skHier(222, 145, 72, 'Add')}`),
    text: (redirect) =>
      `<p class="help">Im Formular „Create app“ diese drei Felder ausfüllen, „Website“ bleibt leer. Antippen kopiert den Text:</p>
      <div class="sp-copy">${spApp(redirect).map(([label, text]) => `<div><small>${esc(label)}</small><button type="button" class="btn" data-copy="${esc(text)}">${icon('copy', 16)}<span class="mono">${esc(text)}</span></button></div>`).join('')}</div>
      <p class="help">Nach der Adresse bei „Redirect URIs“ auf <b>„Add“</b> tippen. Über sie kommst du später zur Box zurück, wenn die Box Playlists automatisch von Spotify holen soll.</p>`,
  },
  {
    titel: 'Zustimmen und speichern',
    bild: () =>
      skizze('Skizze: das Kästchen bei den Bedingungen ankreuzen, dann „Save“ tippen', `${skHaken(20, 60)}${skText(48, 74, 'I understand and agree …')}<path d="M48 88H220" class="grau"/>${skHier(20, 122, 90, 'Save')}`),
    text: () =>
      '<p class="help">Unten im Formular das Kästchen <b>„I understand and agree …“</b> ankreuzen. Damit stimmst du den Bedingungen von Spotify zu. Dann <b>„Save“</b> tippen.</p>',
  },
  {
    titel: 'Zwei Codes einfügen',
    bild: () =>
      skizze('Skizze: Client ID kopieren, dann „View client secret“ antippen', `${skText(20, 48, 'Client ID')}${skFeld(20, 55, 220, 24)}${skText(30, 71, '0a1b2c3d…')}<rect x="252" y="55" width="24" height="24" rx="6" class="hier"/><path d="M259 62h7v7h-7zM263 66h7v7h-7z" class="haken"/>${skText(20, 108, 'Client Secret')}${skHier(20, 118, 176, 'View client secret')}`),
    text: () =>
      `<p class="help">Auf der Seite der neuen App steht oben die <b>Client ID</b>: kopieren und hier einfügen. Dann „View client secret“ antippen und das <b>Client Secret</b> genauso.</p>
      <div class="field"><label for="sp-id">Client ID (Kennung der App)</label><input class="input mono" id="sp-id" autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="32 Zeichen" aria-describedby="sp-id-msg"><small class="feld-fehler" id="sp-id-msg" role="alert"></small></div>
      <div class="field"><label for="sp-secret">Client Secret</label><input class="input mono" id="sp-secret" autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="32 Zeichen" aria-describedby="sp-secret-msg"><small class="feld-fehler" id="sp-secret-msg" role="alert"></small></div>`,
  },
]

// Ein Schritt je Ansicht. Der Schritt übersteht den Wechsel zur Spotify-Seite, auch wenn das Handy diese Seite dabei neu
// lädt; die beiden Codes merkt sich nur die offene Seite, nie der Browser.
function spotifySearchSetup(el, redirect, done) {
  const letzter = SP_SCHRITTE.length
  const codes = { id: '', secret: '' }
  let schritt = Math.min(letzter, Math.max(1, Number(sessionStorage.getItem('spSchritt')) || 1))
  const zeigen = (n, springen = true) => {
    schritt = n
    sessionStorage.setItem('spSchritt', String(n))
    const s = SP_SCHRITTE[n - 1]
    el.innerHTML = `<div class="sp-schritt"><p class="help tight" id="sp-stand">Schritt ${n} von ${letzter}</p><h3 tabindex="-1">${esc(s.titel)}</h3>
      ${s.bild()}${s.text(redirect)}
      <div class="btns">${n > 1 ? '<button type="button" class="btn" id="sp-back">Zurück</button>' : ''}${
        n < letzter ? `<button type="button" class="btn primary" id="sp-next">${esc(s.weiter || 'Weiter')}</button>` : '<button type="button" class="btn primary" id="sp-save">Prüfen und speichern</button>'
      }${n === 1 ? '<button type="button" class="btn" id="sp-have">Ich habe die Codes schon</button>' : ''}</div></div>`
    for (const b of $$('[data-copy]', el)) b.onclick = () => copyText(b.dataset.copy, b)
    for (const [id, ziel] of [['sp-back', n - 1], ['sp-next', n + 1], ['sp-have', letzter]]) if ($(`#${id}`, el)) $(`#${id}`, el).onclick = () => zeigen(ziel)
    if (n === letzter) codesVerbinden()
    if (!springen) return
    $('h3', el).focus({ preventScroll: true })
    $('.sp-schritt', el).scrollIntoView({ block: 'start' })
  }
  const codesVerbinden = () => {
    const felder = { id: $('#sp-id', el), secret: $('#sp-secret', el) }
    const melden = (k, text) => {
      $(`#sp-${k}-msg`, el).textContent = text
      felder[k].setAttribute('aria-invalid', String(!!text))
    }
    for (const k of ['id', 'secret']) {
      felder[k].value = codes[k]
      felder[k].oninput = () => {
        codes[k] = felder[k].value
        melden(k, '')
      }
    }
    $('#sp-save', el).onclick = async () => {
      const btn = $('#sp-save', el)
      if (btn.disabled) return
      // (beide leer hieße für die Box: Suche ausschalten – dafür gibt es einen eigenen Knopf)
      melden('id', codes.id.trim() ? '' : 'Bitte die Client ID einfügen.')
      melden('secret', codes.secret.trim() ? '' : 'Bitte das Client Secret einfügen.')
      const leer = ['id', 'secret'].find((k) => !codes[k].trim())
      if (leer) return felder[leer].focus()
      btn.disabled = true
      btn.textContent = 'Prüfe bei Spotify …'
      const r = await api('/api/spotify/search', { method: 'POST', body: { clientId: codes.id, clientSecret: codes.secret } })
      if (r.ok) {
        sessionStorage.removeItem('spSchritt')
        toast('Die Spotify-Suche ist eingerichtet')
        return done()
      }
      if (!btn.isConnected) return
      btn.disabled = false
      btn.textContent = 'Prüfen und speichern'
      const text = errText(r)
      const k = text.startsWith('Die Client ID') ? 'id' : 'secret'
      melden(k, text)
      felder[k].focus()
    }
  }
  zeigen(schritt, false)
}

// Wie oft die Box bei Spotify fragt und was einer Pause vorausging (statt im Protokoll zu suchen)
const SP_WAS = { kuenstler_alben: 'Alben von Künstlern', suche: 'Suche', playlists: 'Playlists', album: 'Einzelne Alben', konto: 'Konto', sonstiges: 'Sonstiges' }
const SP_VON = { abgleich: 'von selbst geholt, für Playlists und Abos', vorrat: 'von selbst geholt, für Künstler', wunsch: 'am Display oder Handy angetippt' }
const SP_GRUND = { kontingent: 'Kontingent aufgebraucht', anderer: 'ein anderer Grund', keiner: 'keiner genannt' }
const spSumme = (liste) => liste.reduce((s, a) => s + a.n, 0)
const spArt = (a) => `${SP_WAS[a.was] || SP_WAS.sonstiges} (${SP_VON[a.von] || SP_VON.wunsch})`
const spListe = (liste) => (liste.length ? kv(liste.map((a) => [spArt(a), String(a.n)])) : '')
const spDauer = (s) => (s < 90 ? `${s} Sekunden` : s < 7200 ? `${Math.round(s / 60)} Minuten` : `${(s / 3600).toFixed(1).replace('.', ',')} Stunden`)
// (für den Anfang nicht aufrunden wie beim Ende)
const spZeit = (secs) => whenText(Math.floor(secs / 60) * 60)
const spGenau = (secs) => new Date(secs * 1000).toLocaleTimeString('de-DE', { hour: 'numeric', minute: '2-digit', second: '2-digit' })

// Eine Pause so, dass ein Bild davon zum Nachsehen reicht
function spPause(p, jetzt) {
  const g = p.genau
  const zeilen = [
    ['Beginn', p.seit ? spZeit(p.seit) : 'nicht aufgezeichnet'],
    ['Ende', whenText(p.bis)],
  ]
  if (p.sekunden) zeilen.push(['Dauer laut Spotify', spDauer(p.sekunden)])
  if (p.nur) zeilen.push(['Es ruht nur', SP_RUHT[p.nur] || SP_RUHT.rest])
  if (g) {
    zeilen.push(['Grund laut Spotify', SP_GRUND[g.grund] || SP_GRUND.anderer], ['Ausgelöst von', spArt(g) + (g.seite ? `, Seite ${g.seite}` : '')])
    for (const [text, n] of [['30 Sekunden', g.in_30_s], ['5 Minuten', g.in_5_min], ['60 Minuten', g.in_60_min]]) zeilen.push([`Anfragen in den ${text} davor`, n >= 500 ? '500 oder mehr' : String(n)])
    zeilen.push(['Anfragen in den 24 Stunden davor', String(g.in_24_h)], ['Verschiedene Künstler in den 60 Minuten davor', String(g.kuenstler_60_min)])
  }
  zeilen.push(['Am Display abgewiesen', g ? `${p.abgewiesen}-mal` : 'nicht gezählt'])
  return `<p class="help"><b>${p.bis > jetzt ? 'Laufende Pause' : 'Pause'}</b></p>${kv(zeilen)}`
}

function spVerlauf(verlauf) {
  const zeilen = verlauf.map((v) => {
    const zeit = v.n > 1 ? `${spZeit(v.von_um).split(',')[0]}, ${spGenau(v.von_um)} bis ${spGenau(v.bis_um)}` : `${spZeit(v.von_um).split(',')[0]}, ${spGenau(v.von_um)}`
    const seiten = v.seite ? (v.n > 1 && v.bis_seite !== v.seite ? `, Seite ${v.seite} bis ${v.bis_seite}` : `, Seite ${v.seite}`) : ''
    const antwort = v.status === 429 ? ' · Spotify verlangt eine Pause' : v.status === 0 ? ' · keine Antwort' : v.status >= 400 ? ` · Fehler ${v.status}` : ''
    return [zeit, `${v.n}-mal ${spArt(v)}${v.kuenstler ? `, Künstler ${v.kuenstler}` : ''}${seiten}${antwort}`]
  })
  return zeilen.length ? kv(zeilen) : '<p class="help">Noch keine.</p>'
}

function spotifyAnfragenHtml(sp) {
  const { tag = [], pausen = [], start, verlauf = [], freigegeben, grenze = 60, grenze_bis = 0 } = sp.anfragen || {}
  const jetzt = Date.now() / 1000
  // (Aufgeklapptes bleibt offen, wenn sich die Zahlen erneuern)
  const offen = (id) => ($(`#${id}`)?.open ? ' open' : '')
  const kuenstler = freigegeben ? `<p class="help">Künstler, die du für die Suche freigegeben hast: ${freigegeben.kuenstler}, davon noch nicht ganz gelesen: ${freigegeben.offen}.</p>` : ''
  const seit = `${start ? `<p class="help"><b>Zuletzt eingeschaltet:</b> ${esc(spZeit(start.um))}.</p>` : ''}${kuenstler}`
  const rest = sp.anfragen?.listen ? `<p class="help">${sp.anfragen.listen === 1 ? 'Von einem Künstler' : `Von ${sp.anfragen.listen} Künstlern`} auf der Box holt sie noch die übrigen Alben, nach und nach. Das kann bei großen Reihen ein paar Tage dauern.</p>` : ''
  const mehr = pausen.length > 1 ? `<details class="fold" id="sp-pausen"${offen('sp-pausen')}><summary>Frühere Pausen (${pausen.length - 1})</summary>${pausen.slice(1).map((p) => spPause(p, jetzt)).join('')}</details>` : ''
  return card(
    'Anfragen an Spotify',
    `<p class="help">Fragt die Box zu oft, verlangt Spotify eine Pause. Von selbst fragt sie darum höchstens ${grenze}-mal am Tag${grenze_bis ? `, nach der letzten Pause weniger als sonst (bis ${esc(spZeit(grenze_bis))})` : ''}. Hier siehst du, wofür sie gefragt hat, nie wonach. „Künstler 1, 2, 3“ sind nur Nummern; nach dem Einschalten bekommt jeder eine neue.</p>
    <p class="help"><b>Letzte 24 Stunden:</b> ${tag.length ? `${spSumme(tag)} Anfragen` : 'keine Anfragen'}</p>${spListe(tag)}${seit}${rest}
    ${pausen.length ? spPause(pausen[0], jetzt) + mehr : '<p class="help">Seit die Box mitzählt, hat Spotify noch keine Pause verlangt.</p>'}
    <details class="fold" id="sp-verlauf"${offen('sp-verlauf')}><summary>Die letzten Anfragen einzeln</summary>${spVerlauf(verlauf)}</details>`,
  )
}

// Ganz unten auf der Spotify-Seite: was man selten braucht
async function spotifyFine(box) {
  const [st, su] = await Promise.all([api('/api/settings'), api('/api/suche')])
  if (!box.isConnected || !st.ok || !su.ok) return
  const seconds = su.body.settings.background_seconds
  box.innerHTML = card('Wenn Spotify hakt', `${mehr.sw('stall', 'Hängenden Titel neu laden', 'Bleibt ein Spotify-Titel beim Start bei 0:00 stehen, lädt die Box ihn von selbst neu.', st.body.display.stall_retry)}
    <div class="field"><label for="s-bg">Sekunden zwischen Spotify-Anfragen</label><select class="input" id="s-bg">${[5, 10, 15, 20, 30, 45, 60, 90, 120].map((n) => `<option value="${n}" ${n === seconds ? 'selected' : ''}>${n} s</option>`).join('')}</select>
    <small>Gilt, wenn die Box im Hintergrund viel holt. Mehr Sekunden: dauert länger, Spotify macht seltener Pause.</small></div>`)
  $('#stall', box).onchange = (e) => saveSettings({ display: { stall_retry: e.target.checked } })
  $('#s-bg', box).onchange = async (e) => {
    const r = await api('/api/suche/settings', { method: 'POST', body: { background_seconds: Number(e.target.value) } })
    toast(r.ok ? 'Gespeichert' : errText(r), r.ok ? 'ok' : 'info')
  }
}

/* ---------- Spotify einrichten (Bauplan 3.1a) ---------- */

async function pageSpotify(main) {
  let shownReady = false
  const neu = !!app.spotifyNeu
  app.spotifyNeu = false
  // Zurück von Spotify (Konto verbinden)?
  const back = sessionStorage.getItem('spBack')
  if (back) {
    sessionStorage.removeItem('spBack')
    main.innerHTML = card('', `<p class="help">Spotify-Konto wird verbunden …</p>`)
    const r = await api('/api/spotify/konto/finish', { method: 'POST', body: { back } })
    if (r.ok) toast(r.body.name ? `Mit Spotify verbunden: ${r.body.name}` : 'Mit Spotify verbunden')
    else toast(errText(r), 'info')
    // (von „Suche am Display“ aus neu verbunden: dorthin zurück)
    if (r.ok && /(~|%7E)suche(&|$)/i.test(back)) return go('suche')
  }
  const draw = async (keepInput = false) => {
    if (currentId() !== 'spotify') return
    const r = await api('/api/spotify')
    if (!r.ok || !main.isConnected) return
    const sp = r.body
    if (keepInput && document.activeElement?.id === 'key') return
    if (sp.state === 'ready') {
      // (schon gezeigt: nicht neu zeichnen, sonst wäre Getipptes weg – nur den Stand des Abgleichs)
      if (keepInput && shownReady) {
        const st = $('#sync-status')
        if (st) st.innerHTML = syncStatusHtml(sp)
        const an = $('#sp-anfragen')
        if (an) an.innerHTML = spotifyAnfragenHtml(sp)
        return
      }
      shownReady = true
      main.innerHTML =
        card('', `<div class="now-empty"><div class="mupi-circle">${icon('check', 40)}</div><b>Spotify ist eingerichtet</b>
        <small>Die Box heißt in der Spotify-App „${esc(sp.deviceName)}“. Der Spotify-Player erneuert sich von selbst.</small></div>
        <div class="btns">${app.snap?.setup ? `<button class="btn primary" data-go="einrichten">Weiter mit der Einrichtung</button>` : ''}<button class="btn" id="newkey">Neuen Schlüssel eingeben</button></div>`) +
        card(
          'Suchen',
          sp.search
            ? `<p class="help">Die Suche ist eingerichtet: Bibliothek › Hinzufügen › Auf Spotify suchen.</p><div class="btns"><button class="btn" id="sp-new">Neue Zugangsdaten</button><button class="btn" id="sp-off">Suche ausschalten</button></div><div id="sp-setup"></div>`
            : `<p class="help">Der Player spielt nur ab. Zum Suchen braucht die Box einmal eine eigene „App“ bei Spotify (kostet nichts, etwa drei Minuten). Damit gehen dann auch „Automatisch von Spotify holen“ und Künstler-Abos.</p><div id="sp-setup"></div>`,
        ) +
        (sp.search ? spotifySyncHtml(sp, neu) + spotifyAbosHtml(sp) : '') +
        (sp.search ? `<div id="sp-anfragen">${spotifyAnfragenHtml(sp)}</div>` : '') +
        '<div id="sp-fine"></div>'
      spotifyFine($('#sp-fine', main))
      $('#newkey').onclick = () => {
        shownReady = false
        drawSteps(sp, true)
      }
      for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
      const again = () => {
        shownReady = false
        draw()
      }
      if (!sp.search) spotifySearchSetup($('#sp-setup'), sp.redirect, again)
      if ($('#sp-new')) $('#sp-new').onclick = () => spotifySearchSetup($('#sp-setup'), sp.redirect, again)
      if ($('#sp-off'))
        $('#sp-off').onclick = () =>
          confirmSheet('Suche ausschalten', 'Ohne Client ID und Secret gehen auch das automatische Holen von Spotify und die Künstler-Abos nicht mehr. Die Einträge auf der Box bleiben.', 'Ausschalten', async () => {
            const r = await api('/api/spotify/search', { method: 'POST', body: { clientId: '', clientSecret: '' } })
            if (!r.ok) return toast(errText(r), 'info')
            toast('Spotify-Suche ausgeschaltet')
            again()
          })
      if (sp.search) wireSpotifySync(main, sp, again, neu)
      return
    }
    shownReady = false
    if (sp.state === 'offline' && sp.hasKey) {
      main.innerHTML = card('', note(`Die Box hat kein Internet. ${OHNE_INTERNET}`))
      return
    }
    drawSteps(sp, false)
  }
  const drawSteps = (sp, forceKey) => {
    const step3 = sp.hasKey && !forceKey
    main.innerHTML = `
      ${card('Was du brauchst', `<p class="help">Die Anmeldedaten des <b>Spotify-Kontos dieser Box</b> (mit Premium) und ein Handy im selben WLAN wie die Box. Ohne Premium gibt Spotify keinen Schlüssel heraus.</p>`)}
      ${card('1 · Schlüssel holen', `<ol class="help steps">
          <li>Die Spotify-Seite öffnen und mit dem Konto <b>der Box</b> anmelden. Bist du schon mit deinem eigenen Konto angemeldet? Erst oben rechts abmelden – oder den Link in einem privaten Tab öffnen.</li>
          <li>„Generate API Key“ antippen. Fragt ein Fenster nach den Bedingungen von Spotify: das Kästchen „I accept …“ ankreuzen und „Accept“ tippen. Steht dort schon ein Schlüssel, nimm diesen und tippe <b>nicht</b> auf „Rotate API Key“: Das ersetzt ihn, und eine andere Box mit demselben Konto braucht dann auch den neuen.</li><li>Den Schlüssel mit „Copy“ kopieren und hierher zurückkommen.</li></ol>
        <div class="btns"><a class="btn primary" href="https://developer.spotify.com/dashboard/soloist" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}Spotify-Seite öffnen</a><button class="btn" id="copy">${icon('copy', 18)}Link kopieren</button></div>`)}
      ${card('2 · Schlüssel einfügen', `<div class="field"><label for="key">Schlüssel</label><input class="input mono" id="key" autocomplete="off" spellcheck="false" placeholder="Schlüssel hier einfügen"></div>
        <div class="btns"><button class="btn primary" id="savekey">Weiter</button></div>`)}
      ${step3 ? card('3 · Koppeln', `${sp.state === 'starting' ? note('Der Spotify-Player wird geladen …') : ''}${sp.state === 'broken' ? note(`Spotify geht gerade nicht. ${esc(sp.detail)}`, true) : ''}
        <p class="help">Öffne Spotify auf einem Handy <b>im selben WLAN</b>, angemeldet mit dem Konto der Box. Tippe auf das Geräte-Symbol und wähle <b>„${esc(sp.deviceName)}“</b>. Spiele kurz etwas ab.</p>
        <p class="help">Diese Seite wird von selbst grün, sobald die Box gekoppelt ist. Taucht die Box nicht auf: Ist das Handy im selben WLAN (kein Gast-WLAN, kein VPN)?</p>`) : ''}`
    // (über http:// gibt es navigator.clipboard nicht: copyText weiß sich zu helfen)
    $('#copy').onclick = () => copyText('https://developer.spotify.com/dashboard/soloist', $('#copy'))
    $('#savekey').onclick = async () => {
      const r = await api('/api/spotify/key', { method: 'POST', body: { key: $('#key').value } })
      if (!r.ok) return toast(errText(r), 'info')
      toast('Schlüssel gespeichert – Spotify startet')
      setTimeout(() => draw(), 1500)
    }
  }
  await draw()
  // (erst nachdem die neue Seite nach oben gesprungen ist)
  if (neu) setTimeout(() => $('#sp-neu')?.scrollIntoView({ block: 'center' }), 0)
  every(3000, () => draw(true))
}

/* ---------- Automatisch von Spotify holen (Smart-Sync im Fork) und Künstler-Abos ---------- */

const SYNC_INTERVALS = [[360, '6 Stunden'], [720, '12 Stunden'], [1440, '24 Stunden (empfohlen)'], [2880, '2 Tage'], [10080, '7 Tage']]
const catName = (c) => (CATS.find((x) => x[0] === c) || CATS[0])[1]

// (wie im Fork: Sperre, letzter und nächster Abgleich, jeweils mit Uhrzeit)
function syncStatusHtml(sp) {
  const st = sp.status || {}
  const blocked = sp.blocked_until || 0
  const next = Math.max(st.next || 0, blocked)
  return `${blocked ? note(esc(blockText(blocked, sp.pausen)), true) : ''}${kv([
    ['Zuletzt geholt', st.running ? 'läuft gerade …' : st.last ? whenText(st.last) : 'noch nie'],
    ...(st.text && !blocked ? [['Ergebnis', st.text]] : sp.sync.items ? [['Auf der Box', `${sp.sync.items} Einträge von Spotify`]] : []),
    ...(st.running || !next ? [] : [['Das nächste Mal', next * 1000 < Date.now() ? 'gleich' : whenText(next)]]),
  ])}`
}

// Adresse der Box in der Spotify-App eintragen, dann verbinden
const spotifySchritte = (sp, wer, knopf) => `${sp.redirectChanged ? note('Die Adresse der Box hat sich geändert. Bitte die neue Adresse aus Schritt 1 bei Spotify eintragen.', true) : ''}
      <ol class="help steps">
        <li>Auf der Spotify-Seite deine App öffnen (z. B. „ZePoBox Suche“) und bei „App details“ auf „Edit“ tippen. Bei „Redirect URIs“ diese Adresse eintragen, „Add“ und dann „Save“ tippen. Steht sie schon dort: weiter mit Schritt 2.
          <div class="sp-copy"><div><button class="btn" data-copy="${esc(sp.redirect)}">${icon('copy', 16)}<span class="mono">${esc(sp.redirect)}</span></button></div></div>
          <div class="btns"><a class="btn" href="https://developer.spotify.com/dashboard" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}Spotify-Seite öffnen</a></div></li>
        <li>„${knopf}“ antippen, ${wer} und „Zustimmen“ tippen. Danach kommst du von selbst zurück.
          <div class="btns"><button class="btn primary" id="sp-connect">${knopf}</button></div></li>
      </ol>
      <details class="help"><summary>Nicht von selbst zurückgekommen?</summary>
        <p>Die ganze Adresse aus der Adresszeile des Browsers kopieren (sie enthält „code=“) und hier einfügen:</p>
        <div class="field"><input class="input mono" id="sp-back" autocomplete="off" spellcheck="false" placeholder="Adresse einfügen"></div>
        <div class="btns"><button class="btn" id="sp-back-go">Übernehmen</button></div></details>`

// `neu`: von „Suche & Wünsche“ aus neu verbinden, und die Adresse der Box hat sich geändert
function spotifySyncHtml(sp, neu) {
  const s = sp.sync
  if (!sp.konto)
    return card(
      'Automatisch von Spotify holen',
      `<p class="help">Playlists in deinem Spotify-Konto, deren Name mit <b>„${esc(s.prefix)}“</b> beginnt (z. B. „${esc(s.prefix)} Hörspiele“), landen von selbst auf der Box – jedes Album darin als eigener Eintrag. Neue Alben in der Playlist kommen dazu, entfernte gehen. Dafür verbindest du das Spotify-Konto einmal mit der Box.</p>
      ${spotifySchritte(sp, 'mit dem Konto anmelden, dessen Playlists auf die Box sollen,', 'Mit Spotify verbinden')}`,
    )
  const lists = sp.status?.playlists || []
  return card(
    'Automatisch von Spotify holen',
    `<div class="row"><span class="lbl"><b>Verbunden${sp.konto.name ? ` als ${esc(sp.konto.name)}` : ''}</b></span></div>
    <div id="sync-status">${syncStatusHtml(sp)}</div>
    ${sp.konto.login.state === 'ok' ? (sp.konto.login.until ? `<p class="help">Die Anmeldung gilt bis ${day(sp.konto.login.until)}. Die Box erinnert dich vorher.</p>` : '') : note(`<b>${LOGIN_TITLE[sp.konto.login.state]}.</b> ${esc(loginText(sp.konto.login))}`, true)}
    ${sp.redirectChanged && (neu || sp.konto.login.state !== 'ok') ? `<div id="sp-neu">${spotifySchritte(sp, 'mit demselben Konto anmelden', 'Neu mit Spotify verbinden')}</div>` : sp.konto.login.state === 'ok' ? '' : '<div class="btns"><button class="btn primary" id="sp-connect">Neu mit Spotify verbinden</button></div>'}
    ${lists.length ? `<p class="help tight">Gefundene Playlists:</p>${lists.map(([name, cat, n]) => `<div class="row"><span class="lbl"><b>${esc(name)}</b><small>${esc(catName(cat))} · ${n} ${n === 1 ? 'Eintrag' : 'Einträge'}</small></span></div>`).join('')}` : ''}
    <div class="row"><span class="lbl"><b>Playlists automatisch holen</b><small>Aus: Es kommt nichts mehr dazu, vorhandene Einträge bleiben.</small></span><label class="switch"><input type="checkbox" id="sync-on" ${s.enabled ? 'checked' : ''} aria-label="Playlists automatisch holen"><span></span></label></div>
    <div class="field"><label for="sync-prefix">Wörter am Anfang des Playlist-Namens</label><input class="input" id="sync-prefix" maxlength="40" value="${esc(s.prefix)}" autocomplete="off"><div class="btns"><button class="btn" id="sync-save">Speichern</button></div><small>${s.prefix === sp.deviceName ? 'Das ist der Name der Box.' : `Zurück zum Namen der Box: „${esc(sp.deviceName)}“ eintragen.`}${s.earlier && s.earlier !== s.prefix ? ` Playlists mit „${esc(s.earlier)}“ am Anfang gehen weiter wie bisher.` : ''}</small></div>
    <div class="field"><label for="sync-int">Nachsehen alle</label><select class="input" id="sync-int">${SYNC_INTERVALS.map(([m, t]) => `<option value="${m}" ${m === s.interval ? 'selected' : ''}>${t}</option>`).join('')}</select><small>Seltener ist besser: Spotify erlaubt nur eine begrenzte Zahl Anfragen. Sofort: „Jetzt holen“.</small></div>
    <p class="help">Rubrik: Steht im Namen der Playlist „Hörspiel“ oder „Hörbuch“, kommen die Alben zu den Hörspielen, bei „Podcast“ oder „Radio“ zu Radio & Podcasts, sonst zur Musik.</p>
    <div class="btns"><button class="btn" id="sync-now">Jetzt holen</button><button class="btn" id="sp-disconnect">Konto trennen</button></div>
    ${s.hidden ? `<p class="help">${s.hidden} gelöschte ${s.hidden === 1 ? 'Eintrag kommt' : 'Einträge kommen'} nicht wieder. <button class="btn" id="sync-unhide">Zurückholen</button></p>` : ''}`,
  ) + conflictsHtml(sp.conflicts || [])
}

// Von Hand angelegt und auch in einer abgeglichenen Playlist („Konflikte“ im Fork)
const conflictsHtml = (list) =>
  list.length
    ? card(
        'Doppelt vorhanden',
        `<p class="help">Diese Einträge hast du von Hand auf die Box gebracht, sie stehen aber auch in einer deiner Playlists. Das automatische Holen lässt sie in Ruhe. „Automatisch verwalten“: Sie bleiben, gehen aber von der Box, sobald du sie aus der Playlist nimmst.</p>
        <div class="rows">${list.map((c, i) => `<div class="entry"><span class="lbl"><b>${esc([c.artist, c.title].filter(Boolean).join(' – '))}</b><small>auch in ${esc(c.playlists.join(', ') || 'einer Playlist')}</small></span><button class="btn" data-adopt="${i}">Automatisch verwalten</button></div>`).join('')}</div>`,
      )
    : ''

function spotifyAbosHtml(sp) {
  const n = (sp.sync.abos || []).length
  return card(
    'Künstler-Abos',
    `<p class="help">Bei einer Hörspielreihe kommen neue Folgen von selbst auf die Box: Bibliothek › Hinzufügen › Auf Spotify suchen, den Künstler öffnen und „Ganzen Künstler abonnieren“. Geht auch ohne verbundenes Konto.</p>
    <div class="btns"><button class="btn" data-go="spotifysuche">${icon('search', 18)}Auf Spotify suchen</button><button class="btn" data-go="verwaltet">Abos & Alben${n ? ` (${n} ${n === 1 ? 'Abo' : 'Abos'})` : ''}</button></div>`,
  )
}

// Zu Spotify „Zustimmen“. Zurück geht es über https zur Box: Traut dieses Gerät ihrem Zertifikat noch nicht, zeigt der
// Browser dabei eine Warnung – das sagt die Seite vorher.
async function connectSpotify({ redirect, redirectChanged }, search) {
  // (Spotify kennt die neue Adresse der Box noch nicht und zeigte nur einen Fehler auf Englisch: erst eintragen)
  if (search && redirectChanged && currentId() !== 'spotify') {
    app.spotifyNeu = true
    return go('spotify')
  }
  const r = await api('/api/spotify/konto/start', { method: 'POST', body: { suche: search } })
  if (!r.ok) return toast(errText(r), 'info')
  if (await trusts(new URL(redirect).origin)) {
    location.href = r.body.url
    return
  }
  openSheet(
    `<h2>Gleich kommt eine Warnung</h2>
    <p class="help">Nach dem „Zustimmen“ bei Spotify schreibt der Browser „Verbindung ist nicht privat“ oder „nicht sicher“. Das ist deine Box: Sie hat ihr Zertifikat selbst ausgestellt, und dieses Gerät kennt es noch nicht.</p>
    <p class="help">Tippe dort auf <b>„Erweitert“</b> (iPhone: „Details einblenden“) und dann auf <b>„Weiter zu ${esc(new URL(redirect).hostname)}“</b> (iPhone: „diese Website besuchen“).</p>
    <div class="btns"><button class="btn primary" id="sp-ok">Verstanden, weiter zu Spotify</button><button class="btn" id="sp-cert">Lieber erst das Zertifikat einrichten</button></div>`,
    (s, close) => {
      $('#sp-ok', s).onclick = () => (location.href = r.body.url)
      $('#sp-cert', s).onclick = () => {
        close()
        go('https')
      }
    },
  )
}

function wireSpotifySync(main, sp, again, neu) {
  for (const b of $$('[data-copy]', main)) b.onclick = () => copyText(b.dataset.copy, b)
  const action = async (body, okText) => {
    const r = await api('/api/spotify/sync/action', { method: 'POST', body })
    if (!r.ok) return toast(errText(r), 'info')
    toast(okText)
    again()
  }
  $('#sp-connect')?.addEventListener('click', () => connectSpotify(sp, neu))
  $('#sp-back-go')?.addEventListener('click', async () => {
    const r = await api('/api/spotify/konto/finish', { method: 'POST', body: { back: $('#sp-back').value } })
    if (!r.ok) return toast(errText(r), 'info')
    toast('Mit Spotify verbunden')
    again()
  })
  // Schalter und Auswahl wirken sofort. Getippte Wörter bleiben dabei stehen und gelten erst mit ihrem „Speichern“.
  const stand = { enabled: sp.sync.enabled, prefix: sp.sync.prefix, interval: sp.sync.interval }
  const sichern = async (change, okText) => {
    const vorher = { ...stand }
    Object.assign(stand, change)
    const r = await api('/api/spotify/sync', { method: 'POST', body: { ...stand } })
    if (!r.ok) for (const k of Object.keys(change)) stand[k] = vorher[k]
    toast(r.ok ? okText : errText(r), r.ok ? 'ok' : 'info')
    return r.ok
  }
  $('#sync-on')?.addEventListener('change', async (e) => {
    const on = e.target.checked
    if (!(await sichern({ enabled: on }, on ? 'Eingeschaltet – die Box sieht nach' : 'Ausgeschaltet'))) e.target.checked = !on
  })
  $('#sync-int')?.addEventListener('change', async (e) => {
    if (!(await sichern({ interval: Number(e.target.value) }, 'Gespeichert'))) e.target.value = stand.interval
  })
  $('#sync-save')?.addEventListener('click', async () => {
    if (await sichern({ prefix: $('#sync-prefix').value }, 'Gespeichert – die Box sieht nach')) again()
  })
  $('#sync-now')?.addEventListener('click', () => action({ action: 'now' }, 'Die Box holt Neues'))
  for (const b of $$('[data-adopt]', main)) b.onclick = () => action({ action: 'adopt', uri: sp.conflicts[Number(b.dataset.adopt)].uri }, 'Kommt jetzt automatisch von Spotify')
  $('#sync-unhide')?.addEventListener('click', () => action({ action: 'unhide' }, 'Kommen beim nächsten Mal wieder'))
  $('#sp-disconnect')?.addEventListener('click', () =>
    confirmSheet('Konto trennen', 'Die Box liest die Playlists dann nicht mehr. Die Einträge, die schon auf der Box sind, bleiben.', 'Trennen', async () => {
      const r = await api('/api/spotify/konto/end', { method: 'POST' })
      if (!r.ok) return toast(errText(r), 'info')
      toast('Konto getrennt')
      again()
    }),
  )
}

/* ---------- Einrichtung einer neuen Box (nach dem QR-Code am Display) ---------- */

async function pageSetup(main) {
  let shown = ''
  let st = await loadSettings()
  // (nur neu zeichnen, wenn sich etwas geändert hat: sonst ginge ein Tipp ins Leere)
  const show = (html) => {
    if (html === shown) return false
    shown = html
    main.innerHTML = html
    return true
  }
  const draw = async () => {
    if (currentId() !== 'einrichten') return
    const s = await loadSnap()
    if (!s) return
    if (!s.setup) {
      if (!show(card('', `<div class="now-empty"><div class="mupi-circle">${icon('check', 40)}</div><b>Die Box ist eingerichtet</b>
        <small>Alles Weitere findest du unter Bibliothek und Einstellungen.</small></div>
        <div class="btns"><button class="btn primary" data-go="inhalte">Etwas hinzufügen</button><button class="btn" data-go="start">Zur Startseite</button></div>`)))
        return
      for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
      return
    }
    const spotifyOk = s.spotify === 'ready'
    const steps = [
      {
        done: spotifyOk,
        title: 'Spotify verbinden',
        text: spotifyOk ? `Verbunden. In der Spotify-App heißt die Box „${esc(s.box_name)}“.` : s.spotify === 'offline' ? `Die Box hat kein Internet. ${OHNE_INTERNET}` : `Für Hörspiele und Musik von Spotify (Konto mit Premium). Ohne Spotify gehen ARD Sounds, Podcasts und Radio trotzdem.`,
        go: 'spotify',
        btn: spotifyOk || s.spotify === 'offline' ? 'Ansehen' : 'Einrichten',
      },
      {
        done: s.items > 0,
        title: 'Hörspiele und Musik auf die Box',
        text: s.items > 0 ? `${s.items} ${s.items === 1 ? 'Eintrag' : 'Einträge'} auf der Box. Es dürfen gern mehr werden.` : 'Ideen und Schritt-für-Schritt-Anleitung: Spotify, ARD Sounds, Podcasts, Radio oder die Einträge einer MuPiBox.',
        go: 'inhalte',
        btn: s.items > 0 ? 'Mehr hinzufügen' : 'Los geht\'s',
      },
      {
        done: app.hasPassword,
        title: 'Passwort für den PC (freiwillig)',
        text: app.hasPassword ? 'Gesetzt. Die Eltern-App geht auch am PC.' : 'Dieses Handy bleibt 180 Tage angemeldet. Mit Passwort geht die Eltern-App auch am PC.',
        go: 'passwort',
        btn: app.hasPassword ? 'Ändern' : 'Passwort setzen',
      },
      {
        done: st.diagnose_gefragt,
        title: 'Anonyme Fehlerberichte',
        text: st.diagnose_gefragt
          ? (st.diagnose_senden ? 'Ja: Die Box sendet anonyme Fehlerberichte. Jederzeit abschaltbar unter Einstellungen › Problem melden.' : 'Nein: Die Box sendet keine Fehlerberichte. Ändern unter Einstellungen › Problem melden.')
          : DIAG_KURZ,
        go: 'zustand',
        btn: 'Ansehen',
        ask: !st.diagnose_gefragt,
      },
    ]
    const next = steps.findIndex((x) => !x.done)
    const html = `
      ${card('', `<p class="help">Fast geschafft! WLAN, Name und Update sind erledigt. Jetzt noch diese Punkte – in Ruhe, du kannst jederzeit hierher zurück (Start › „Einrichtung fortsetzen“).</p>`)}
      ${steps
        .map((x, i) =>
          card(
            '',
            `<div class="setup-step${x.done ? ' done' : ''}"><span class="setup-mark">${x.done ? icon('check', 18) : i + 1}</span>
              <span class="lbl"><b>${x.title}</b><small>${x.text}</small></span></div>
            ${
              x.ask
                ? `${DIAG_FRAGE}<div class="btns"><button class="link" data-diag-info>Was wird gesendet?</button></div>`
                : `<div class="btns"><button class="btn${i === next ? ' primary' : ''}" data-go="${x.go}">${x.btn}</button></div>`
            }`,
          ),
        )
        .join('')}
      ${card('', `<p class="help">Fertig? Dann zeigt das Display die Startseite.</p><div class="btns"><button class="btn${next < 0 ? ' primary' : ''}" id="finish">Einrichtung abschließen</button></div>`)}`
    if (!show(html)) return
    for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
    for (const el of $$('[data-diag-info]', main)) el.onclick = openDiagInfo
    for (const el of $$('[data-diag]', main))
      el.onclick = async () => {
        const r = await saveSettings({ diagnose_senden: el.dataset.diag === '1', diagnose_gefragt: true })
        if (r) st = r
        draw()
      }
    $('#finish').onclick = async () => {
      const r = await api('/api/setup/done', { method: 'POST' })
      if (!r.ok) return toast(errText(r), 'info')
      toast('Die Box ist bereit')
      await loadSnap()
      go(s.items > 0 ? 'start' : 'inhalte')
    }
  }
  await draw()
  every(4000, draw)
}

/* ---------- Inhalte auf die Box bringen: Ideen und Anleitung ---------- */

async function pageContent(main) {
  const s = (await loadSnap()) || {}
  await loadMedia()
  const spotifyOk = s.spotify === 'ready'
  const offline = s.spotify === 'offline'
  const way = (title, text, buttons, extra = '') => card(title, `<p class="help">${text}</p>${extra}<div class="btns">${buttons}</div>`)
  const add = (page, label) => `<button class="btn primary" data-go="${page}">${icon(page === 'link' ? 'link' : 'search', 18)}${label}</button>`
  const ext = (href, label) => `<a class="btn" href="${href}" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}${label}</a>`
  main.innerHTML = `
    ${card('So geht es immer', `<ol class="help steps"><li>Unten eine Suche öffnen und einen Namen eingeben.</li><li>Einen Treffer antippen.</li><li>„Hinzufügen“ tippen. Die Box zeigt es sofort am Display.</li></ol>
      <p class="help">${app.media.items.length ? `Gerade sind <b>${app.media.items.length}</b> Einträge auf der Box.` : 'Gerade ist die Box noch leer.'} Einträge im selben Ordner liegen am Display hinter einem Cover.</p>`)}
    ${way(
      'Hörspiele und Musik von Spotify',
      'Alben, Playlists und Künstler – oder ein Link aus der Spotify-App (⋯ › Teilen › Link kopieren).',
      `${spotifyOk || offline ? '' : '<button class="btn primary" data-go="spotify">Erst Spotify einrichten</button>'}${add('spotifysuche', 'Auf Spotify suchen')}${add('link', 'Link einfügen')}`,
      offline ? note(`Die Box hat kein Internet. ${OHNE_INTERNET}`) : spotifyOk ? '' : note('Spotify ist noch nicht eingerichtet: Einträge lassen sich schon anlegen, spielen aber erst danach.', true),
    )}
    ${way('Podcasts und ARD Sounds', 'Kostenlos und ohne Konto, z. B. „Kakadu“ oder „Gute Nacht“. Neue Folgen kommen von selbst.', `${add('podsuche', 'Podcasts suchen')}${ext('https://www.ardaudiothek.de/', 'ARD Sounds ansehen')}`)}
    ${way('Radio', 'Kinderradio und Sender aus vielen Ländern.', add('radiosuche', 'Radio suchen'))}
    ${card(
      'Von einer MuPiBox übernehmen',
      `<p class="help">Die Datei <b>data.json</b> einer MuPiBox enthält ihre Einträge. Neue kommen dazu, vorhandene bleiben. Was die ZePoBox nicht spielen kann, wird ausgelassen und gezählt. Alles auf einmal, auch die Einstellungen: unter Einstellungen › Backup & Zurücksetzen das Backup der MuPiBox einspielen.</p>
      <div class="field"><input class="input" type="file" id="mupi-file" accept="application/json,.json"></div>
      <div class="btns"><button class="btn primary" id="mupi-go">${icon('download', 18)}Übernehmen</button></div><div id="mupi-out"></div>`,
    )}
    ${card('', `<div class="navlist">${navRow('backup')}</div><p class="help">Backup einer anderen ZePoBox einspielen: dort unter Einstellungen › Backup & Zurücksetzen herunterladen und hier zurückholen.</p>`, 'nav-card')}
    ${s.setup ? card('', `<div class="btns"><button class="btn primary" data-go="einrichten">Zurück zur Einrichtung</button></div>`) : ''}`
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  $('#mupi-go').onclick = async () => {
    const f = $('#mupi-file').files?.[0]
    if (!f) return toast('Bitte erst die data.json wählen.', 'info')
    if (f.size > 1900 * 1024) return toast('Die Datei ist zu groß.', 'info')
    const btn = $('#mupi-go')
    btn.disabled = true
    const r = await api('/api/media/import-mupibox', { method: 'POST', body: { data: await f.text() } })
    btn.disabled = false
    if (!r.ok) return toast(errText(r), 'info')
    const b = r.body
    const lines = [`<b>${b.added}</b> ${b.added === 1 ? 'Eintrag' : 'Einträge'} übernommen.`]
    if (b.known) lines.push(`${b.known} waren schon da.`)
    for (const x of b.skipped) lines.push(`Ausgelassen: ${x.count} × ${esc(x.what)}`)
    $('#mupi-out').innerHTML = note(lines.join('<br>'))
    toast(b.added ? 'Übernommen' : 'Nichts Neues dabei')
    await loadMedia()
    await loadSnap()
  }
}

/* ---------- Einstellungen ---------- */

async function pageSettings(main) {
  main.innerHTML = `<div class="search">${icon('search')}<input class="input" id="set-q" type="search" placeholder="Einstellung suchen" aria-label="Einstellung suchen" autocomplete="off"></div>
    <div id="set-hits"></div><div id="set-all" class="stack two">${GROUPS.map(([title, ids]) => card(title, `<div class="navlist">${ids.map((id) => navRow(id)).join('')}</div>`, 'nav-card')).join('')}</div>`
  mehr.wireFind(main)
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
}

async function loadSettings() {
  const r = await api('/api/settings')
  if (!r.ok) throw new Error(errText(r))
  return r.body
}
// Nur die Änderung schicken (auch in display, led, speech nur die geänderten Felder): Die Box arbeitet sie in ihren
// aktuellen Stand ein, so überschreiben sich zwei Handys nichts
async function saveSettings(change) {
  const r = await api('/api/settings', { method: 'PUT', body: change })
  if (r.ok) toast('Gespeichert')
  else toast(errText(r), 'info')
  return r.ok ? r.body : null
}

async function pageVolume(main) {
  const st = await loadSettings()
  const s = (await loadSnap()) || { volume: st.volume_start }
  const cap = s.volume_max ?? st.volume_max
  const bt = st.volume_bt_max
  const loud = st.loudness !== 'off'
  main.innerHTML = card('', `${slider('vol', 'Lautstärke jetzt', s.volume, 0, cap, 5)}
    <small class="help">Höchstens ${cap} %${s.headphones && bt != null ? ' – gerade mit Kopfhörer oder Bluetooth-Lautsprecher.' : ' (Hörschutz).'}</small>
    ${slider('volMax', 'Maximum (Hörschutz)', st.volume_max, 10, 100, 5)}<small class="help">Lauter geht es auch am Display nicht.</small>
    ${mehr.sw('vol-bt', 'Eigene Grenze für Kopfhörer', 'Gilt, solange über Bluetooth (Kopfhörer oder Lautsprecher) gespielt wird.', bt != null)}
    ${bt != null ? `${slider('volBtMax', 'Maximum für Kopfhörer', bt, 10, 100, 5)}<small class="help">Ist die Box beim Verbinden lauter, geht sie gleich auf diesen Wert herunter.</small>` : ''}
    ${mehr.sw('vol-fixed', 'Beim Start auf festen Wert setzen', 'Aus: Die Box ist nach dem Einschalten so laut wie vor dem Ausschalten.', st.volume_fixed_start)}
    ${st.volume_fixed_start ? `${slider('volStart', 'Lautstärke beim Einschalten', st.volume_start, 0, st.volume_max, 5)}<small class="help">Damit startet auch jeder neu verbundene Kopfhörer oder Bluetooth-Lautsprecher.</small>` : ''}`) +
    card('', `${mehr.sw('vol-loud', 'Lautstärke angleichen', 'Macht leise Podcasts lauter und laute leiser. Spotify bleibt, wie es ist.', loud)}
      ${loud ? `<div class="field"><label>Stärke</label>${mehr.seg('vol-mode', [['soft', 'Sanft'], ['strong', 'Kräftig']], st.loudness)}<small>Sanft lässt der Dynamik eines Hörspiels mehr Raum, kräftig gleicht stärker an.</small></div>` : ''}`)
  $('#vol-bt', main).onchange = async (e) => (await saveSettings({ volume_bt_max: e.target.checked ? Math.min(60, st.volume_max) : null })) && pageVolume(main)
  $('#vol-loud', main).onchange = async (e) => (await saveSettings({ loudness: e.target.checked ? 'soft' : 'off' })) && pageVolume(main)
  mehr.onSeg(main, 'vol-mode', async (v) => (await saveSettings({ loudness: v })) && pageVolume(main))
  $('#vol-fixed', main).onchange = async (e) => (await saveSettings({ volume_fixed_start: e.target.checked })) && pageVolume(main)
  const pct = (v) => `${v} %`
  wireSlider(main, 'vol', pct, (v) => control({ action: 'volume', value: v }))
  wireSlider(main, 'volMax', pct, async (v) => (await saveSettings({ volume_max: v })) && pageVolume(main))
  wireSlider(main, 'volBtMax', pct, async (v) => (await saveSettings({ volume_bt_max: v })) && pageVolume(main))
  wireSlider(main, 'volStart', pct, async (v) => (await saveSettings({ volume_start: v })) && pageVolume(main))
}

const IDLE = [0, 5, 10, 15, 20, 30, 45, 60, 90, 120]
const DISPLAY = [0, 1, 2, 3, 5, 10, 15, 30]
/* ---------- Home Assistant (wie im Fork: an/aus, Koppeln für 60 s, gekoppelte Home Assistants) ---------- */

const haState = { pairUntil: 0 }
const HA_SCOPES = { read: 'Anzeigen', control: 'Steuern', notify: 'Nachrichten und Ansagen', power: 'Neu starten & Ausschalten' }

// Text in die Zwischenablage; ohne HTTPS gibt es navigator.clipboard nicht – dann execCommand, sonst markieren
async function copyText(text, el) {
  try {
    if (window.isSecureContext && navigator.clipboard) {
      await navigator.clipboard.writeText(text)
      return toast('Kopiert')
    }
  } catch {}
  const area = document.createElement('textarea')
  area.value = text
  area.setAttribute('readonly', '')
  area.className = 'offscreen'
  document.body.append(area)
  area.select()
  let ok = false
  try {
    ok = document.execCommand('copy')
  } catch {}
  area.parentNode.removeChild(area)
  if (ok) return toast('Kopiert')
  if (el) window.getSelection()?.selectAllChildren(el)
  toast('Bitte den markierten Text selbst kopieren', 'info')
}

async function pageHa(main) {
  const r = await api('/api/ha')
  if (!r.ok) throw new Error(errText(r))
  drawHa(main, r.body)
}

function drawHa(main, d) {
  stopTimers()
  const on = d.enabled === true
  if (d.pairing_left > 0) haState.pairUntil = Math.max(haState.pairUntil, Date.now() + d.pairing_left * 1000)
  const state = on
    ? d.listening
      ? `<div class="status-line"><span class="dot ok"></span><span>Bereit unter <b translate="no">https://${esc(location.hostname)}:${esc(d.port)}</b></span></div>`
      : `<div class="note warn">${icon('info', 18)}<span>Die Schnittstelle startet nicht. Ein Neustart der Box hilft meist.</span></div>`
    : ''
  let html = `<section class="card"><div class="card-head"><h2>Home Assistant</h2><span class="chip ${on && d.listening ? 'ok' : ''}">${on ? 'an' : 'aus'}</span></div>${state}
    <div class="row"><span class="lbl"><b>Home Assistant erlauben</b><small>Home Assistant kann die Box dann anzeigen und steuern (Integration „MuPiBox“ über HACS). Nur im Heimnetz und verschlüsselt.</small></span>
    <label class="switch"><input type="checkbox" id="ha-on" ${on ? 'checked' : ''} aria-label="Home Assistant erlauben"><span></span></label></div></section>`
  if (on && d.listening) {
    const left = Math.max(0, Math.round((haState.pairUntil - Date.now()) / 1000))
    const key = String(d.fingerprint ?? '').replace(/(.{4})(?=.)/g, '$1 ')
    html += card('Koppeln', `<p class="help">1. In Home Assistant die Integration „MuPiBox“ hinzufügen – die Box wird gefunden, sonst die Adresse oben eingeben. 2. Den Schlüssel unten kopieren und in Home Assistant einfügen. 3. Hier „Koppeln erlauben“ tippen und in Home Assistant auf „Weiter“. 4. Den Code eingeben, den das Display der Box zeigt.</p>
      <p class="help">In Home Assistant heißt sie „MuPiBox“, weil die ZePoBox dieselbe Integration nutzt.</p>
      <div class="field"><label>Schlüssel der Box</label><p class="mono-block ha-key" id="ha-key" translate="no">${esc(key)}</p><div class="btns"><button class="btn" id="ha-copy">${icon('copy', 18)}Schlüssel kopieren</button></div>
      <small>Home Assistant fragt beim Koppeln nach diesem Schlüssel. Er beweist, dass Home Assistant mit dieser Box spricht – nie einen Schlüssel aus einer anderen Quelle einfügen.</small></div>
      <div class="btns"><button class="btn primary" id="ha-pair" ${left ? 'disabled' : ''}>${left ? `<span id="ha-left">Offen … noch ${left} s</span>` : 'Koppeln erlauben (60 s)'}</button>${left ? '<button class="btn" id="ha-pair-stop">Beenden</button>' : ''}</div>`)
    const clients = d.clients ?? []
    const scopeText = (list) => (list ?? []).map((x) => HA_SCOPES[x] ?? x).join(' · ')
    html += card('Gekoppelt', clients.length
      ? `<div class="rows">${clients.map((c, i) => `<div class="entry"><span class="avatar">${icon('home2', 18)}</span><span class="lbl"><b translate="no">${esc(c.client_name)}</b>
          <small>${esc(scopeText(c.scopes))} · seit ${esc(new Date(c.paired_at * 1000).toLocaleDateString('de-DE'))}</small></span>
          <button class="btn danger sm" data-ha-rm="${i}">Entfernen</button></div>`).join('')}</div>`
      : '<p class="help">Noch kein Home Assistant gekoppelt.</p>')
  }
  main.innerHTML = html
  const again = async (text, kind = 'ok') => {
    if (text) toast(text, kind)
    const r = await api('/api/ha')
    if (r.ok && currentId() === 'homeassistant') drawHa(main, r.body)
  }
  $('#ha-on', main).onchange = async (e) => {
    const want = e.target.checked
    e.target.disabled = true
    const r = await api('/api/ha/enabled', { method: 'POST', body: { on: want } })
    if (!r.ok || !want) haState.pairUntil = 0
    again(r.ok ? (want ? 'Home Assistant erlaubt' : 'Home Assistant aus') : errText(r), r.ok ? 'ok' : 'info')
  }
  // (die 64 Zeichen ohne die Leerzeichen der Gruppen – so nimmt Home Assistant den Schlüssel)
  $('#ha-copy', main)?.addEventListener('click', () => copyText(String(d.fingerprint ?? '').replace(/\s+/g, '').toLowerCase(), $('#ha-key', main)))
  $('#ha-pair', main)?.addEventListener('click', async () => {
    const r = await api('/api/ha/pairing', { method: 'POST', body: {} })
    if (!r.ok) return toast(errText(r), 'info')
    haState.pairUntil = Date.now() + (r.body?.expires_in ?? 60) * 1000
    again('Koppeln ist 60 s erlaubt – jetzt in Home Assistant starten')
  })
  $('#ha-pair-stop', main)?.addEventListener('click', async () => {
    await api('/api/ha/pairing', { method: 'DELETE' })
    haState.pairUntil = 0
    again('Koppeln beendet')
  })
  for (const b of $$('[data-ha-rm]', main)) {
    b.onclick = () => {
      const c = (d.clients ?? [])[Number(b.dataset.haRm)]
      if (!c) return
      confirmSheet('Kopplung entfernen?', `„${c.client_name}“ kann die Box danach nicht mehr anzeigen und steuern, bis es neu gekoppelt wird.`, 'Entfernen', async () => {
        const r = await api(`/api/ha/clients/${encodeURIComponent(c.client_id)}`, { method: 'DELETE' })
        again(r.ok ? 'Kopplung entfernt' : errText(r), r.ok ? 'ok' : 'info')
        return r
      })
    }
  }
  if (!on || !d.listening) return
  if (haState.pairUntil > Date.now()) {
    // solange Koppeln offen ist: die Restzeit jede Sekunde, danach die Liste neu (ein neues Home Assistant)
    every(1000, () => {
      const left = Math.round((haState.pairUntil - Date.now()) / 1000)
      const el = $('#ha-left', main)
      if (left > 0 && el) el.textContent = `Offen … noch ${left} s`
      else if (left <= 0) {
        haState.pairUntil = 0
        again()
      }
    })
  }
  // (eine Kopplung, die gerade am Display fertig wird: das neue Home Assistant erscheint)
  every(5000, async () => {
    const r = await api('/api/ha')
    if (r.ok && currentId() === 'homeassistant' && (r.body.clients ?? []).length !== (d.clients ?? []).length) drawHa(main, r.body)
  })
}

// Freie Anschlüsse für die Lampe (wie im Fork, ohne die von MupiHAT und Taster)
const LED_PINS = [12, 13, 22, 23, 24, 25, 26, 27]
async function pageAutoOff(main) {
  const st = await loadSettings()
  const never = (v) => (v === 0 ? 'nie' : `${v} min`)
  const pick = (list, v) => Math.max(0, list.findIndex((x) => x >= v))
  const led = { pin: 0, max: 100, min: 10, ...st.led }
  const saveLed = async (change) => {
    const saved = await saveSettings({ led: change })
    if (saved) Object.assign(led, saved.led)
    return saved
  }
  main.innerHTML = card('', `${slider('idle', 'Box ausschalten nach', pick(IDLE, st.idle_off_minutes), 0, IDLE.length - 1, 1, (i) => never(IDLE[i]))}<small class="help">Nur, wenn nichts läuft.</small>
    ${slider('disp', 'Display dunkel ohne Berührung nach', pick(DISPLAY, st.display_off_minutes), 0, DISPLAY.length - 1, 1, (i) => never(DISPLAY[i]))}
    <small class="help">Den Schlaftimer stellst du unter „Spielzeit“ oder auf der Startseite.</small>`) +
    card('Knopf an der Box', `${slider('hold', 'So lange drücken, bis die Box ausgeht', st.button_hold, 1, 5, 1, (v) => `${v} s`)}
    <details class="fold"><summary>Lampe im Knopf</summary>
    <div class="field"><label for="led-pin">Anschluss der Lampe</label><select class="input" id="led-pin">${[0, ...LED_PINS].map((p) => `<option value="${p}" ${p === led.pin ? 'selected' : ''}>${p ? `GPIO ${p}${p === 13 ? ' (MupiHAT)' : ''}` : 'keine'}</option>`).join('')}</select>
      <small>Der Anschluss gilt nach einem Neustart der Box, die Helligkeit sofort.</small></div>
    ${slider('ledMax', 'Helligkeit der Lampe, Display an', led.max, 0, 100, 5)}
    ${slider('ledMin', 'Helligkeit der Lampe, Display dunkel', led.min, 0, 100, 5)}</details>`)
  wireSlider(main, 'idle', (i) => never(IDLE[i]), (i) => saveSettings({ idle_off_minutes: IDLE[i] }))
  wireSlider(main, 'hold', (v) => `${v} s`, (v) => saveSettings({ button_hold: v }))
  wireSlider(main, 'ledMax', (v) => `${v} %`, (v) => saveLed({ max: v }))
  wireSlider(main, 'ledMin', (v) => `${v} %`, (v) => saveLed({ min: v }))
  $('#led-pin').onchange = async (e) => {
    if (await saveLed({ pin: Number(e.target.value) })) toast('Gespeichert, gilt nach dem nächsten Neustart')
  }
  wireSlider(main, 'disp', (i) => never(DISPLAY[i]), (i) => saveSettings({ display_off_minutes: DISPLAY[i] }))
}

const EP_DAYS = [['1 Monat', 30], ['3 Monate', 90], ['6 Monate', 180], ['1 Jahr', 365], ['Unbegrenzt', 0]]
const tenths = (v) => `${(v / 10).toLocaleString('de-DE')} s`

const BACK_HELP = {
  minimize: 'Minimieren: Die Musik läuft weiter, oben zeigt „Läuft gerade“, was spielt – mit einem Stopp-Knopf (Pfeil nach unten).',
  stop: 'Beenden: Die Musik stoppt, das Display geht eine Ebene zurück (Pfeil nach links).',
}
// Helligkeit & Bedienung (wie „Display & Bedienung“ im Fork): Helligkeit, abends dunkler, Rubriken, Haltezeiten, Podcasts
async function pageDisplay(main) {
  const st = await loadSettings()
  const d = { brightness: 100, night_dim: false, night_from: 19, night_to: 7, night_brightness: 40, hidden: [], ...st.display }
  const hours = (sel) => Array.from({ length: 24 }, (_, h) => `<option value="${h}" ${h === sel ? 'selected' : ''}>${h} Uhr</option>`).join('')
  const save = async (change) => {
    const saved = await saveSettings({ display: change })
    if (saved) Object.assign(d, saved.display)
    return saved
  }
  main.innerHTML =
    card('Helligkeit', `${slider('bright', 'Helligkeit', d.brightness, 10, 100, 5)}
      <small class="help">Flackert das Display? Dann wieder 100 % einstellen.</small>`) +
    toggleCard('night', 'Abends dunkler', d.night_dim, `<div id="night-box" ${d.night_dim ? '' : 'hidden'}>
      <div class="field"><label for="night-from">Ab</label><select class="input" id="night-from">${hours(d.night_from)}</select></div>
      <div class="field"><label for="night-to">Bis</label><select class="input" id="night-to">${hours(d.night_to)}</select></div>
      ${slider('nightBright', 'Helligkeit am Abend', d.night_brightness, 10, 100, 5)}</div>`) +
    card('Rubriken am Display', `${CATS.map(([id, name]) => `<div class="row"><span class="lbl"><b>${name}</b><small>${d.hidden.includes(id) ? 'ausgeblendet' : 'wird gezeigt'}</small></span><label class="switch"><input type="checkbox" data-cat="${id}" ${d.hidden.includes(id) ? '' : 'checked'} aria-label="${name} zeigen"><span></span></label></div>`).join('')}
      <small class="help">Ausgeblendete Rubriken sieht das Kind nicht mehr; die Einträge bleiben in der Bibliothek. Eine Rubrik bleibt immer.</small>
      <div id="start-cat-box"></div>`) +
    card('Weiterhören', `${slider('resume', 'Einträge unter „Weiterhören“', d.resume_count, 1, 99, 1, (v) => String(v))}
      ${moreFold('haltezeit', `${slider('listHold', 'Haltezeit für die Titelliste', d.list_hold, 5, 50, 5, tenths)}<small class="help">So lange das Cover im Player gedrückt halten, bis die Titelliste aufgeht.</small>
      ${slider('setHold', 'Haltezeit für den Einstellungszugang', d.settings_hold, 10, 100, 10, tenths)}<small class="help">So lange das WLAN-Zeichen oben rechts drücken, bis die Einstellungen aufgehen.</small>`)}`) +
    card('Zurück im Player', `<p class="help">Was der Zurück-Knopf oben links im Player auf dem Display macht.</p>
      ${mehr.seg('vol-back', [['minimize', 'Minimieren'], ['stop', 'Beenden']], d.player_back)}
      <small class="help" id="back-help">${BACK_HELP[d.player_back] || ''}</small>`) +
    card('Podcasts', `<p class="help">Wo eine Folge aufgehört wurde, was neu ist und wie weit gehört.</p>
      ${mehr.sw('ep-resume', 'An der letzten Stelle weiterhören', 'Gilt für die Folgenliste. Unter „Weiterhören“ am Display geht es immer an der gemerkten Stelle weiter.', d.episode_resume)}
      <div class="field"><label for="ep-days">Stelle merken für</label><select class="input" id="ep-days">${EP_DAYS.map(([l, v]) => `<option value="${v}" ${v === d.episode_days ? 'selected' : ''}>${l}</option>`).join('')}</select></div>
      ${mehr.sw('ep-new', 'Neue Folgen markieren', 'Ein Punkt am Podcast, bis die Folge angespielt wurde oder die Zeit um ist.', d.episode_new)}
      <div class="field"><label>Als neu markieren für</label>${mehr.seg('ep-new-days', [3, 7, 14].map((n) => [n, `${n} Tage`]), d.episode_new_days)}</div>
      ${mehr.sw('ep-progress', 'Hörstand auf dem Display zeigen', 'Ein Balken bei angefangenen Folgen, ein Haken bei zu Ende gehörten.', d.episode_progress)}`)
  mehr.onSeg(main, 'vol-back', async (v) => {
    if (await save({ player_back: v })) $('#back-help', main).textContent = BACK_HELP[v]
  })
  wireSlider(main, 'resume', (v) => String(v), (v) => save({ resume_count: v }))
  wireSlider(main, 'listHold', tenths, (v) => save({ list_hold: v }))
  wireSlider(main, 'setHold', tenths, (v) => save({ settings_hold: v }))
  for (const [id, key] of [['ep-resume', 'episode_resume'], ['ep-new', 'episode_new'], ['ep-progress', 'episode_progress']]) $(`#${id}`, main).onchange = (e) => save({ [key]: e.target.checked })
  $('#ep-days', main).onchange = (e) => save({ episode_days: Number(e.target.value) })
  mehr.onSeg(main, 'ep-new-days', (v) => save({ episode_new_days: Number(v) }))
  const pct = (v) => `${v} %`
  wireSlider(main, 'bright', pct, (v) => save({ brightness: v }))
  wireSlider(main, 'nightBright', pct, (v) => save({ night_brightness: v }))
  $('[data-toggle="night"]', main).onchange = async (e) => {
    const saved = await save({ night_dim: e.target.checked })
    e.target.checked = saved ? saved.display.night_dim : d.night_dim
    $('#night-box', main).hidden = !e.target.checked
  }
  wireFolds(main)
  $('#night-from').onchange = (e) => save({ night_from: Number(e.target.value) })
  $('#night-to').onchange = (e) => save({ night_to: Number(e.target.value) })
  // „Startet mit“: nur sichtbare Rubriken; bei einer einzigen gibt es nichts zu wählen
  const drawStart = () => {
    const shown = CATS.filter(([id]) => !d.hidden.includes(id))
    const now = shown.some(([id]) => id === d.start_category) ? d.start_category : shown[0][0]
    $('#start-cat-box', main).innerHTML = shown.length < 2 ? '' : `<div class="field"><label for="start-cat">Startet mit</label><select class="input" id="start-cat">${shown.map(([id, name]) => `<option value="${id}" ${id === now ? 'selected' : ''}>${name}</option>`).join('')}</select><small class="help">Diese Rubrik ist offen, wenn das Display startet.</small></div>`
    const el = $('#start-cat', main)
    if (el) el.onchange = () => save({ start_category: el.value })
  }
  drawStart()
  const boxes = $$('[data-cat]', main)
  for (const el of boxes)
    el.onchange = async () => {
      const hidden = boxes.filter((x) => !x.checked).map((x) => x.dataset.cat)
      if (hidden.length >= CATS.length) {
        el.checked = true
        return toast('Eine Rubrik muss bleiben.', 'info')
      }
      await save({ hidden })
      drawStart()
      el.closest('.row').querySelector('small').textContent = el.checked ? 'wird gezeigt' : 'ausgeblendet'
    }
}

// Aussehen: das Theme des Displays (wie „Theme“ in der App des Forks); wirkt sofort
async function pageTheme(main) {
  const [st, r] = await Promise.all([loadSettings(), api('/api/themes')])
  if (!r.ok) throw new Error(errText(r))
  const themes = r.body
  const draw = (current) => {
    main.innerHTML = card(
      '',
      `<p class="help tight">So sieht die Box aus. Ein Tipp stellt das Display sofort um.</p>
      <div class="themes">${themes
        .map(
          (t, i) => `<button class="theme-tile" data-i="${i}" aria-pressed="${t.id === current}">
            <span class="tp">${t.picture ? `<img src="/api/themes/${encodeURIComponent(t.id)}/background" alt="" loading="lazy">` : ''}<span class="tp-band"></span><span class="tp-cover"></span><span class="tp-name">Lumi</span></span>
            <span class="tl"><b>${esc(t.label)}</b>${t.picture ? '<small>mit Bild</small>' : ''}</span>${t.id === current ? `<span class="tick">${icon('check', 16)}</span>` : ''}</button>`,
        )
        .join('')}</div>`,
    )
    // (die Farben über das CSSOM: die Sicherheitsregeln der Seite verbieten style-Attribute)
    for (const el of $$('.theme-tile', main)) {
      const t = themes[Number(el.dataset.i)]
      for (const [k, v] of Object.entries({ bg: t.bg, band: t.band, card: t.card, ink: t.ink, accent: t.accent, btn: t.btn })) el.style.setProperty(`--t-${k}`, v)
      el.onclick = async () => {
        if (el.getAttribute('aria-pressed') === 'true') return
        const saved = await saveSettings({ theme: t.id })
        if (saved) draw(saved.theme)
      }
    }
  }
  draw(st.theme)
}

async function pagePower(main) {
  main.innerHTML = card('', `<p class="help">Die ganze Box. Was gerade läuft, merkt sie sich.</p>
    <div class="btns"><button class="btn primary" id="reboot">${icon('sync', 18)}Neu starten</button><button class="btn danger" id="off">${icon('power', 18)}Ausschalten</button></div>`)
    + card('Display & Dienste', `<div class="rows">
      <div class="entry"><span class="lbl"><b>Spotify neu starten</b><small>Wenn Spotify hängt. Was über Spotify läuft, hört auf; in etwa zehn Sekunden ist es wieder bereit.</small></span><button class="btn" id="re-spotify">Starten</button></div>
      <div class="entry"><span class="lbl"><b>Display und Player neu starten</b><small>Nur das Programm, nicht die ganze Box. Dauert ein paar Sekunden.</small></span><button class="btn" id="re-app">Starten</button></div></div>`)
  $('#re-spotify').onclick = async () => {
    const r = await api('/api/control', { method: 'POST', body: { action: 'restart_spotify' } })
    toast(r.ok ? 'Spotify startet neu' : errText(r), r.ok ? 'ok' : 'info')
  }
  $('#re-app').onclick = () =>
    confirmSheet('Display und Player neu starten', 'Was gerade läuft, hört kurz auf. Diese Seite ist ein paar Sekunden nicht erreichbar.', 'Neu starten', async () => {
      const r = await api('/api/control', { method: 'POST', body: { action: 'restart_app' } })
      toast(r.ok ? 'Startet neu' : errText(r), r.ok ? 'ok' : 'info')
    }, false)
  $('#reboot').onclick = () => confirmSheet('Neu starten', 'Die Box jetzt neu starten?', 'Neu starten', () => control({ action: 'reboot' }, 'Die Box startet neu …', 'info'), false)
  $('#off').onclick = () => confirmSheet('Ausschalten', 'Die Box jetzt ausschalten? Einschalten geht dann nur an der Box.', 'Ausschalten', () => control({ action: 'poweroff' }, 'Die Box geht aus.', 'info'))
}

async function pageBt(main) {
  const r = await api('/api/bt')
  if (!r.ok) throw new Error(errText(r))
  const st = await loadSettings()
  btAuto = st.bt_auto
  outPick = st.display.output_picker
  drawBt(main, r.body, [])
}
let btAuto = false
let outPick = true
function drawBt(main, bt, found, scanning = false) {
  // (inzwischen auf einer anderen Seite: nichts mehr zeichnen)
  if (!main.isConnected) return
  main.innerHTML = `${card('', `<div class="row"><span class="lbl"><b>Bluetooth</b><small>${bt.antwort === false ? 'Antwortet gerade nicht. Bleibt das so, starte die Box neu.' : 'Für Kopfhörer und Lautsprecher'}</small></span>
      <label class="switch"><input type="checkbox" id="bt-on" ${bt.powered ? 'checked' : ''} aria-label="Bluetooth"><span></span></label></div>
      ${bt.powered ? mehr.sw('bt-auto', 'Automatisch verbinden', 'Gekoppelte Kopfhörer verbinden sich von selbst, wenn sie angehen.', btAuto) : ''}
      <div class="btns"><button class="btn" data-go="lautstaerke">${icon('vol', 18)}Lautstärkegrenze für Kopfhörer</button></div>`)}
    ${bt.powered ? card('Gekoppelte Geräte', bt.paired.length ? `<div class="rows">${bt.paired.map((d) => `<div class="entry net"><span class="avatar">${icon('phones', 18)}</span>
        <span class="lbl"><b>${esc(d.name)}</b><small>${d.connected ? 'verbunden' : 'nicht verbunden'}${d.battery != null ? `<span class="${d.battery <= 20 ? 'bt-low' : ''}"> · ${d.battery} %</span>` : ''}</small></span>
        <button class="btn" data-bt="${d.connected ? 'disconnect' : 'connect'}" data-mac="${esc(d.mac)}">${d.connected ? 'Trennen' : 'Verbinden'}</button>
        <button class="btn" data-bt="remove" data-mac="${esc(d.mac)}">Entfernen</button></div>`).join('')}</div>` : '<p class="help">Noch keine Geräte gekoppelt.</p>') : ''}
    ${bt.powered ? card('Neue Kopfhörer finden', `<p class="help">1. Kopfhörer einschalten und den Knopf lange drücken, bis er blinkt.<br>2. Hier „Suchen“ tippen.</p>
        <div class="btns"><button class="btn primary" id="bt-scan" ${scanning ? 'disabled' : ''}>${icon('search', 18)}${scanning ? 'Suche …' : 'Suchen'}</button></div>
        ${found.length ? `<div class="rows">${found.map((d) => `<div class="entry"><span class="avatar">${icon('bt', 18)}</span><span class="lbl"><b>${esc(d.name)}</b><small>${esc(d.mac)}</small></span>
          <button class="btn primary" data-bt="pair" data-mac="${esc(d.mac)}">Koppeln</button></div>`).join('')}</div>` : ''}`) : ''}
    ${card('Am Display', mehr.sw('out-pick', 'Box oder Kopfhörer am Display wählen', 'Das Kind tippt im Player auf die Lautstärke und wählt.', outPick))}`
  $('#out-pick', main).onchange = async (e) => {
    const saved = await saveSettings({ display: { output_picker: e.target.checked } })
    if (saved) outPick = saved.display.output_picker
  }
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  $('#bt-auto', main)?.addEventListener('change', async (e) => {
    const saved = await saveSettings({ bt_auto: e.target.checked })
    if (saved) btAuto = saved.bt_auto
  })
  // (überall nur im eigenen Feld suchen: Die Antwort der Box kann kommen, wenn längst eine andere Seite offen ist)
  $('#bt-on', main).onchange = async (e) => {
    const r = await api('/api/bt', { method: 'POST', body: { action: e.target.checked ? 'on' : 'off' } })
    if (r.ok) return drawBt(main, r.body, [])
    toast(errText(r), 'info')
    // (nicht geklappt: der Schalter zeigt wieder, wie es wirklich ist)
    e.target.checked = bt.powered
    const jetzt = await api('/api/bt')
    if (jetzt.ok) drawBt(main, jetzt.body, found)
  }
  $('#bt-scan', main)?.addEventListener('click', async () => {
    drawBt(main, bt, [], true)
    const r = await api('/api/bt', { method: 'POST', body: { action: 'scan' } })
    drawBt(main, bt, r.ok ? r.body.found : [])
    if (r.ok && !r.body.found.length) toast('Nichts gefunden', 'info')
  })
  for (const b of $$('[data-bt]', main)) {
    b.onclick = async () => {
      const run = async () => {
        b.disabled = true
        const r = await api('/api/bt', { method: 'POST', body: { action: b.dataset.bt, mac: b.dataset.mac } })
        if (!r.ok) {
          b.disabled = false
          return toast(errText(r), 'info')
        }
        drawBt(main, r.body, b.dataset.bt === 'pair' ? found.filter((d) => d.mac !== b.dataset.mac) : found)
      }
      if (b.dataset.bt === 'remove') confirmSheet('Entfernen', 'Dieses Gerät entfernen? Danach muss es neu gekoppelt werden.', 'Entfernen', run)
      else run()
    }
  }
}

async function pageWifi(main) {
  const r = await api('/api/wifi')
  // (inzwischen auf einer anderen Seite, z. B. während die Box sich verbunden hat: nichts mehr zeichnen)
  if (currentId() !== 'wlan') return
  if (!r.ok) throw new Error(errText(r))
  const w = r.body
  main.innerHTML = `${card('', kv([['Verbunden mit', w.ssid || 'keinem WLAN'], ['Adresse der Box', `${w.host}.local`], ['IP-Adresse', w.ip]]))}
    ${note('Box und Handy müssen im selben WLAN sein. Wechselst du hier, wechsle danach auch am Handy.')}
    ${card('WLANs in der Nähe', `<div class="rows">${w.networks.map((n, i) => `<div class="entry net"><span class="avatar">${icon('wifi', 18)}</span>
        <span class="lbl"><b>${esc(n.ssid)}${n.secured ? ' 🔒' : ''}</b><small>${esc([n.current ? 'verbunden' : n.saved ? 'gespeichert' : '', n.signal != null ? `Empfang ${n.signal >= 60 ? 'gut' : n.signal >= 35 ? 'mittel' : 'schwach'}` : 'nicht in Reichweite'].filter(Boolean).join(' · '))}</small></span>
        ${n.current ? '' : `<button class="btn" data-net="${i}">Verbinden</button>`}${n.saved && n.secured ? `<button class="btn" data-pw="${i}">Passwort ändern</button>` : ''}${n.saved ? `<button class="btn danger" data-forget="${i}">Löschen</button>` : ''}</div>`).join('')}</div>
      <div class="btns"><button class="btn" id="w-reload">${icon('search', 18)}Neu suchen</button><button class="btn" id="w-other">${icon('plus', 18)}Anderes WLAN</button><button class="btn" id="w-restart">${icon('sync', 18)}WLAN neu starten</button></div>`)}
    ${
      w.onboard && (w.stick || w.onboardOff)
        ? card(
            '',
            `<details class="fold"><summary>Mehr</summary><div class="row"><span class="lbl"><b>Eingebautes WLAN</b><small>Aus: Die Box nutzt nur den WLAN-Stick. Ohne Stick bleibt es immer an.</small></span>
            <label class="switch"><input type="checkbox" id="w-onboard" ${w.onboardOff ? '' : 'checked'} aria-label="Eingebautes WLAN"><span></span></label></div></details>`,
          )
        : ''
    }`
  // WLAN-Passwort: Das Fenster bleibt offen, bis die Box verbunden ist; die Meldung steht direkt darunter.
  // `ssid` null: Name eingeben (verstecktes WLAN); `open`: ohne Passwort geht auch (offenes WLAN)
  const connectSheet = ({ title, help = '', ssid = null, saved = null, open = false, button = 'Verbinden' }) =>
    openSheet(
      `<h2>${esc(title)}</h2>${help ? `<p class="help tight">${esc(help)}</p>` : ''}
      ${ssid === null ? `<div class="field"><label for="w-ssid">Name des WLANs</label><input class="input" id="w-ssid" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" maxlength="32"><small>Genau wie am Router, auch Groß- und Kleinschreibung.</small></div>` : ''}
      <div class="field"><label for="w-pw">${open ? 'WLAN-Passwort (leer: offenes WLAN)' : 'WLAN-Passwort'}</label><input class="input" id="w-pw" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" maxlength="63"><small>Mindestens 8 Zeichen. Groß- und Kleinschreibung zählen.</small></div>
      <p class="help tight wifi-msg" id="w-msg" role="status" aria-live="polite"></p>
      <div class="btns"><button class="btn primary" id="w-go">${esc(button)}</button></div>`,
      (s, close) => {
        const say = (text, bad = false) => {
          const m = $('#w-msg', s)
          m.textContent = text
          m.classList.toggle('bad', bad)
        }
        $('#w-go', s).onclick = async () => {
          const name = ssid ?? $('#w-ssid', s).value
          const password = $('#w-pw', s).value
          if (!name.trim()) return say('Bitte den Namen des WLANs eingeben.', true)
          if ((password || !open) && password.length < 8) return say('Ein WLAN-Passwort hat mindestens 8 Zeichen.', true)
          const go = $('#w-go', s)
          go.disabled = true
          say(`Verbinde mit „${name}“ … Das dauert bis zu einer halben Minute.`)
          const res = await api('/api/wifi/connect', { method: 'POST', body: { ssid: name, password, secured: password !== '', saved: saved ?? w.networks.find((n) => n.ssid === name)?.saved ?? null } })
          go.disabled = false
          if (!res.ok) return say(errText(res), true)
          close()
          toast('Verbunden')
          pageWifi(main)
        }
      },
    )
  $('#w-reload', main).onclick = () => pageWifi(main)
  // Anderes WLAN: eins, das seinen Namen nicht zeigt, oder per WPS-Taste am Router (wie am Display)
  $('#w-other', main).onclick = () =>
    openSheet(
      `<h2>Anderes WLAN</h2>
      <div class="navlist"><button class="navrow" id="w-hidden"><span class="tile">${icon('wifi', 18)}</span><span class="lbl"><b>Verstecktes WLAN</b><small>Das WLAN zeigt seinen Namen nicht: Name und Passwort eingeben.</small></span></button>
      <button class="navrow" id="w-wps"><span class="tile">${icon('wifi', 18)}</span><span class="lbl"><b>WPS</b><small>Ohne Passwort: Die Box wartet 2 Minuten, bis du am Router die WPS-Taste drückst.</small></span></button></div>`,
      (s) => {
        $('#w-hidden', s).onclick = () => connectSheet({ title: 'Verstecktes WLAN', help: 'Für ein WLAN, das seinen Namen nicht zeigt.', open: true })
        $('#w-wps', s).onclick = async () => {
          const res = await api('/api/wifi/wps', { method: 'POST' })
          if (!res.ok) return toast(errText(res), 'info')
          openSheet(
            `<h2>WPS</h2><p class="help tight">Drücke jetzt am Router die WPS-Taste (bei der Fritz!Box: „WPS“ oder „Connect“ kurz drücken). Die Box wartet 2 Minuten und zeigt am Display, wie lange noch.</p>
            <p class="help tight">Ist die Box danach in einem anderen WLAN als dieses Handy, ist sie hier nicht mehr erreichbar.</p>
            <div class="btns"><button class="btn primary" id="w-ok">OK</button></div>`,
            (s2, close) => ($('#w-ok', s2).onclick = () => (close(), pageWifi(main))),
          )
        }
      },
    )
  $('#w-restart', main).onclick = () =>
    confirmSheet('WLAN neu starten', 'Die Verbindung ist für einen Moment weg. Danach verbindet sich die Box von selbst wieder, das dauert etwa eine halbe Minute.', 'Neu starten', async () => {
      const res = await api('/api/wifi/restart', { method: 'POST' })
      toast(res.ok ? 'Das WLAN der Box startet neu …' : errText(res), res.ok ? 'ok' : 'info')
    })
  for (const b of $$('[data-pw]', main)) {
    const n = w.networks[Number(b.dataset.pw)]
    b.onclick = () => connectSheet({ title: n.ssid, help: 'Neues Passwort, zum Beispiel nach einer Änderung am Router. Die Box verbindet sich gleich damit.', ssid: n.ssid, saved: n.saved, button: 'Speichern und verbinden' })
  }
  $('#w-onboard', main)?.addEventListener('change', async (e) => {
    const res = await api('/api/wifi/onboard', { method: 'POST', body: { off: !e.target.checked } })
    if (!res.ok) toast(errText(res), 'info')
    else toast(e.target.checked ? 'Eingebautes WLAN ist an' : 'Eingebautes WLAN ist aus')
    pageWifi(main)
  })
  for (const b of $$('[data-net]', main)) {
    const n = w.networks[Number(b.dataset.net)]
    // (gespeicherte und offene WLANs ohne Passwort-Frage)
    b.onclick = () => (n.saved || !n.secured ? wifiConnect(main, { ssid: n.ssid, password: '', secured: false, saved: n.saved }) : connectSheet({ title: n.ssid, ssid: n.ssid }))
  }
  for (const b of $$('[data-forget]', main)) {
    const n = w.networks[Number(b.dataset.forget)]
    b.onclick = () =>
      confirmSheet(
        'WLAN löschen',
        n.current
          ? `„${n.ssid}“ löschen? Die Box ist dann ohne Internet und vom Handy nicht mehr erreichbar. Neu verbinden geht nur am Display der Box.`
          : `„${n.ssid}“ löschen? Die Box verbindet sich dann nicht mehr von selbst damit.`,
        'Löschen',
        async () => {
          const res = await api('/api/wifi/forget', { method: 'POST', body: { name: n.saved } })
          if (!res.ok) toast(errText(res), 'info')
          pageWifi(main)
        },
      )
  }
}
async function wifiConnect(main, body) {
  toast(`Verbinde mit „${body.ssid}“ …`, 'stand')
  const r = await api('/api/wifi/connect', { method: 'POST', body })
  if (r.ok) toast('Verbunden')
  else toast(errText(r), 'info')
  pageWifi(main)
}

// Platz auf der SD-Karte (GB wie auf der Karte aufgedruckt: 1 GB = 1 Milliarde Bytes)
function storageCard(s) {
  if (!s) return ''
  const gb = (n) => `${(n / 1e9).toLocaleString('de-DE', { minimumFractionDigits: 1, maximumFractionDigits: 1 })} GB`
  const used = Math.round((1 - s.free / s.total) * 100)
  const small = s.card && s.total < s.card * 0.8
  return card(
    '',
    `<div class="bar"><div class="slider-head"><b>SD-Karte</b><span class="value-pill">${used} %</span></div><div class="track"><i data-w="${used}"></i></div><small>${gb(s.free)} frei von ${gb(s.total)}</small></div>
    ${small ? note(`Die Karte hat ${gb(s.card)}, die Box nutzt davon nur ${gb(s.total)}. Starte sie einmal neu. Bleibt es dabei, schreibe die Karte neu.`, true) : s.free < 5e8 ? note('Auf der SD-Karte ist kaum noch Platz.', true) : ''}`,
  )
}

async function pageAbout(main) {
  const r = await api('/api/info')
  if (!r.ok) throw new Error(errText(r))
  const i = r.body
  main.innerHTML = `${card('Name der Box', `<p class="help">So heißt die Box überall: in der Spotify-App, am Display (Update, Neustart, Ausschalten), hier in der Eltern-App und in Home Assistant. Zum Übernehmen startet die Box kurz neu.</p>
      <div class="field"><label for="box-name">Name</label><input class="input" id="box-name" maxlength="30" value="${esc(i.name)}" autocomplete="off"></div>
      <div class="btns"><button class="btn primary" id="name-save">Speichern</button></div>`)}
    ${card('', `<details class="fold" ${i.host_im_netz ? 'open' : ''}><summary>Adresse ändern (bei mehreren Boxen)</summary><p class="help">Unter dieser Adresse öffnest du die Eltern-App im Heimnetz. Mehrere Boxen dürfen gleich heißen, aber jede braucht ihre eigene Adresse. Erlaubt sind a–z, Ziffern und Bindestrich.</p>
      ${i.host_im_netz ? note(`<b>${esc(i.host)}.local</b> gibt es in deinem Heimnetz schon. Diese Box ist gerade unter <b>${esc(i.host_im_netz)}.local</b> erreichbar. Gib ihr am besten eine eigene Adresse.`, true) : ''}
      <div class="field"><label for="box-host">Adresse (ohne „.local“)</label><input class="input mono" id="box-host" maxlength="30" value="${esc(i.host)}" autocomplete="off" autocapitalize="none" spellcheck="false"></div>
      <div class="btns"><button class="btn primary" id="host-save">Speichern</button></div></details>`)}
    ${card('', kv([['Version', versionText(i.build && i.build !== i.version ? `${i.version} (${i.build})` : i.version, i.date)], ['Adresse', `${i.host_im_netz || i.host}.local`], ['IP-Adresse', i.ip], ['WLAN', i.ssid], ['Angemeldete Geräte', String(i.sessions)]]))}
    ${storageCard(i.storage)}
    ${card('', `<div class="navlist">${navRow('rechtliches')}</div>`, 'nav-card')}`
  for (const el of $$('[data-w]', main)) el.style.setProperty('--w', `${el.dataset.w}%`)
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  $('#host-save').onclick = () => {
    const host = $('#box-host').value.trim().toLowerCase().replace(/\.local$/, '')
    if (host === i.host) return toast('Das ist schon die Adresse der Box.', 'info')
    if (!/^[a-z0-9]([a-z0-9-]{0,28}[a-z0-9])$/.test(host) || !/[a-z]/.test(host)) return toast('Bitte 2 bis 30 Zeichen: a–z, Ziffern und Bindestrich.', 'info')
    confirmSheet('Adresse ändern', `Die Eltern-App ist dann unter ${host}.local erreichbar, nicht mehr unter ${i.host}.local. Dort meldest du dich einmal neu an. Der Name „${i.name}“ bleibt.`, 'Ändern', async () => {
      toast('Wird geändert …')
      const r = await api('/api/adresse', { method: 'POST', body: { adresse: host } })
      if (!r.ok) return toast(errText(r), 'info')
      const url = `${location.protocol}//${r.body.host}.local${location.port ? `:${location.port}` : ''}/`
      openSheet(`<h2>Neue Adresse</h2><p class="help">Die Box startet kurz neu und ist in etwa einer halben Minute hier erreichbar:</p>
        <div class="btns"><a class="btn primary mono" id="host-link" href="${esc(url)}">${esc(url)}</a></div>
        <p class="help">Lesezeichen und das Symbol auf dem Startbildschirm bitte neu anlegen. Hast du Spotify verbunden, steht auf der Spotify-Seite, falls dort eine neue Adresse einzutragen ist. Ging es über die IP-Adresse (${esc(i.ip)}), geht das weiter.</p>`)
    })
  }
  $('#name-save').onclick = async () => {
    const name = $('#box-name').value.trim()
    if (!name) return toast('Der Name braucht mindestens ein Zeichen.', 'info')
    if (name === i.name) return toast('Das ist schon der Name der Box.', 'info')
    const r = await api('/api/name', { method: 'POST', body: { name } })
    if (!r.ok) return toast(errText(r), 'info')
    if (app.snap) app.snap.box_name = name
    renderChrome('ueber')
    toast(r.body?.restart ? `Gespeichert. Die Box startet kurz neu und heißt dann „${name}“.` : 'Gespeichert')
  }
}

async function pageUpdates(main) {
  main.innerHTML = '<div id="upd-box"></div>'
  await zepoboxUpdateCard($('#upd-box', main))
}
// Update-Kanäle wie auf der MuPiBox: Name, Farbe, wofür
const KANAL = {
  stabil: ['Stabil', 'ok', 'Die geprüfte Version für den Alltag.'],
  dev: ['Entwicklung', 'warn', 'Der allerneueste Stand. Kann Fehler haben.'],
  tag: ['Fester Entwicklungsstand', 'warn', 'Ein festgehaltener Entwicklungsstand mit Namen.'],
}
// Die Box des Entwicklers testet sich gerade selbst (docs/poweruser-konzept.md): Das Update führt zurück
function testmodusCard(main, u) {
  main.innerHTML = card('ZePoBox', `${kv([['Installiert', versionText(u.installed, u.installed_date)]])}
    ${note('Diese Box testet sich gerade selbst (Entwickler-Modus) und hat erfundene Testdaten. „Jetzt aktualisieren“ bringt sie zurück: Programm, Bibliothek und Einstellungen genau wie davor.', true)}
    <div class="btns"><button class="btn primary" id="upd">${icon('download', 18)}Jetzt aktualisieren</button></div>
    <p class="help">Die Sicherheits-Updates des Betriebssystems holt die Box in diesem Modus nicht.</p>`)
  $('#upd').onclick = () =>
    confirmSheet('Aktualisieren', 'Die Box verlässt den Entwickler-Modus und hat danach wieder alles wie davor. Die Testdaten verschwinden.', 'Aktualisieren', () => updateStarten(main, { channel: 'dev', name: '' }), false)
}

// Stand des Betriebssystems in der Karte „Updates“; ohne neue ZePoBox mit dem Knopf „Aktualisieren“. `gesehen`: Die
// Seite hat den Lauf selbst mitverfolgt und sagt am Ende, wie er ausging
function systemTeil(s, fresh, gesehen, vorher) {
  const stand = s.erfolg ? `System-Stand vom ${systemTag(s)}` : 'System-Stand: noch keine Sicherheits-Updates geholt'
  const warum = {
    uhr: 'Die Uhr der Box war noch nicht gestellt.',
    platz: 'Auf der Speicherkarte war zu wenig Platz.',
    netz: 'Die Box kam nicht ins Internet.',
    paket: 'Ein Teil ließ sich nicht einspielen.',
    belegt: 'Ein Update der ZePoBox lief noch.',
    testmodus: 'Die Box ist im Testmodus, dann wird das Betriebssystem nicht aktualisiert.',
  }[s.grund]
  const laeuft = s.zustand === 'laeuft'
  const zeilen = (s.ausgabe || []).join('\n')
  const schritt = zeilen.includes('Sicherheits-Updates einspielen') ? 'Die Updates werden eingespielt.' : zeilen.includes('Sicherheits-Updates laden') ? 'Die Updates werden geladen.' : zeilen.includes('Liste der Sicherheits-Updates') ? 'Die Liste der Updates wird geholt.' : 'Die Box bereitet sich vor.'
  const lage = laeuft
    ? `Das System wird gerade aktualisiert. ${schritt}`
    : s.wartet
      ? 'Die Sicherheits-Updates sind vorgemerkt. Sie kommen gleich oder beim nächsten Einschalten.'
      : gesehen && s.erfolg && s.erfolg !== vorher
        ? 'Fertig: Die Sicherheits-Updates sind eingespielt.'
        : warum
          ? `Das letzte Mal hat es nicht geklappt. ${warum}`
          : gesehen
            ? 'Es ging nicht los. Bitte noch einmal auf „Aktualisieren“ tippen.'
            : ''
  const hinweis = laeuft ? ' Musik kann dabei weiterlaufen. Bitte nicht den Stecker ziehen.' : ''
  const knopf = fresh || laeuft || s.wartet ? '' : `<div class="btns"><button class="btn${systemAlt(s) ? ' primary' : ''}" id="sys-go">${icon('download', 18)}Aktualisieren</button></div>`
  return `<p class="help">${esc(stand)}. ${lage}${hinweis}</p>${knopf}`
}
// Solange etwas ansteht oder läuft, frischt sich nur dieser Teil auf
// (`vorher`: der letzte Erfolg, als die Seite zu schauen begann; „Fertig“ gibt es nur, wenn er sich geändert hat)
function systemZeigen(main, s, fresh, gesehen = false, vorher = s.erfolg) {
  const box = $('#sys-teil', main)
  if (!box) return
  box.innerHTML = systemTeil(s, fresh, gesehen, vorher)
  const go = $('#sys-go', box)
  if (go)
    go.onclick = async () => {
      const r = await api('/api/system-update', { method: 'POST' })
      if (!r.ok) return toast(errText(r), 'info')
      systemStand = null
      systemZeigen(main, { ...s, wartet: true }, fresh, false, s.erfolg)
    }
  if (s.wartet || s.zustand === 'laeuft')
    setTimeout(async () => {
      if (!box.isConnected) return
      const r = await api('/api/system-update')
      if (box.isConnected) systemZeigen(main, r.ok ? r.body : s, fresh, true, vorher)
    }, 3000)
}

async function updateStarten(main, body, u = {}) {
  const r = await api('/api/update', { method: 'POST', body })
  if (!r.ok) return void toast(errText(r), 'info')
  main.innerHTML = card('', '<div class="loading"><p>Update läuft. Das dauert 5 bis 15 Minuten. Bitte die Box nicht ausschalten. Diese Seite lädt sich danach von selbst neu.</p></div>')
  // Erst neu laden, wenn eine andere Version läuft oder das Update ein Ergebnis hat (die alte Version antwortet
  // noch eine Weile, ein frühes Neuladen zeigte wieder die alte Version)
  // (Entwickler-Modus: Er kommt mit derselben Version zurück, dann wie bisher nach einer Weile neu laden)
  const start = Date.now()
  let lange = false
  let tries = 0
  every(5000, async () => {
    const s = await api('/api/update?stand=1')
    if (s.ok && !u.installed && ++tries > 2) return location.reload()
    if (s.ok && u.installed && (s.body.installed !== u.installed || s.body.result_time !== u.result_time)) return location.reload()
    if (!lange && Date.now() - start > 15 * 60 * 1000) {
      lange = true
      main.innerHTML = card('', note('Das dauert länger als sonst. Bitte am Display nachsehen.', true))
    }
  })
  return true
}

async function zepoboxUpdateCard(main) {
  main.innerHTML = card('', '<p class="help">Frage GitHub nach einer neuen Version …</p>')
  const r = await api('/api/update')
  // (inzwischen woanders: Eine späte Antwort gehört zu einer Seite, die es nicht mehr gibt)
  if (!main.isConnected) return
  if (!r.ok) throw new Error(errText(r))
  const u = r.body
  if (u.testmodus) return testmodusCard(main, u)
  const sr = await api('/api/system-update')
  if (!main.isConnected) return
  const sys = sr.ok ? sr.body : null
  const from = u.installed_from
  const [ownName] = KANAL[u.channel]
  const row = (id) => {
    const [label, color, info] = KANAL[id]
    const v = u.channels.find((x) => x.kanal === id)
    const chip = `<span class="chip ${color}">${label}</span>`
    const own = id === u.channel ? ' <b class="own">Von hier kommen deine Updates.</b>' : ''
    if (!v) return `<div class="entry kanal"><span class="lbl"><span>${chip}</span><small>${info} Gibt es noch nicht.${own}</small></span></div>`
    const same = v.version === u.installed && from.kanal === id && (from.name || '') === v.name
    const older = !same && Date.parse(v.datum) < Date.parse(u.installed_date)
    const news = u.available && !u.left && id === u.channel && !older
    const broken = u.broken_version === v.version
    return `<div class="entry kanal"><span class="lbl"><span>${chip} <b>${esc(v.name || v.version)}</b></span>
        <small>${esc(versionText(v.name ? v.version : '', v.datum).replace(/^ · /, ''))}<br>${info}${own}${broken ? ' <b>Lief auf dieser Box nicht.</b>' : ''}</small></span>
      <button class="btn sm${news && !broken ? ' primary' : ''}" data-kanal="${id}">${same ? 'Neu installieren' : older ? 'Installieren (älter)' : news ? 'Aktualisieren' : 'Installieren'}</button></div>`
  }
  // Hat das letzte Update nicht geklappt, steht es einen Tag lang hier (lief die Version nicht: siehe `broken`)
  const nichts = 'An deiner Box hat sich nichts geändert. Ist die Box online? Dann einfach noch einmal versuchen.'
  const gescheitert = {
    laden: `Das letzte Update ließ sich nicht laden. ${nichts}`,
    einspielen: `Das letzte Update hat nicht geklappt. ${nichts}`,
    zurueck: u.broken ? '' : 'Die gewählte Version lief auf deiner Box nicht. Es läuft wieder die, die du davor hattest.',
  }[u.result]
  const failed = gescheitert && Date.now() / 1000 - u.result_time < 86400 ? note(gescheitert, true) : ''
  // Der Rückweg: die Version, die davor lief (eigene Zeile: Wer Ärger hat, sucht nicht unter „Andere Versionen“)
  const back = u.previous
  const backFold = back
    ? `<details class="fold" data-fold="zurueck" ${moreOpen.has('zurueck') ? 'open' : ''}><summary>Seit dem Update stimmt etwas nicht?</summary>
    <div class="rows"><div class="entry kanal"><span class="lbl"><span><b>Vorige Version</b> ${esc(back.name)}</span>
        <small>${esc(versionText(back.version, back.datum))}</small></span>
      <button class="btn sm" data-kanal-zurueck>Vorige Version holen</button></div></div></details>`
    : ''
  // (bis dev-0.0.18 weiß die Box nichts vom Rückweg: Sie bietet die neue Version gleich wieder an)
  const danach = back && /^dev-(0\.0\.(\d|1[0-8])|\d{4}-.*)$/.test(back.name) ? 'Bietet dir die Box danach gleich wieder ein Update an, warte damit, bis es eine neuere Version gibt.' : 'Die nächste neue Version wird dir wieder angeboten.'
  // Oben ein Satz und höchstens ein Knopf, alles andere zugeklappt
  const own = u.channels.find((x) => x.kanal === u.channel)
  const older = own && Date.parse(own.datum) < Date.parse(u.installed_date)
  const fresh = u.reachable && u.latest && u.available && !u.broken && !u.left && own && !older
  const name = [KANAL[from.kanal][0], from.name && from.name !== KANAL[from.kanal][0] ? from.name : ''].filter(Boolean).join(' ')
  const answer = !u.reachable
    ? note(u.blocked_until ? `GitHub nimmt gerade keine weiteren Anfragen aus deinem Heimnetz an (höchstens 60 in der Stunde). Ab ${new Date(u.blocked_until * 1000).toLocaleTimeString('de-DE', { timeStyle: 'short' })} Uhr geht es wieder.` : 'GitHub ist gerade nicht erreichbar. Ist die Box online?', true)
    : !u.latest
      ? note(`Unter „${ownName}“ gibt es noch keine Version.`)
      : u.broken
        ? note('Die neueste Version lief auf deiner Box nicht. Sie ist von selbst zur vorigen zurückgekehrt. Am besten auf die nächste Version warten.', true)
        : u.left
          ? note('Du bist zur vorigen Version zurückgegangen. Sobald es eine neuere gibt, steht sie hier.')
          : fresh
          ? `<div class="btns"><button class="btn primary" data-kanal-go="${u.channel}">${icon('download', 18)}Aktualisieren</button></div><p class="help">Dauert 5 bis 15 Minuten. Bitte nicht ausschalten. Gleich danach holt die Box auch die Sicherheits-Updates des Betriebssystems.</p>`
          : ''
  // Eine zugeklappte Zeile: was das Update bringt, danach, was es gebracht hat (die Box wählt aus, src/kanal.rs)
  const { versionen = [], weitere = 0 } = u.news || {}
  const mehrere = versionen.length > 1 || weitere > 0
  const neu = versionen.length
    ? `<details class="fold" data-fold="neu" ${moreOpen.has('neu') ? 'open' : ''}><summary>Was ist neu?</summary>
    ${versionen.map((v) => `${mehrere ? `<p><b>${esc(v.name)}</b>${tagOf(v.datum) ? ` · ${tagOf(v.datum)}` : ''}</p>` : ''}<ul>${v.punkte.map((p) => `<li>${esc(p)}</li>`).join('')}</ul>`).join('')}
    ${weitere ? `<p class="help">Dazu kommen Verbesserungen aus ${weitere === 1 ? 'einer älteren Version' : `${weitere} älteren Versionen`}.</p>` : ''}</details>`
    : ''
  const title = fresh ? `Neue Version${tagOf(own.datum) ? ` vom ${tagOf(own.datum)}` : ''}` : u.reachable && u.latest && !u.broken && !u.left ? 'Deine Box ist aktuell.' : 'ZePoBox'
  main.innerHTML = card(title, `${failed}${answer}
    ${neu}
    <div id="sys-teil"></div>
    ${u.reachable ? backFold : ''}
    <details class="fold" data-fold="versionen" ${moreOpen.has('versionen') ? 'open' : ''}><summary>Andere Versionen</summary>
    ${kv([['Installiert', `${name} · ${versionText(u.installed, u.installed_date)}`]])}
    ${u.reachable ? `<div class="rows">${(u.only_stable ? ['stabil'] : ['stabil', 'dev', 'tag']).map(row).join('')}</div>` : ''}
    ${u.only_stable ? '<p class="help">Diese Box nimmt nur stabile Versionen. Das wurde beim Bau ihrer SD-Karte so festgelegt.</p>' : ''}
    <div class="btns"><button class="btn" id="chk">Nochmal prüfen</button></div></details>`)
  wireFolds(main)
  $('#chk', main).onclick = () => zepoboxUpdateCard(main)
  if (sys) systemZeigen(main, sys, fresh)
  const zurueck = $('[data-kanal-zurueck]', main)
  if (zurueck)
    zurueck.onclick = () =>
      confirmSheet('Zurück zur vorigen Version', `Die Box lädt ${back.name}${tagOf(back.datum) ? ` vom ${tagOf(back.datum)}` : ''} und startet neu. Das dauert 5 bis 15 Minuten, bitte nicht ausschalten. Bibliothek, Hörstände und Einstellungen bleiben. ${danach}`, 'Vorige Version holen', () => updateStarten(main, { channel: back.kanal, name: back.name }, u), false)
  for (const b of $$('[data-kanal], [data-kanal-go]', main))
    b.onclick = () => {
      const id = b.dataset.kanal || b.dataset.kanalGo
      const v = u.channels.find((x) => x.kanal === id)
      const [label] = KANAL[id]
      const text = [
        `${label} ${v.name || v.version}: Die Box lädt die Version und startet das Programm neu. Was gerade läuft, hört kurz auf.`,
        id === 'stabil' ? '' : 'Das ist keine geprüfte Version, sie kann Fehler haben. Startet sie nicht, kommt die vorige von selbst zurück.',
        id === u.channel ? '' : `Danach kommen auch die nächsten Updates aus „${label}“.`,
      ]
      // (nur der Knopf „Aktualisieren“ holt auch das System, ein Versionswechsel unter „Andere Versionen“ nicht)
      const mitSystem = 'kanalGo' in b.dataset
      const los = async () => {
        // (erst wenn die ZePoBox angenommen ist: bei einer Ablehnung wird nichts vorgemerkt)
        if ((await updateStarten(main, { channel: id, name: v.name }, u)) && mitSystem) await api('/api/system-update', { method: 'POST' })
      }
      confirmSheet(b.textContent, text.filter(Boolean).join(' '), b.textContent, los, id !== 'stabil')
    }
}

// Was die Datei für eine MuPiBox nicht mitnehmen kann (src/mupibox.rs, `zeile`): dort gibt es keine einzelnen Lieder,
// Folgen und Hörbücher von Spotify, und Sendungen, Künstler und Suchen liegen nie in einem Ordner
const MUPI_OHNE = 'Eine MuPiBox kennt keine einzelnen Lieder, Folgen und Hörbücher von Spotify: Die fehlen in der Datei. Podcasts, Künstler und Suchen liegen dort nicht in einem Ordner.'
function mupiOhne(items) {
  const liste = (l, name) => `${l.slice(0, 5).map(name).join(', ')}${l.length > 5 ? ` und ${l.length - 5} weitere` : ''}`
  const fehlt = items.filter((i) => ['track', 'episode', 'audiobook'].includes(i.source.uri?.split(':')[1]))
  const lose = items.filter((i) => (hasEpisodes(i) || artistIdOf(i) || searchOf(i)) && inFolder(i))
  return [
    fehlt.length ? `<b>Nicht in der Datei</b>, weil die MuPiBox so etwas nicht kennt: ${liste(fehlt, (i) => `„${esc(i.title)}“ (${artOf(i)})`)}.` : '',
    lose.length ? `<b>Dort nicht mehr im Ordner</b>, sondern einzeln: ${liste(lose, (i) => `„${esc(i.title)}“ (Ordner „${esc(i.artist)}“)`)}.` : '',
  ].filter(Boolean).join('<br>')
}

async function pageBackup(main) {
  main.innerHTML = `${card('Sichern', `<p class="help">Eine Datei mit allen Einträgen, den Einstellungen und wo jedes Hörspiel weiterläuft. Ohne Passwort und ohne Spotify-Schlüssel.</p>
      <div class="btns"><a class="btn primary" href="/api/backup" download>${icon('download', 18)}Backup herunterladen</a></div>`)}
    ${card('Zurückholen', `<p class="help">Ersetzt Einträge und Einstellungen der Box durch die aus dem Backup: von einer ZePoBox (.json) oder von einer MuPiBox (.zip, dort reicht das Backup der Einstellungen). Name und Passwort dieser Box bleiben.</p>
      <div class="field"><input class="input" type="file" id="file" accept="application/json,.json,application/zip,.zip"></div>
      <div class="btns"><button class="btn danger" id="restore">Backup einspielen und Einträge ersetzen</button></div><div id="restore-out"></div>`)}
    ${card('', `<details class="fold" id="mb-fold"><summary>Backup für eine MuPiBox</summary><p class="help">Dasselbe als Datei, die eine MuPiBox versteht (dort: Einstellungen › Backup). War diese Box früher eine MuPiBox, steht auch wieder darin, was es hier nicht gibt, z. B. NAS und TIDAL.</p>
      <p class="help">In dieser Datei stehen wie auf der MuPiBox auch Zugangsdaten (Spotify). Bitte sicher aufheben. Danach an der MuPiBox kurz Passwort und Ton-Ausgabe ansehen.</p>
      <div id="mb-ohne">${note(MUPI_OHNE)}</div>
      <div class="btns" id="mb-btns"><a class="btn" href="/api/backup/mupibox" download>${icon('download', 18)}Backup für die MuPiBox</a></div></details>`)}
    ${card('Zurücksetzen', `<p class="help">Spotify, WLAN, Name, Passwort und Spielzeit bleiben, wie sie sind. Am besten vorher ein Backup herunterladen.</p>
      <div class="btns"><button class="btn danger" data-reset="settings">Einstellungen zurücksetzen</button><button class="btn danger" data-reset="library">Bibliothek leeren</button></div>`)}`
  // (beim Aufklappen neu fragen: Die Einträge können sich inzwischen geändert haben)
  $('#mb-fold', main).addEventListener('toggle', async (e) => {
    if (!e.target.open) return
    const r = await api('/api/media')
    const box = $('#mb-ohne', main)
    const ohne = r.ok ? mupiOhne(r.body.items || []) : MUPI_OHNE
    box.innerHTML = ohne ? note(ohne) : ''
  })
  // („Anmeldung verlangen“ ist aus: ohne Anmeldung gibt es die Zugangsdaten nicht)
  api('/api/sessions').then((r) => {
    const btns = $('#mb-btns')
    if (btns && r.ok && !r.body.devices.some((d) => d.current)) btns.outerHTML = note('Dieses Backup gibt es nur nach einer Anmeldung: am Display den QR-Code zeigen und mit dem Handy öffnen.', true)
  })
  const RESET = {
    settings: ['Einstellungen zurücksetzen', 'Farben, Display, Suche, Lautstärke, Ansagen und Ausschaltzeiten auf den Stand ab Werk?', 'Zurücksetzen', 'Einstellungen zurückgesetzt'],
    library: ['Bibliothek leeren', 'Alle Einträge von der Box nehmen? Das lässt sich nur mit einem Backup zurückholen. Automatisch von Spotify geholte Einträge und Künstler-Abos kommen erst über Spotify › „Zurückholen“ wieder.', 'Alles löschen', 'Bibliothek geleert'],
  }
  for (const b of $$('[data-reset]', main))
    b.onclick = () => {
      const [title, text, yes, done] = RESET[b.dataset.reset]
      confirmSheet(title, text, yes, async () => {
        const r = await api('/api/reset', { method: 'POST', body: { what: b.dataset.reset } })
        toast(r.ok ? done : errText(r), r.ok ? 'ok' : 'info')
      })
    }
  $('#restore').onclick = async () => {
    const f = $('#file').files?.[0]
    if (!f) return toast('Bitte erst eine Datei wählen.', 'info')
    // (ZIP-Dateien beginnen mit „PK“: das ist ein Backup einer MuPiBox)
    if ((await f.slice(0, 2).text()) === 'PK') {
      if (f.size > 95 * 1024 * 1024) return toast('Die Datei ist zu groß. An der MuPiBox reicht das Backup der Einstellungen (ohne Musik).', 'info')
      return confirmSheet('Backup der MuPiBox einspielen', 'Einträge und Einstellungen dieser Box werden durch die der MuPiBox ersetzt.', 'Einspielen', async () => {
        const r = await api('/api/restore/mupibox', { method: 'POST', raw: f })
        const err = $('#restore-out')
        if (r.status >= 500 && err) return void (err.innerHTML = note(esc(errText(r)), true))
        if (!r.ok) return toast(errText(r), 'info')
        const b = r.body
        const lines = [`<b>${b.items}</b> ${b.items === 1 ? 'Eintrag' : 'Einträge'} übernommen, dazu Einstellungen, Spielzeit, Wünsche und was automatisch von Spotify kommt.`]
        for (const x of b.skipped) lines.push(`Nicht dabei: ${x.count} × ${esc(x.what)}`)
        lines.push(...b.notes.map(esc))
        if (b.spotify === 'neu') lines.push('Der Spotify-Zugang der MuPiBox ist eingetragen.')
        if (b.spotify === 'bleibt') lines.push('Der Spotify-Zugang dieser Box ist geblieben.')
        if (b.spotify === 'fehlt') lines.push('Im Backup war kein Spotify-Zugang: unter Einstellungen › Spotify einrichten.')
        const out = $('#restore-out')
        if (out) out.innerHTML = note(lines.join('<br>'))
        toast('Backup eingespielt')
        await loadMedia()
        await loadSnap()
      })
    }
    if (f.size > 30 * 1024 * 1024) return toast('Die Datei ist zu groß.', 'info')
    let data
    try {
      data = JSON.parse(await f.text())
    } catch {
      return toast('Das ist keine Backup-Datei.', 'info')
    }
    confirmSheet('Backup einspielen', 'Einträge und Einstellungen der Box werden ersetzt.', 'Einspielen', async () => {
      const r = await api('/api/restore', { method: 'POST', body: data })
      const out = $('#restore-out')
      if (out) out.innerHTML = r.status >= 500 ? note(esc(errText(r)), true) : ''
      if (r.status < 500) toast(r.ok ? 'Backup eingespielt' : errText(r), r.ok ? 'ok' : 'info')
    })
  }
}

/* ---------- Zustand & Fehlerberichte (Diagnose) ---------- */

const DIAG_KURZ = 'Darf die Box anonyme Fehlerberichte senden? Ohne Namen, ohne Gehörtes.'
// (beide Antworten gleich gestaltet: Die Frage soll zu keiner drängen)
const DIAG_FRAGE = '<div class="btns even"><button class="btn" data-diag="1">Ja</button><button class="btn" data-diag="0">Nein</button></div>'
const DIAG_DETAIL = `
  <h2>Was wird gesendet?</h2>
  <p class="help">Geht etwas nicht (z. B. Spotify hört auf), merkt sich die Box, was davor passiert ist. Einmal am Tag sendet sie das verschlüsselt an die Entwickler der ZePoBox, damit die Box besser wird: die Diagnose-Datei des Vortags. Lesen kann sie nur, wer den privaten Schlüssel der Entwickler hat.</p>
  <p class="help"><b>Enthalten:</b></p>
  <ul class="help steps">
    <li><b>Was schiefging:</b> Fehler-Nummern (z. B. „Spotify-Player abgestürzt“) und wie alt der Stand des Betriebssystems ist und ob dessen Sicherheits-Updates geklappt haben (nur in Stufen), was am Display nicht geklappt hat und warum (z. B. „Podcast ließ sich nicht öffnen“).</li>
    <li><b>Was davor geschah:</b> was die Box nacheinander tat (in Millisekunden seit dem Start), was für etwas lief (z. B. „Spotify-Album“, „Podcast“) und ob es am Handy gestartet wurde.</li>
    <li><b>Startseite:</b> wie etwas dazukam oder verschwand (z. B. am Display oder über die Eltern-App), Art und Reiter (z. B. Musik), wie viele Einträge es waren, ob das Kind es geholt hat, wie schnell dabei getippt wurde, seit wann es da war (heute, bis 7 Tage, länger) und ob es schon einmal da war. Nie, welcher Eintrag.</li>
    <li><b>Ton:</b> ob er nach dem Start zu laut war und wie sehr (etwas, deutlich, viel) und ob ein Abspieler stumm war.</li>
    <li><b>Internet und Spotify:</b> welcher Dienst nicht antwortete, wie viele Anfragen die Box je Tag an Spotify gestellt hat und wie viele einer Spotify-Pause vorausgingen und wie weit und wie lange bei Spotify vorgespult wurde. Ob nach dem Antippen ein anderes Lied lief oder die Box etwas anderes zeigte, als lief (nie welches), und wie oft das richtige kam. Bei langen Playlists auch, ob die Playlist dafür neu beginnen musste, ob Spotify zu den Titeln eine Kennung mitschickt (nur ja oder nein, nie die Kennung) und an wie vielen Stellen die Titelliste nicht passte. Nie, wonach gesucht wurde, und nie, welche Titel.</li>
    <li><b>Das Gerät:</b> Programmversion, Gerätetyp, wie lange das Einschalten und seine einzelnen Schritte dauerten, wie schnell nach dem ersten Antippen Ton kam (nie welches Lied), wie viele Geräte eine Bluetooth-Suche fand (nie welche), wie oft sich ein Kopfhörer verband und warum sich Bluetooth nicht einschalten ließ (z. B. „antwortet nicht“, „Strom war zu schwach“), Bildmodus des Displays, Bauart des WLAN-Empfängers und gerundete Messwerte (Temperatur in 5-°C-Stufen, freier Speicher, WLAN-Signal gut/mittel/schwach, Stromversorgung). War das Schreiben auf die Speicherkarte ungewöhnlich langsam, auch wie lange es dauerte und welche Art von Datei.</li>
  </ul>
  <p class="help"><b>Nie enthalten:</b> Titel, Sender, Podcasts, welche Einträge, Suchbegriffe, Namen (auch nicht der Box), WLAN-Name, Adressen, Uhrzeiten, genaues Datum, Spielzeit-Regeln, eingestellte Lautstärke, Protokolle. Es gibt keine Kennung der Box und keine Seriennummer.</p>
  <p class="help">Die Box nimmt über diesen Weg nichts an – keine Befehle, keinen Fernzugang. Ausschalten löscht noch nicht gesendete Berichte sofort.</p>
  <p class="help">Die Datei kannst du jederzeit selbst herunterladen und ansehen: genau so (unverschlüsselt) wird sie gesendet.</p>`
const AMPEL = ['gruen', 'gelb', 'rot', 'grau']
// Wo es hakt (Auswahl statt Freitext: es geht nichts Persönliches mit)
const DIAG_BEREICHE = [
  ['spotify', 'Spotify'],
  ['hoerspiel', 'Hörspiele, Podcasts, ARD'],
  ['radio', 'Radio'],
  ['display', 'Display, Bedienung'],
  ['ton', 'Ton, Lautstärke'],
  ['bluetooth', 'Bluetooth-Kopfhörer'],
  ['wlan', 'WLAN, Internet'],
  ['sonstiges', 'Etwas anderes'],
]

// Akutes Problem: Diagnose einmal sofort senden (auch wenn das automatische Senden aus ist)
function openProblemSheet() {
  let wahl = ''
  const liste = () =>
    DIAG_BEREICHE.map(
      ([v, t]) => `<button class="opt" role="option" aria-selected="${v === wahl}" data-b="${v}"><span>${esc(t)}</span>${v === wahl ? icon('check', 18) : ''}</button>`,
    ).join('')
  openSheet(
    `<h2>Problem jetzt melden</h2>
    <p class="help tight">Die Box sendet die Diagnose von gestern und heute <b>einmal</b> verschlüsselt an die Entwickler der ZePoBox – auch wenn „Fehlerberichte senden“ aus ist. Die Einstellung bleibt, wie sie ist. Am besten gleich melden, solange das Problem frisch ist.</p>
    <p class="help tight"><b>Was geht nicht?</b></p>
    <div class="opts" role="listbox" id="p-liste">${liste()}</div>
    <div class="btns"><button class="btn primary" id="p-senden" disabled>${icon('share', 18)}Jetzt senden</button><button class="btn" id="p-abbr">Abbrechen</button></div>`,
    (sheet, close) => {
      const knopf = $('#p-senden', sheet)
      const verbinden = () => {
        for (const b of $$('[data-b]', sheet))
          b.onclick = () => {
            wahl = b.dataset.b
            $('#p-liste', sheet).innerHTML = liste()
            knopf.disabled = false
            verbinden()
          }
      }
      verbinden()
      $('#p-abbr', sheet).onclick = close
      knopf.onclick = async () => {
        knopf.disabled = true
        knopf.textContent = 'Wird gesendet …'
        const r = await api('/api/diagnose/senden', { method: 'POST', body: { bereich: wahl } })
        close()
        if (r.ok) toast('Gesendet. Danke – damit lässt sich das Problem finden.')
        else toast(errText(r), 'info')
        if (currentId() === 'zustand') pageDiagnose($('#content'))
      }
    },
  )
}
const tagText = (n) => (n === 0 ? 'Heute' : n === 1 ? 'Gestern' : `Vor ${n} Tagen`)

async function pageDiagnose(main) {
  const r = await api('/api/diagnose')
  if (!r.ok) throw new Error(errText(r))
  const d = r.body
  const ampel = d.ampel
    .map(
      (a) => `<div class="row"><span class="diag-dot ${AMPEL.includes(a.stufe) ? a.stufe : 'grau'}" aria-hidden="true"></span>
        <span class="lbl"><b>${esc(a.bereich)}</b><small>${esc(a.text)}</small></span></div>`,
    )
    .join('')
  const tage = [...new Set(d.befunde.map((b) => b.tag))]
  const befunde = tage.length
    ? tage
        .map(
          (t) => `<h3 class="diag-day">${tagText(t)}</h3>${d.befunde
            .filter((b) => b.tag === t)
            .map(
              (b) => `<div class="diag-item"><b>${esc(b.titel)}${b.anzahl > 1 ? ` <span class="help">(${b.anzahl}×)</span>` : ''}</b>
                <small>${esc(b.hilfe)}</small><small>${b.unklar ? 'Ursache noch unbekannt.' : `Vermutlich: ${esc(b.ursache)}`}</small></div>`,
            )
            .join('')}`,
        )
        .join('')
    : '<p class="help">In den letzten 7 Tagen lief alles rund.</p>'
  const status = !d.empfang
    ? note('Die Empfangsstelle für Berichte ist noch nicht eingerichtet: Es wird nichts gesendet. Die Datei kannst du trotzdem herunterladen.', true)
    : d.senden
      ? note(d.zuletzt ? `Zuletzt gesendet: ${esc(d.zuletzt)}.` : 'Noch kein Bericht gesendet (der erste geht am Tag nach dem Einschalten).')
      : note('Ausgeschaltet: Die Box sendet nichts von selbst. Nur wenn du oben „Problem jetzt melden“ tippst, geht einmal ein Bericht raus.')
  const melden = d.empfang
    ? card('Gerade ein Problem?', `<p class="help">Wenn gerade etwas nicht geht: hier melden. Die Box sendet dann einmal, was sie in den letzten Stunden mitgeschrieben hat – auch wenn das automatische Senden aus ist.</p>
      <div class="btns"><button class="btn primary" id="diag-melden">${icon('share', 18)}Problem jetzt melden</button></div>`)
    : ''
  main.innerHTML = `
    ${melden}
    ${card('Zustand der Box', `${ampel || '<p class="help">Noch keine Messung. Gleich nochmal ansehen.</p>'}<p class="help" id="off-state"></p>`)}
    ${card('Letzte Probleme', `${befunde}<small class="help">Die Box merkt sich 7 Tage. Bei Problemen hilft die Diagnose-Datei bei der Fehlersuche – sie enthält nichts Persönliches.</small>`)}
    ${card('Anonyme Fehlerberichte', `<p class="help">${DIAG_KURZ}</p>
      ${d.gefragt ? `${toggleRow('senden', 'Fehlerberichte senden', d.senden)}${status}` : DIAG_FRAGE}
      <div class="btns"><button class="btn" id="diag-info">${icon('info', 18)}Was wird gesendet?</button>
      <a class="btn" href="/api/diagnose/datei" download>${icon('download', 18)}Diagnose-Datei herunterladen</a></div>`)}`
  api('/api/offline').then((r) => {
    const el = $('#off-state', main)
    if (!r.ok || !el) return
    el.textContent = `Gespeicherte Podcast-Folgen: ${r.body.files || r.body.queued ? offlineText(r.body) : 'keine'}`
    // (lagen schon da, als die Liste der Folgen unlesbar war: zu keiner Sendung mehr zuzuordnen)
    if (!r.body.protected) return
    const mb = Math.max(1, Math.round(r.body.protected_bytes / 1e6))
    el.insertAdjacentHTML('afterend', `<p class="help">Dazu ${r.body.protected} ältere Folgen ohne Sendung (${mb} MB): Sie lagen auf der Karte, als die Liste der Folgen unlesbar war, und bleiben deshalb, bis du sie löschst.</p>
      <div class="btns"><button class="btn" id="off-weg">${icon('close', 18)}Ältere Folgen löschen</button></div>`)
    $('#off-weg', main).onclick = () =>
      confirmSheet('Ältere Folgen löschen?', `${r.body.protected} Folgen ohne Sendung werden von der Karte gelöscht. Gemerkte Folgen der Sendungen bleiben.`, 'Löschen', async () => {
        const res = await api('/api/offline', { method: 'DELETE' })
        if (!res.ok) return toast(errText(res), 'info')
        toast('Gelöscht')
        pageDiagnose(main)
      })
  })
  const setzen = async (on) => {
    const res = await saveSettings({ diagnose_senden: on, diagnose_gefragt: true })
    if (res && app.snap) app.snap.diagnose_gefragt = true
    pageDiagnose(main)
  }
  $('[data-toggle="senden"]', main)?.addEventListener('change', (e) => setzen(e.target.checked))
  for (const b of $$('[data-diag]', main)) b.onclick = () => setzen(b.dataset.diag === '1')
  $('#diag-melden', main)?.addEventListener('click', openProblemSheet)
  $('#diag-info').onclick = openDiagInfo
}
function openDiagInfo() {
  openSheet(`${DIAG_DETAIL}<div class="btns"><button class="btn primary" id="diag-ok">Verstanden</button></div>`, (sheet, close) => ($('#diag-ok', sheet).onclick = close))
}


boot()
