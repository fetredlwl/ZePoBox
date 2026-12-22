// ZePoBox – Eltern-Seite. Aufbau und Aussehen wie die Eltern-App des MuPiBox-Forks (Bereiche unten bzw. links,
// Karten, Zeilen, Schalter, Blätter von unten). Ohne Build-Schritt, ohne fremde Bibliotheken, nur Deutsch.
import { icon } from './icons.js'
import { suchePages } from './suche.js'
import { mehrPages } from './mehr.js'
import { httpsPage, trusts } from './https.js'

const $ = (s, el = document) => el.querySelector(s)
const $$ = (s, el = document) => [...el.querySelectorAll(s)]
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c])
const app = { csrf: '', hasPassword: false, snap: null, media: null, timers: new Set(), libCat: 'audiobook' }

const CATS = [
  ['audiobook', 'Hörspiele', 'book'],
  ['music', 'Musik', 'music'],
  ['other', 'Radio & Podcasts', 'wifi'],
]
const KINDS = { spotify: 'Spotify', podcast: 'Podcast', ard: 'ARD Audiothek', radio: 'Radio' }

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
  route()
}
applyTheme()

/* ---------- Verbindung zur Box ---------- */

async function api(path, opts = {}) {
  const init = { method: opts.method || 'GET', credentials: 'same-origin', headers: {} }
  if (opts.body !== undefined) {
    init.headers['Content-Type'] = 'application/json'
    init.body = JSON.stringify(opts.body)
  }
  if (init.method !== 'GET') init.headers['X-CSRF'] = app.csrf
  let res
  try {
    res = await fetch(path, init)
  } catch {
    return { ok: false, status: 0, body: { error: 'Die Box ist gerade nicht erreichbar.' } }
  }
  const type = res.headers.get('content-type') || ''
  const body = type.includes('json') ? await res.json().catch(() => null) : await res.text()
  if (res.status === 401 && !path.startsWith('/api/login') && path !== '/api/session') {
    app.csrf = ''
    renderLogin()
  }
  return { ok: res.ok, status: res.status, body }
}
/* Programmfehler dieser Seite: Die Box vermerkt nur Datei und Zeile für die Diagnose, nie die Meldung selbst */
function reportError(e) {
  const at = /(app|suche|mehr|https|icons)\.js[^:\s]*:(\d+)/.exec(e?.stack || '')
  if (app.csrf && at) api('/api/diagnose/seite', { method: 'POST', body: { datei: at[1], zeile: Number(at[2]) } })
}
addEventListener('error', (e) => reportError(e.error))
addEventListener('unhandledrejection', (e) => reportError(e.reason))
const errText = (r) => r.body?.error || 'Das hat nicht geklappt.'
const suche = suchePages({ connectSpotify: (...a) => connectSpotify(...a), $, $$, esc, api, errText, toast, card: (...a) => card(...a), note: (...a) => note(...a), confirmSheet, go })

const mehr = mehrPages({
  $, $$, esc, api, errText, toast, confirmSheet, openSheet, go, every, loadSettings, saveSettings, app,
  card: (...a) => card(...a),
  note: (...a) => note(...a),
  currentId: () => currentId(),
  pages: () => PAGES,
})
const pageHttps = httpsPage({ $, $$, esc, api, errText, toast, confirmSheet, every, card: (...a) => card(...a), note: (...a) => note(...a), currentId: () => currentId() })
// Adresse eines Covers für die Eltern-Seite: aus dem Internet oder ein eigenes Bild (liegt auf der Box)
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
  bibliothek: { title: 'Bibliothek', render: pageLibrary },
  einstellungen: { title: 'Einstellungen', render: pageSettings },
  verlauf: { parent: 'spielzeit', title: 'Hör-Verlauf', icon: 'hist', sub: 'Was wann wie lange lief', render: pageHistory },
  spotify: { parent: 'bibliothek', title: 'Spotify einrichten', icon: 'music', render: pageSpotify },
  wuensche: { parent: 'bibliothek', title: 'Wünsche', icon: 'bulb', sub: 'Was sich das Kind am Display wünscht', render: suche.pageWishes },
  freigaben: { parent: 'bibliothek', title: 'Für die Suche freigegeben', icon: 'search', sub: 'Was das Kind selbst holen darf', render: suche.pageReleases },
  inhalte: { parent: 'bibliothek', title: 'Inhalte auf die Box bringen', icon: 'bulb', sub: 'Ideen und Anleitung', render: pageContent },
  einrichten: { parent: 'start', title: 'Box einrichten', icon: 'check', render: pageSetup },
  aussehen: { parent: 'einstellungen', title: 'Aussehen', icon: 'pal', sub: 'Farben am Display', render: pageTheme },
  ansicht: { parent: 'einstellungen', title: 'Ansicht', icon: 'grid', sub: 'Bühne, Scrollleiste, Kopfzeile', render: mehr.pageView },
  startbilder: { parent: 'einstellungen', title: 'Start- und Wartungsbilder', icon: 'image', sub: 'Beim Hochfahren, Update und Ausschalten', render: mehr.pageBoot },
  texte: { parent: 'einstellungen', title: 'Texte auf dem Display', icon: 'text', sub: 'Limit, Ruhezeit, QR-Code für Eltern', render: mehr.pageTexts },
  display: { parent: 'einstellungen', title: 'Display & Bedienung', icon: 'display', sub: 'Helligkeit, Rubriken, Haltezeiten, Podcasts', render: pageDisplay },
  displaylive: { parent: 'einstellungen', title: 'Display live', icon: 'eye', sub: 'Was die Box gerade zeigt', render: mehr.pageLive },
  suche: { parent: 'einstellungen', title: 'Suche am Display', icon: 'search', sub: 'Lupe, Wünsche, Songs, Playlists, Podcasts, Radio', render: suche.pageSearch },
  lautstaerke: { parent: 'einstellungen', title: 'Lautstärke', icon: 'vol', sub: 'Jetzt, Maximum (Hörschutz), beim Start', render: pageVolume },
  bluetooth: { parent: 'einstellungen', title: 'Bluetooth', icon: 'bt', sub: 'Kopfhörer koppeln', render: pageBt },
  sprachausgabe: { parent: 'einstellungen', title: 'Sprachausgabe', icon: 'text', sub: 'Stimme, Ansagen, Durchsagen, Namen', render: mehr.pageSpeech },
  autoaus: { parent: 'einstellungen', title: 'Automatisch ausschalten', icon: 'moon', sub: 'Ohne Wiedergabe, Display', render: pageAutoOff },
  neustart: { parent: 'einstellungen', title: 'Neu starten & Ausschalten', icon: 'power', sub: 'Die Box, Spotify oder nur das Display', render: pagePower },
  wlan: { parent: 'einstellungen', title: 'WLAN', icon: 'wifi', sub: 'Netze und Adresse der Box', render: pageWifi },
  passwort: { parent: 'einstellungen', title: 'Passwort & Anmeldung', icon: 'lock', sub: 'Passwort, angemeldete Geräte', render: mehr.pageSecurity },
  https: { parent: 'einstellungen', title: 'Verschlüsselung (HTTPS)', icon: 'lock', sub: 'Zertifikat, sichere Verbindung', render: pageHttps },
  ueber: { parent: 'einstellungen', title: 'Über die Box', icon: 'info', sub: 'Name, Version, Adresse, Speicherplatz', render: pageAbout },
  updates: { parent: 'einstellungen', title: 'Updates', icon: 'sync', sub: 'Neue Version holen', render: pageUpdates },
  backup: { parent: 'einstellungen', title: 'Backup', icon: 'save', sub: 'Sichern, zurückholen, zurücksetzen', render: pageBackup },
  protokolle: { parent: 'einstellungen', title: 'Protokolle', icon: 'doc', sub: 'Was die Box zuletzt gemeldet hat', render: mehr.pageLogs },
  rechtliches: { parent: 'einstellungen', title: 'Rechtliches', icon: 'doc', sub: 'Lizenzen, Datenschutz, Dienste', render: mehr.pageLegal },
  zustand: { parent: 'einstellungen', title: 'Zustand & Fehlerberichte', icon: 'pulse', sub: 'Wo es hakt, anonyme Berichte', render: pageDiagnose },
  homeassistant: { parent: 'einstellungen', title: 'Home Assistant', icon: 'home2', sub: 'Anzeigen und steuern in Home Assistant', render: pageHa },
}
const GROUPS = [
  ['Display', ['aussehen', 'ansicht', 'startbilder', 'texte', 'display', 'suche', 'displaylive']],
  ['Audio', ['lautstaerke', 'bluetooth', 'sprachausgabe']],
  ['Strom', ['autoaus', 'neustart']],
  ['Netzwerk', ['wlan']],
  ['Dienste', ['homeassistant']],
  ['Sicherheit', ['passwort', 'https']],
  ['System', ['zustand', 'ueber', 'updates', 'backup', 'protokolle', 'rechtliches']],
]

const currentId = () => {
  const id = decodeURIComponent(location.hash.replace(/^#\/?/, ''))
  return PAGES[id] ? id : 'start'
}
const areaOf = (id) => PAGES[id]?.parent || id
function go(id) {
  if (location.hash !== `#/${id}`) history.pushState(null, '', `#/${id}`)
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
  const main = $('#content')
  delete main.dataset.html
  main.innerHTML = '<div class="loading"><p>Lade …</p></div>'
  try {
    await PAGES[id].render(main)
  } catch (e) {
    console.error(e)
    // (ein einfacher Error ist eine Absage der Box, z. B. ohne Internet – kein Programmfehler)
    if (e?.constructor !== Error) reportError(e)
    main.innerHTML = `<div class="card"><div class="note warn">${icon('info', 18)}<span>Die Seite lässt sich gerade nicht laden.</span></div><div class="btns"><button class="btn primary" id="again">Nochmal</button></div></div>`
    $('#again').onclick = () => route()
  }
  window.scrollTo(0, 0)
}

function renderChrome(id) {
  const page = PAGES[id]
  const area = areaOf(id)
  // (weiche Trennstelle: das lange Wort passt am Handy sonst nicht in die Kopfzeile)
  const title = (page.title || app.snap?.box_name || 'ZePoBox').replace('Verschlüsselung', 'Verschlüsse\u00adlung')
  $('#topbar').innerHTML = `
    ${page.parent ? `<button class="icon-btn" id="back" aria-label="Zurück">${icon('back')}</button>` : `<div class="brand-dot"><img src="logo.svg" alt=""></div>`}
    <div class="title">${esc(title)}</div>
    <button class="icon-btn" id="theme-btn" aria-label="Hell oder dunkel">${icon(document.documentElement.dataset.theme === 'light' ? 'moon' : 'sun')}</button>
    <button class="icon-btn soft" id="power-btn" aria-label="Neu starten oder ausschalten">${icon('power')}</button>
    <button class="icon-btn" id="logout-btn" aria-label="Abmelden">${icon('logout')}</button>`
  $('#back')?.addEventListener('click', () => (history.length > 1 ? history.back() : go(page.parent)))
  $('#theme-btn').onclick = toggleTheme
  $('#power-btn').onclick = openPowerSheet
  $('#logout-btn').onclick = () =>
    confirmSheet('Abmelden', 'Von der Eltern-Seite abmelden? Danach brauchst du wieder den QR-Code am Display oder das Passwort.', 'Abmelden', async () => {
      await api('/api/logout', { method: 'POST' })
      app.csrf = ''
      renderLogin()
    })
  $('#tabbar').innerHTML = AREAS.map(
    (a) => `<button class="tab" data-go="${a.id}" ${a.id === area ? 'aria-current="page"' : ''}><span class="pill">${icon(a.icon, 21)}</span><span>${a.title}</span></button>`,
  ).join('')
  $('#sidebar').innerHTML = `<div class="brand"><span class="brand-dot"><img src="logo.svg" alt=""></span>${esc(app.snap?.box_name || 'ZePoBox')}</div>
    ${AREAS.map((a) => `<button class="side-link" data-go="${a.id}" ${a.id === area ? 'aria-current="page"' : ''}>${icon(a.icon)}${a.title}</button>`).join('')}`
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
function toast(text, kind = 'ok') {
  const el = document.createElement('div')
  el.className = `toast ${kind}`
  el.innerHTML = `${icon(kind === 'ok' ? 'check' : 'info', 18)}<span>${esc(text)}</span>`
  $('#toasts').append(el)
  setTimeout(() => el.remove(), 3500)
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
function openSheet(html, onOpen) {
  const sheet = $('#sheet')
  const scrim = $('#sheet-scrim')
  sheet.innerHTML = `<div class="grip"></div>${html}`
  sheet.hidden = false
  scrim.hidden = false
  const close = () => {
    sheet.hidden = true
    scrim.hidden = true
    sheet.innerHTML = ''
    sheetClose = null
  }
  sheetClose = close
  scrim.onclick = close
  onOpen?.(sheet, close)
  $('input, button', sheet)?.focus?.()
}
function closeSheet() {
  sheetClose?.()
}
document.addEventListener('keydown', (e) => e.key === 'Escape' && closeSheet())
function confirmSheet(title, text, yes, onYes, danger = true) {
  openSheet(`<h2>${esc(title)}</h2><p class="help tight">${esc(text)}</p>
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
      await api('/api/control', { method: 'POST', body: { action: 'reboot' } })
      toast('Die Box startet neu …', 'info')
    }
    $('#p-off', s).onclick = async () => {
      close()
      await api('/api/control', { method: 'POST', body: { action: 'poweroff' } })
      toast('Die Box geht aus.', 'info')
    }
  })
}

/* ---------- Anmeldung ---------- */

function renderLogin(message = '') {
  stopTimers()
  closeSheet()
  $('#shell').classList.add('no-nav')
  $('#tabbar').innerHTML = ''
  $('#sidebar').innerHTML = ''
  $('#topbar').innerHTML = `<div class="login-bar"><button class="icon-btn" id="theme-btn" aria-label="Hell oder dunkel">${icon(document.documentElement.dataset.theme === 'light' ? 'moon' : 'sun')}</button></div>`
  $('#theme-btn').onclick = () => {
    toggleTheme()
    renderLogin(message)
  }
  $('#content').innerHTML = `<div class="login">
    <div class="logo"><img src="logo.svg" alt=""></div>
    <div class="login-head"><h1>ZePoBox</h1><p class="help">Die Eltern-Seite der Box</p></div>
    ${message ? `<p class="login-msg">${esc(message)}</p>` : ''}
    <form class="card" id="code-form"><div class="field"><label for="code">Code vom Display</label>
      <div class="input-wrap"><input class="input mono" id="code" inputmode="numeric" autocomplete="one-time-code" maxlength="7" placeholder="123 456" required></div></div>
      <button class="btn primary block" type="submit">Anmelden</button></form>
    ${app.hasPassword ? `<form class="card" id="login-form"><div class="field"><label for="pw">Passwort</label>
      <div class="input-wrap"><input class="input" id="pw" type="password" autocomplete="current-password" required></div></div>
      <button class="btn primary block" type="submit">Anmelden</button></form>` : ''}
    <div class="login-other"><p class="eyebrow">So kommst du an den Code</p>
      <div class="entry">${icon('mobile', 22)}<span class="lbl"><b>QR-Code oder Code am Display</b><small>Am Display lange (3 Sekunden) auf das WLAN-Zeichen oben rechts drücken, dann „Eltern-WebApp“ antippen. Den QR-Code mit dem Handy scannen – oder den Code darunter hier eingeben.</small></span></div>
    </div></div>`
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
    $('#content').innerHTML = `<div class="loading"><p>Die Box ist gerade nicht erreichbar.</p><button class="btn primary" id="again">Nochmal</button></div>`
    $('#again').onclick = boot
    return
  }
  app.hasPassword = !!s.body.hasPassword
  if (s.body.loggedIn) loggedIn(s.body)
  else renderLogin()
}

/* ---------- Start ---------- */

async function loadSnap() {
  const r = await api('/api/state')
  if (r.ok) app.snap = r.body
  return app.snap
}

function nowCard(s) {
  if (!s.state) {
    return card('', `<div class="now-empty"><div class="mupi-circle"><img src="logo.svg" alt="" width="56" height="56"></div><b>Gerade läuft nichts</b>
      <small>Auf der Box ein Cover antippen oder unter „Bibliothek“ etwas abspielen.</small></div>`, 'now')
  }
  const label = { playing: 'Läuft gerade', paused: 'Pause', loading: 'Verbinde …', idle: 'Zu Ende' }[s.state] || ''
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
      <button class="cbtn" data-ctl="prev" aria-label="Zurück">${icon('back', 22)}</button>
      <button class="cbtn big" data-ctl="toggle" aria-label="${s.state === 'playing' ? 'Pause' : 'Weiter'}">${s.state === 'playing' ? pauseIcon : playIcon}</button>
      <button class="cbtn" data-ctl="next" aria-label="Weiter">${icon('chevron', 22)}</button>
      <button class="cbtn" data-ctl="stop" aria-label="Stopp">${icon('close', 22)}</button>
    </div>
    <div class="now-vol">${icon('vol', 20)}<div class="vol-wrap"><input type="range" id="vol" min="0" max="${s.volume_max}" step="5" value="${s.volume}" aria-label="Lautstärke"></div><b id="vol-out">${s.volume} %</b></div>`, 'now')
}
const playIcon = `<svg class="ic" width="30" height="30" viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5.2v13.6c0 .8.9 1.3 1.6.8l9.8-6.6c.6-.4.6-1.6 0-2L9.6 4.4C8.9 3.9 8 4.4 8 5.2z" fill="currentColor"/></svg>`
const pauseIcon = `<svg class="ic" width="30" height="30" viewBox="0 0 24 24" aria-hidden="true"><path d="M6.5 5h3v14h-3zM14.5 5h3v14h-3z" fill="currentColor"/></svg>`

function sleepCard(s) {
  const left = s.sleep_left
  return card('Schlaftimer', `<p class="help">Schaltet die ganze Box aus, wenn die Zeit um ist. In den letzten 20 Sekunden wird es leiser.</p>
    ${left ? `<p class="sleep-line"><b>Die Box geht in ${esc(mins(left))} aus.</b></p>` : ''}
    <div class="quick">${[15, 30, 45, 60, 90].map((m) => `<button class="qbtn${left ? '' : ' blue'}" data-sleep="${m}">${icon('moon', 20)}<span>${m} min</span></button>`).join('')}
    ${left ? `<button class="qbtn accent" data-sleep="0">${icon('close', 20)}<span>Stoppen</span></button>` : ''}</div>`)
}

function wireNow(main) {
  for (const b of $$('[data-ctl]', main)) {
    b.onclick = async () => {
      await api('/api/control', { method: 'POST', body: { action: b.dataset.ctl } })
      setTimeout(refreshStart, 400)
    }
  }
  const vol = $('#vol', main)
  if (vol) {
    vol.oninput = () => {
      $('#vol-out').textContent = `${vol.value} %`
      vol.style.setProperty('--fill', `${(vol.value / vol.max) * 100}%`)
    }
    vol.onchange = () => api('/api/control', { method: 'POST', body: { action: 'volume', value: Number(vol.value) } })
  }
  for (const b of $$('[data-sleep]', main)) {
    b.onclick = async () => {
      const m = Number(b.dataset.sleep)
      await api('/api/control', { method: 'POST', body: { action: 'sleep', value: m } })
      toast(m ? `Schlaftimer: ${m} Minuten` : 'Schlaftimer aus')
      setTimeout(refreshStart, 300)
    }
  }
}

const SPOTIFY_TEXT = {
  ready: 'verbunden',
  starting: 'startet …',
  nokey: 'noch nicht eingerichtet',
  notpaired: 'mit keinem Konto gekoppelt',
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
    const val = p.block_source === 'override' ? 'Ruhe sofort' : p.in_window ? (p.quiet_label || 'läuft') : p.next_window ? `ab ${p.next_window}` : 'heute keine mehr'
    tiles.push(`<button class="tile-card" id="tile-quiet" data-go="spielzeit"><span class="tile-head">${icon('moon', 16)}Ruhezeit</span><span class="tile-val">${esc(val)}</span></button>`)
  }
  return tiles.join('')
}

let startBusy = false
async function refreshStart() {
  const main = $('#content')
  if (currentId() !== 'start' || startBusy) return
  // (nicht neu zeichnen, während der Lautstärke-Regler bewegt wird)
  if (document.activeElement?.type === 'range') return
  startBusy = true
  const s = await loadSnap()
  startBusy = false
  if (!s || currentId() !== 'start') return
  const spotifyWarn = s.spotify !== 'ready' && s.spotify !== 'off' && s.spotify !== 'starting'
  const html = `
    ${s.setup ? `<button class="notice-body notice" data-go="einrichten">${icon('check', 20)}<span><b>Einrichtung fortsetzen</b><small>Noch ein paar Schritte, dann ist die Box bereit.</small></span></button>` : ''}
    ${!s.setup && !s.items ? `<button class="notice-body notice" data-go="inhalte">${icon('bulb', 20)}<span><b>Noch keine Hörspiele auf der Box</b><small>Hier tippen: so kommen Hörspiele, Musik und Radio drauf.</small></span></button>` : ''}
    ${s.wishes_open ? `<button class="notice-body notice" data-go="wuensche">${icon('bulb', 20)}<span><b>${s.wishes_open === 1 ? 'Ein Wunsch wartet' : `${s.wishes_open} Wünsche warten`}</b><small>Hier tippen: ansehen und freigeben.</small></span></button>` : ''}
    ${!s.setup && !s.diagnose_gefragt ? `<button class="notice-body notice" data-go="zustand">${icon('pulse', 20)}<span><b>Neu: anonyme Fehlerberichte</b><small>Hier tippen: ansehen, was gesendet wird, und ja oder nein sagen.</small></span></button>` : ''}
    ${s.tls_warning ? `<button class="notice-body notice" data-go="https">${icon('lock', 20)}<span><b>Zertifikat</b><small>${esc(s.tls_warning)}</small></span></button>` : ''}
    ${spotifyWarn && !s.setup ? `<button class="notice-body notice" data-go="spotify">${icon('music', 20)}<span><b>Spotify: ${esc(SPOTIFY_TEXT[s.spotify] || s.spotify)}</b><small>Hier tippen, um Spotify einzurichten.</small></span></button>` : ''}
    ${nowCard(s)}
    ${sleepCard(s)}
    ${quickCard(s)}
    <div class="tiles">
      ${ptTiles(s.playtime)}
      <div class="tile-card" id="tile-wlan"><span class="tile-head">${icon('wifi', 16)}WLAN</span><span class="tile-val">${esc(s.ssid || 'nicht verbunden')}</span><small class="help">${esc(s.ip)}</small></div>
      <div class="tile-card"><span class="tile-head">${icon('music', 16)}Spotify</span><span class="tile-val">${esc(SPOTIFY_TEXT[s.spotify] || s.spotify)}</span></div>
      <div class="tile-card"><span class="tile-head">${icon('phones', 16)}Hören mit</span><span class="tile-val">${esc(s.headphones || 'Lautsprecher')}</span></div>
      <div class="tile-card" id="tile-vol"><span class="tile-head">${icon('vol', 16)}Lautstärke</span><span class="tile-val">${s.volume} % <small class="help">(max. ${s.volume_max} %)</small></span></div>
    </div>`
  // (nur bei einer Änderung neu: sonst ginge ein Tipp ins Leere, wenn der Knopf gerade ersetzt wird)
  if (main.dataset.html === html || pressing) return
  main.dataset.html = html
  main.innerHTML = html
  renderChrome('start')
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  wireNow(main)
  wireQuick(main)
}

// Sofort-Aktionen wie auf der Startseite des Forks: +15 min, Ruhe sofort (bzw. beenden), Durchsage
function quickCard(s) {
  const p = s.playtime || {}
  const now = Date.now() / 1000
  const quiet = p.block_until > now
  return card(
    'Sofort-Aktionen',
    `<div class="btns"><button class="btn" id="q-bonus">${icon('time', 18)}+15 min</button>
      <button class="btn" id="q-quiet" data-on="${quiet ? 1 : 0}">${icon('moon', 18)}${quiet ? 'Ruhe beenden' : 'Ruhe sofort'}</button>
      <button class="btn" id="q-say">${icon('text', 18)}Durchsage</button></div>`,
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
  const quiet = $('#q-quiet', main)
  if (quiet)
    quiet.onclick = () =>
      quiet.dataset.on === '1'
        ? act('clear', 0, 'Ruhe beendet')
        : confirmSheet('Ruhe sofort', 'Die Box hält jetzt an und nimmt eine Stunde lang nichts Neues an (Pause, Stopp und Lautstärke gehen weiter).', 'Ruhe sofort', () => act('quiet', 60, 'Ruhe für eine Stunde'), false)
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
const pt = { rules: null, status: null, capMin: 30 }

async function loadPlaytime() {
  const r = await api('/api/playtime')
  if (!r.ok) throw new Error(errText(r))
  pt.rules = r.body.rules
  pt.status = r.body.status
}

async function savePlaytime(rules, okText) {
  const r = await api('/api/playtime', { method: 'PUT', body: rules })
  if (!r.ok) {
    toast(errText(r), 'info')
    return false
  }
  pt.rules = rules
  if (r.body?.status) pt.status = r.body.status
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

function capMinutes(main) {
  const m = Math.floor(Number($('#cap-min', main).value))
  if (!Number.isFinite(m) || m < 1 || m > 1440) {
    toast('Bitte 1 bis 1440 Minuten eintragen', 'info')
    return null
  }
  pt.capMin = m
  return m
}

const selectField = (key, label, text, help = '') =>
  `<div class="field"><label>${esc(label)}</label><button class="input select-btn" data-select="${key}"><span>${esc(text)}</span>${icon('chevron', 18)}</button>${help ? `<small>${esc(help)}</small>` : ''}</div>`
const toggleRow = (key, label, on) =>
  `<div class="row"><span class="lbl"><b>${esc(label)}</b></span><label class="switch"><input type="checkbox" data-toggle="${key}" ${on ? 'checked' : ''} aria-label="${esc(label)}"><span></span></label></div>`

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

function renderDays(rules) {
  const today = (new Date().getDay() + 6) % 7
  const vals = rules.limit.minutes
  const max = Math.max(60, ...vals)
  return `<div class="days">${DAY_SHORT.map(
    (n, i) => `<button class="day${i === today ? ' today' : ''}" data-day="${i}" aria-label="${DAY_LONG[i]}: ${vals[i]} Minuten"><span class="col"><i data-hpct="${(vals[i] / max) * 100}"></i></span><b>${n}</b><span>${vals[i]}</span></button>`,
  ).join('')}</div>`
}

function openDay(i, main) {
  openSheet(
    `<h2>${DAY_LONG[i]}</h2><div class="field"><label for="day-min">Minuten (0 = gesperrt)</label>
      <div class="input-wrap"><input class="input has-unit" id="day-min" type="number" inputmode="numeric" min="0" max="1440" value="${pt.rules.limit.minutes[i]}"><span class="unit">min</span></div></div>
     <div class="btns"><button class="btn" data-close>Abbrechen</button><button class="btn primary" data-ok>Übernehmen</button></div>`,
    (sheet, close) => {
      $('[data-close]', sheet).onclick = close
      $('[data-ok]', sheet).onclick = async () => {
        const v = Math.max(0, Math.min(1440, Math.floor(Number($('#day-min', sheet).value) || 0)))
        close()
        const rules = structuredClone(pt.rules)
        rules.limit.minutes[i] = v
        if (await savePlaytime(rules, `${DAY_LONG[i]}: ${v === 0 ? 'gesperrt' : `${v} min`}`)) drawPlaytime(main)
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
  if (!rules.length) return `<p class="help rules-empty">Noch keine Zeitfenster. Leg eins an, z. B. Schlafenszeit 19:30–7:00.</p>`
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

// Das Blatt eines Zeitfensters (rule = null: ein neues)
function openRule(rule, main) {
  const r = rule ?? { from: '19:30', to: '07:00', label: '', days: [0, 1, 2, 3, 4, 5, 6] }
  const days = new Set(r.days)
  openSheet(
    `<h2>${rule ? 'Zeitfenster bearbeiten' : 'Neues Zeitfenster'}</h2>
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
  if (await savePlaytime(rules, next ? 'Zeitfenster gespeichert' : 'Zeitfenster gelöscht')) drawPlaytime(main)
}

function drawPlaytime(main) {
  const s = app.snap || {}
  const l = pt.rules.limit
  const q = pt.rules.quiet
  const graceText = (m) => GRACE.find(([v]) => v === m)?.[1] || ''
  main.innerHTML = `
    <section class="card hero pt-hero" id="pt-hero"></section>
    ${card(
      'Sofort-Aktionen',
      `<div class="field"><label for="cap-min">Minuten (1–1440)</label><div class="input-wrap"><input class="input has-unit" id="cap-min" type="number" inputmode="numeric" min="1" max="1440" value="${pt.capMin}"><span class="unit">min</span></div></div>
      <div class="btns"><button class="btn accent" id="pt-bonus" ${l.enabled ? '' : 'disabled title="Nur mit Tageslimit"'}>+ Bonus-Zeit</button><button class="btn" id="pt-allow">Sperren aufheben</button><button class="btn" id="pt-quiet">Ruhe sofort</button></div>
      <p class="help">Bonus = +N Minuten zum heutigen Limit. Sperren aufheben = N Minuten freie Wiedergabe. Ruhe sofort = N Minuten Stopp.</p>`,
    )}
    ${sleepCard(s)}
    ${card('', `<div class="navlist">${navRow('autoaus')}${navRow('verlauf')}</div>`, 'nav-card')}
    ${card(
      'Tageslimits',
      `${toggleRow('limit', 'Tageslimits aktiv', l.enabled)}
      <div class="field">${renderDays(pt.rules)}<small>Minuten pro Wochentag. 0 = an diesem Tag gesperrt.</small></div>
      <div class="field"><label for="reset-hour">Tageswechsel um (Stunde 0–23)</label><input class="input" id="reset-hour" type="number" inputmode="numeric" min="0" max="23" value="${l.reset_hour}">
        <small>Zu dieser Stunde beginnt der neue Tag. Z. B. 4, damit spätes Hören nicht mittendrin abbricht.</small></div>
      ${selectField('limit-grace', 'Wenn das Limit erreicht ist', graceText(l.grace_mode), 'Podcasts dürfen die Folge beenden, Radio stoppt sofort.')}
      ${selectField('limit-max', 'Höchstens so lange weiterspielen', graceMaxText(l.grace_max_minutes), 'Danach stoppt die Box auch mitten im Titel oder Album.')}`,
    )}
    ${card(
      'Ruhezeiten',
      `${toggleRow('quiet', 'Ruhezeiten aktiv', q.enabled)}
      ${renderRules()}
      <div class="btns"><button class="btn" id="rule-new">+ Zeitfenster</button></div>
      ${selectField('quiet-grace', 'Wenn eine Ruhezeit beginnt', graceText(q.grace_mode))}
      ${selectField('quiet-max', 'Höchstens so lange weiterspielen', graceMaxText(q.grace_max_minutes), 'Danach stoppt die Box auch mitten im Titel oder Album.')}`,
    )}`
  drawRing($('#pt-hero', main), s)
  pt.sleepHtml = sleepCard(s)
  wireNow(main)
  for (const b of $$('[data-sleep]', main)) b.addEventListener('click', () => setTimeout(refreshPlaytime, 400))
  $('#pt-bonus', main).onclick = () => {
    const m = capMinutes(main)
    if (m) ptAction('bonus', m, `${m} Minuten mehr für heute`)
  }
  $('#pt-allow', main).onclick = () => {
    const m = capMinutes(main)
    if (m) ptAction('allow', m, `Sperren für ${m} Minuten aufgehoben`)
  }
  $('#pt-quiet', main).onclick = () => {
    const m = capMinutes(main)
    if (m) confirmSheet('Ruhe sofort', `Die Box stoppt jetzt und spielt ${m} Minuten lang nichts.`, 'Ruhe sofort', () => ptAction('quiet', m, `Ruhe für ${m} Minuten`), false)
  }
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  for (const el of $$('[data-day]', main)) el.onclick = () => openDay(Number(el.dataset.day), main)
  for (const el of $$('[data-rule]', main)) el.onclick = () => openRule(quietRules()[Number(el.dataset.rule)], main)
  $('#rule-new', main).onclick = () => openRule(null, main)
  for (const el of $$('[data-toggle]', main)) {
    el.onchange = async () => {
      const rules = structuredClone(pt.rules)
      const part = el.dataset.toggle === 'limit' ? rules.limit : rules.quiet
      part.enabled = el.checked
      const what = el.dataset.toggle === 'limit' ? 'Tageslimits' : 'Ruhezeiten'
      if (await savePlaytime(rules, `${what} ${el.checked ? 'an' : 'aus'}`)) drawPlaytime(main)
      else el.checked = !el.checked
    }
  }
  const hour = $('#reset-hour', main)
  hour.onchange = async () => {
    const v = Math.floor(Number(hour.value))
    if (!Number.isFinite(v) || v < 0 || v > 23) {
      hour.value = pt.rules.limit.reset_hour
      return toast('Bitte eine Stunde von 0 bis 23 eintragen', 'info')
    }
    const rules = structuredClone(pt.rules)
    rules.limit.reset_hour = v
    await savePlaytime(rules, `Neuer Tag beginnt um ${v} Uhr`)
  }
  const selects = {
    'limit-grace': ['Wenn das Limit erreicht ist', GRACE, (r) => r.limit, 'grace_mode'],
    'limit-max': ['Höchstens so lange weiterspielen', GRACE_MAX.map((m) => [m, graceMaxText(m)]), (r) => r.limit, 'grace_max_minutes'],
    'quiet-grace': ['Wenn eine Ruhezeit beginnt', GRACE, (r) => r.quiet, 'grace_mode'],
    'quiet-max': ['Höchstens so lange weiterspielen', GRACE_MAX.map((m) => [m, graceMaxText(m)]), (r) => r.quiet, 'grace_max_minutes'],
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
const sortKey = (t) => (t || '').toLowerCase().replace(/ä/g, 'a').replace(/ö/g, 'o').replace(/ü/g, 'u').replace(/ß/g, 'ss')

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

async function pageLibrary(main) {
  await loadMedia()
  const s = app.snap || (await loadSnap()) || {}
  const items = app.media.items.filter((i) => i.category === app.libCat)
  items.sort((a, b) => sortKey(a.artist || a.title).localeCompare(sortKey(b.artist || b.title)) || sortKey(a.title).localeCompare(sortKey(b.title)))
  main.innerHTML = `
    <div class="pills" role="tablist">${CATS.map(([id, name]) => `<button role="tab" data-cat="${id}" aria-selected="${id === app.libCat}">${name} (${app.media.items.filter((i) => i.category === id).length})</button>`).join('')}</div>
    <div class="btns"><button class="btn primary" id="add">${icon('plus', 18)}Hinzufügen</button></div>
    <div class="covers">${items.length ? items.map((i) => coverTile(i)).join('') : `<p class="covers-empty help">Hier ist noch nichts. Mit „Hinzufügen“ einen Link einfügen – wie das geht, steht unter „Ideen“.</p>`}</div>
    ${card('', `<div class="navlist">${navRow('wuensche', s.wishes_open ? `${s.wishes_open} offen` : 'keine offen')}${navRow('freigaben')}${navRow('inhalte')}<button class="navrow" data-go="spotify"><span class="tile">${icon('music', 18)}</span><span class="lbl"><b>Spotify einrichten</b><small>${esc(SPOTIFY_TEXT[s.spotify] || '')}</small></span><span class="chev">${icon('chevron', 18)}</span></button></div>`, 'nav-card')}`
  for (const b of $$('[data-cat]', main)) b.onclick = () => ((app.libCat = b.dataset.cat), pageLibrary(main))
  $('#add', main).onclick = () => openAddSheet(main)
  for (const t of $$('[data-item]', main)) t.onclick = () => openItemSheet(app.media.items.find((i) => i.id === t.dataset.item), main)
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
}

function coverTile(i) {
  const src = coverSrc(i.cover)
  const img = src ? `<img src="${esc(src)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''
  return `<button class="cover-tile" data-item="${esc(i.id)}"><span class="cover-img"><span class="cover-ph">${icon(i.source.kind === 'radio' ? 'wifi' : 'music', 28)}</span>${img}<span class="cover-badge">${esc(KINDS[i.source.kind] || '')}</span></span>
    <b>${esc(i.title)}</b><small>${esc(i.artist || 'ohne Künstler')}</small></button>`
}

function itemForm(i) {
  const artists = [...new Set(app.media.items.map((x) => x.artist).filter(Boolean))].sort()
  return `<div class="field"><label for="f-title">Name</label><input class="input" id="f-title" maxlength="200" value="${esc(i.title)}"></div>
    <div class="field"><label for="f-artist">Künstler <small>(Einträge mit gleichem Künstler stehen am Display zusammen)</small></label>
      <input class="input" id="f-artist" maxlength="200" list="artists" value="${esc(i.artist || '')}"><datalist id="artists">${artists.map((a) => `<option value="${esc(a)}">`).join('')}</datalist></div>
    <div class="field"><label>Reiter am Display</label><div class="seg" id="f-cat">${CATS.map(([id, name]) => `<button type="button" data-v="${id}" aria-pressed="${id === i.category}">${name}</button>`).join('')}</div></div>
    ${coverField('f-cover', 'Cover', 'leer: von der Quelle', i.cover)}
    <details class="help more"><summary>Mehr Einstellungen</summary>${optionFields(i)}</details>`
}
// Cover: Internet-Adresse oder ein eigenes Bild vom Handy
const coverField = (id, label, hint, value) => `<div class="field"><label for="${id}">${label} <small>(${hint})</small></label>
    <div class="field-pick"><span class="hit-cover" data-cover-show="${id}">${icon('image', 20)}${coverSrc(value) ? `<img src="${esc(coverSrc(value))}" alt="" referrerpolicy="no-referrer">` : ''}</span><input class="input" id="${id}" maxlength="2000" value="${esc(value || '')}" placeholder="https://…">
</div>
    <div class="btns"><button type="button" class="btn sm" data-cover-find="${id}">${icon('search', 16)}Cover suchen</button><label class="btn sm">${icon('image', 16)}Eigenes Bild<input type="file" accept="image/*" data-cover-file="${id}" hidden></label></div>
    <div data-cover-box="${id}" hidden></div></div>`
const SORTINGS = [['', 'Standard'], ['new', 'Neueste zuerst'], ['old', 'Älteste zuerst'], ['az', 'A–Z'], ['za', 'Z–A']]
const PICKS = [['', 'Alle'], ['newest', 'Nur die neuesten …'], ['oldest', 'Nur die ältesten …'], ['span', 'Von … bis …']]
const hasEpisodes = (i) => i.source.kind === 'podcast' || i.source.kind === 'ard'
// Reihenfolge, Zufall, Auswahl der Folgen, Bild des Künstlers (wie „Inhalte verwalten“ im Fork)
function optionFields(i) {
  const o = i.options || {}
  const [kind, rest = ''] = (o.pick || '').split(':')
  const [a, b] = kind === 'span' ? rest.split('-').map((n) => Number(n) + 1) : [rest || 10, '']
  return `${i.source.kind === 'radio' ? '' : `<div class="field"><label for="f-sort">${hasEpisodes(i) ? 'Reihenfolge der Folgen' : 'Reihenfolge der Alben dieses Künstlers'}</label><select class="input" id="f-sort">${SORTINGS.map(([v, l]) => `<option value="${v}" ${v === (o.sorting || '') ? 'selected' : ''}>${l}</option>`).join('')}</select></div>`}
    ${hasEpisodes(i) ? `<div class="field"><label for="f-pick">Welche Folgen das Display zeigt</label><select class="input" id="f-pick">${PICKS.map(([v, l]) => `<option value="${v}" ${v === kind ? 'selected' : ''}>${l}</option>`).join('')}</select>
      <div class="rule-times" id="f-pick-nums" ${kind ? '' : 'hidden'}><input class="input" id="f-pick-a" type="number" min="1" max="9999" value="${esc(a)}" aria-label="Anzahl bzw. von"><input class="input" id="f-pick-b" type="number" min="1" max="9999" value="${esc(b)}" aria-label="bis" ${kind === 'span' ? '' : 'hidden'}></div>
      <small>Gezählt wird ab der neuesten Folge (1 = die neueste).</small></div>` : ''}
    ${i.source.kind === 'spotify' ? mehr.sw('f-shuffle', 'Titel in zufälliger Reihenfolge', 'Für Musik; Hörspiele besser ohne.', !!o.shuffle) : ''}
    ${coverField('f-artist-cover', 'Bild des Künstlers', 'leer: das Cover des ersten Eintrags', o.artist_cover)}`
}
function readOptions(s, i) {
  const o = { ...(i.options || {}) }
  const num = (id) => Math.min(9999, Math.max(1, Math.floor(Number($(id, s).value)) || 1))
  if ($('#f-sort', s)) o.sorting = $('#f-sort', s).value
  if ($('#f-shuffle', s)) o.shuffle = $('#f-shuffle', s).checked
  const kind = $('#f-pick', s)?.value
  if (kind !== undefined) o.pick = !kind ? '' : kind === 'span' ? `span:${num('#f-pick-a') - 1}-${num('#f-pick-b') - 1}` : `${kind}:${num('#f-pick-a')}`
  o.artist_cover = $('#f-artist-cover', s).value.trim()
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
  const pick = $('#f-pick', s)
  if (pick)
    pick.onchange = () => {
      $('#f-pick-nums', s).hidden = !pick.value
      $('#f-pick-b', s).hidden = pick.value !== 'span'
    }
  for (const b of $$('#f-cat button', s)) b.onclick = () => $$('#f-cat button', s).forEach((x) => x.setAttribute('aria-pressed', String(x === b)))
}

function openItemSheet(item, main) {
  if (!item) return
  const playable = item.source.kind === 'spotify' || item.source.kind === 'radio'
  openSheet(`<h2>${esc(item.title)}</h2><p class="help tight">${esc(KINDS[item.source.kind])}</p>${itemForm(item)}
    <div class="btns"><button class="btn primary" id="i-save">Speichern</button>${playable ? `<button class="btn" id="i-play">${icon('chevron', 18)}Abspielen</button>` : ''}<button class="btn danger" id="i-del">Löschen</button></div>`, (s, close) => {
    wireSeg(s)
    $('#i-save', s).onclick = async () => {
      const changed = readForm(s, item)
      if (!changed.title) return toast('Bitte einen Namen eingeben.', 'info')
      if (await saveMedia(app.media.items.map((x) => (x.id === item.id ? changed : x)), 'Gespeichert')) {
        close()
        pageLibrary(main)
      }
    }
    $('#i-play', s)?.addEventListener('click', async () => {
      await api('/api/control', { method: 'POST', body: { action: 'play', id: item.id } })
      close()
      toast('Läuft auf der Box')
    })
    $('#i-del', s).onclick = () =>
      confirmSheet('Löschen', `„${item.title}“ von der Box nehmen?`, 'Löschen', async () => {
        if (await saveMedia(app.media.items.filter((x) => x.id !== item.id), 'Gelöscht')) pageLibrary(main)
      })
  })
}

// Hinzufügen: Link einfügen oder suchen (Podcasts, ARD Audiothek, Radio – wie die Suchen der Bibliothek im Fork)
const ADD_MODES = [
  ['link', 'Link'],
  ['spotify', 'Spotify'],
  ['playlists', 'Meine Playlists'],
  ['podcast', 'Podcast'],
  ['ard', 'ARD Audiothek'],
  ['radio', 'Radio'],
]
// Suchen in (nur Spotify)
const ONLY = [['', 'Alles'], ['artist', 'Künstler'], ['album', 'Alben'], ['playlist', 'Playlists'], ['show', 'Podcasts'], ['track', 'Titel']]
const ADD_HELP = {
  link: 'Link einfügen: Spotify (Album, Playlist, Hörbuch), ARD Audiothek (Sendung), Podcast-Feed oder Radio-Stream.',
  spotify: 'Sucht bei Spotify: Künstler, Hörspiele und Alben, Playlists und Podcasts.',
  playlists: 'Die Playlists des Spotify-Kontos der Box.',
  podcast: 'Sucht im Podcast-Verzeichnis von Apple. „Für Kinder“ zeigt nur Podcasts aus den Rubriken für Kinder.',
  ard: 'Sucht Sendungen in der ARD Audiothek.',
  radio: 'Sucht Sender bei radio-browser.info (nur geprüfte Sender, die die Box abspielen kann). „Für Kinder“ zeigt nur Kindersender.',
}

// kind: gleich mit dieser Quelle öffnen (aus der Anleitung „Inhalte“); after: statt zurück zur Bibliothek
function openAddSheet(main, kind = '', after = null) {
  let mode = 'link'
  let hits = []
  let kids = true
  let only = ''
  // Spotify-Suche eingerichtet? (wird beim ersten Wechsel auf „Spotify“ gefragt)
  let spotifySearch = null
  // (Vorschläge nur einmal je Art laden, solange das Blatt offen ist)
  const suggested = {}
  openSheet(`<h2>Hinzufügen</h2>
    <div class="pills" role="tablist" id="a-modes">${ADD_MODES.map(([id, name]) => `<button role="tab" data-mode="${id}" aria-selected="${id === mode}">${name}</button>`).join('')}</div>
    <p class="help tight" id="a-help"></p>
    <div class="field" id="a-field"><label for="a-link" id="a-label">Link</label><input class="input" id="a-link" maxlength="2000" autocomplete="off" enterkeyhint="search"></div>
    <div class="pills" role="tablist" id="a-kids" hidden><button role="tab" data-kids="1" aria-selected="true">Für Kinder</button><button role="tab" data-kids="0" aria-selected="false">Alles</button></div>
    <div class="pills" role="tablist" id="a-only" hidden>${ONLY.map(([v, l]) => `<button role="tab" data-only="${v}" aria-selected="${v === ''}">${l}</button>`).join('')}</div>
    <div class="btns" id="a-btns"><button class="btn primary" id="a-check">Prüfen</button></div><div id="a-hits" class="hits"></div><div id="a-more"></div>`, (s, close) => {
    const showForm = (item, chosen) => {
      $('#a-hits', s).innerHTML = ''
      $('#a-more', s).innerHTML = `${note(`${chosen ? 'Gewählt' : 'Gefunden'}: ${esc(KINDS[item.source.kind])}`)}${itemForm(item)}<div class="btns"><button class="btn primary" id="a-save">Hinzufügen</button><span id="a-pool"></span></div>`
      wireSeg(s)
      suche.releaseButton($('#a-pool', s), item)
      $('#a-save', s).onclick = async () => {
        const full = readForm(s, item)
        if (!full.title) return toast('Bitte einen Namen eingeben.', 'info')
        if (await saveMedia([...app.media.items, full], 'Hinzugefügt')) {
          app.libCat = full.category
          close()
          if (after) after()
          else pageLibrary(main)
        }
      }
      $('#a-more', s).scrollIntoView({ block: 'nearest' })
    }
    const showHits = (list, title, empty) => {
      hits = list
      $('#a-hits', s).innerHTML =
        (title && list.length ? `<h3 class="hits-title">${esc(title)}</h3>` : '') +
        (list.length
          ? list
              .map(
                (h, i) => `<button class="hit" data-hit="${i}"><span class="hit-cover">${icon(mode === 'radio' ? 'wifi' : 'music', 20)}${h.cover ? `<img src="${esc(h.cover)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''}</span>
                <span class="lbl"><b>${esc(h.title)}</b>${h.sub ? `<small>${esc(h.sub)}</small>` : ''}</span><span class="chev">${icon('plus', 18)}</span></button>`,
              )
              .join('')
          : empty)
      for (const el of $$('[data-hit]', s)) {
        el.onclick = () => {
          const h = hits[Number(el.dataset.hit)]
          const item = { id: newId(), artist: '', title: h.title, category: h.category || (mode === 'radio' ? 'other' : app.libCat), cover: h.cover || '', source: h.source }
          const artist = /^spotify:artist:([A-Za-z0-9]{1,64})$/.exec(h.source?.uri || '')
          if (!artist) return showForm(item, true)
          // Künstler: abonnieren (neue Folgen kommen von selbst) oder eine einzelne Kachel
          $('#a-hits', s).innerHTML = ''
          $('#a-more', s).innerHTML = `<h3 class="hits-title">${esc(h.title)}</h3>
            <p class="help">Abonnieren: Jedes Album kommt als eigene Kachel auf die Box, neue Folgen von selbst dazu. Wahlweise nur bestimmte Folgen.</p>
            <div class="btns"><button class="btn primary" id="a-abo">Abonnieren</button><button class="btn" id="a-one">Als eine Kachel</button><span id="a-pool"></span></div>`
          suche.releaseButton($('#a-pool', s), item)
          $('#a-abo', s).onclick = () => openAboSheet({ id: artist[1], name: h.title }, after || (() => pageLibrary(main)))
          $('#a-one', s).onclick = () => showForm(item, true)
        }
      }
    }
    // Vorschläge für Kinder (Podcasts mit ARD, Radio), solange noch nichts gesucht ist
    const suggest = async () => {
      const kindNow = mode
      if (kindNow !== 'podcast' && kindNow !== 'radio' && kindNow !== 'ard') return
      const key = kindNow === 'radio' ? 'radio' : 'podcast'
      if (!suggested[key]) {
        $('#a-hits', s).innerHTML = `<p class="help">Vorschläge werden geladen …</p>`
        const r = await api('/api/media/suggest', { method: 'POST', body: { kind: key } })
        suggested[key] = r.ok ? r.body.hits || [] : []
      }
      if (mode !== kindNow || $('#a-link', s).value.trim()) return
      showHits(suggested[key], 'Vorschläge für Kinder', '')
    }
    const setMode = (m) => {
      mode = m
      for (const b of $$('[data-mode]', s)) b.setAttribute('aria-selected', String(b.dataset.mode === m))
      $('#a-help', s).textContent = ADD_HELP[m]
      $('#a-label', s).textContent = m === 'link' ? 'Link' : 'Suchbegriff'
      const input = $('#a-link', s)
      input.value = ''
      input.placeholder = m === 'link' ? 'https://open.spotify.com/album/…' : m === 'radio' ? 'z. B. Kinderradio' : m === 'spotify' ? 'Hörspiel, Künstler oder Album' : 'z. B. Hörspiel'
      $('#a-check', s).textContent = m === 'link' ? 'Prüfen' : 'Suchen'
      $('#a-hits', s).innerHTML = ''
      $('#a-more', s).innerHTML = ''
      $('#a-kids', s).hidden = m !== 'podcast' && m !== 'radio'
      $('#a-only', s).hidden = m !== 'spotify'
      $('#a-field', s).hidden = false
      $('#a-btns', s).hidden = false
      if (m === 'spotify') spotifyMode()
      if (m === 'playlists') playlistsMode()
      suggest()
    }
    // Spotify: erst einrichten (Client ID und Secret), dann suchen
    const spotifyMode = async () => {
      if (spotifySearch === null) {
        const r = await api('/api/spotify')
        spotifySearch = r.ok && !!r.body.search
      }
      if (mode !== 'spotify' || spotifySearch) return
      $('#a-only', s).hidden = true
      $('#a-field', s).hidden = true
      $('#a-btns', s).hidden = true
      $('#a-help', s).innerHTML = `Für die Suche braucht die Box einmal eine eigene „App“ bei Spotify. Ohne sie geht es auch: unter „Link“ einen Spotify-Link einfügen.`
      spotifySearchSetup($('#a-more', s), () => {
        spotifySearch = true
        setMode('spotify')
      })
    }
    // die Playlists des verbundenen Kontos
    const playlistsMode = async () => {
      $('#a-field', s).hidden = true
      $('#a-btns', s).hidden = true
      $('#a-hits', s).innerHTML = '<p class="help">Playlists werden geladen …</p>'
      const r = await suche.myPlaylists()
      if (mode !== 'playlists') return
      if (r.error) $('#a-hits', s).innerHTML = note(esc(r.error), true)
      else showHits(r.hits, '', '<p class="help">Keine Playlists gefunden.</p>')
    }
    for (const b of $$('[data-mode]', s)) b.onclick = () => setMode(b.dataset.mode)
    for (const b of $$('[data-kids]', s))
      b.onclick = () => {
        kids = b.dataset.kids === '1'
        for (const x of $$('[data-kids]', s)) x.setAttribute('aria-selected', String(x === b))
        if ($('#a-link', s).value.trim()) run()
      }
    for (const b of $$('[data-only]', s))
      b.onclick = () => {
        only = b.dataset.only
        for (const x of $$('[data-only]', s)) x.setAttribute('aria-selected', String(x === b))
        if ($('#a-link', s).value.trim()) run()
      }
    setMode(ADD_HELP[kind] ? kind : 'link')
    const run = async () => {
      const btn = $('#a-check', s)
      if (btn.disabled) return
      const label = btn.textContent
      btn.disabled = true
      btn.textContent = mode === 'link' ? 'Prüfe …' : 'Suche …'
      const value = $('#a-link', s).value
      const r =
        mode === 'link'
          ? await api('/api/media/resolve', { method: 'POST', body: { link: value } })
          : await api('/api/media/search', { method: 'POST', body: { kind: mode, q: value, kids, only: mode === 'spotify' ? only : '' } })
      btn.disabled = false
      btn.textContent = label
      if (!r.ok) return toast(errText(r), 'info')
      $('#a-more', s).innerHTML = ''
      if (mode === 'link') {
        return showForm({ id: newId(), artist: '', title: r.body.title || '', category: r.body.category || app.libCat, cover: r.body.cover || '', source: r.body.source }, false)
      }
      showHits(
        r.body.hits || [],
        '',
        `<p class="help">Nichts gefunden. Anders schreiben oder kürzer suchen${kids && mode !== 'ard' ? ' – oder „Alles“ wählen' : ''}.</p>`,
      )
    }
    $('#a-check', s).onclick = run
    $('#a-link', s).onkeydown = (e) => {
      if (e.key === 'Enter') run()
    }
  })
}

/* ---------- Spotify-Suche einrichten: eigene App im Spotify-Entwicklerbereich (wie die MuPiBox) ---------- */

const SP_CREATE = 'https://developer.spotify.com/dashboard/create'
// (Redirect URI: die verschlüsselte Adresse der Box; dorthin schickt Spotify nach dem Verbinden des Kontos zurück)
const spApp = (redirect) => [
  ['App name', 'ZePoBox Suche'],
  ['App description', 'Suche für meine ZePoBox'],
  ['Redirect URIs', redirect],
]

function spotifySearchSetup(el, redirect, done) {
  el.innerHTML = `<ol class="help steps">
      <li>„Spotify-Seite öffnen“ antippen und mit dem <b>Spotify-Konto der Box</b> anmelden – wie beim Schlüssel für den Player.
        <div class="btns"><a class="btn" href="${SP_CREATE}" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}Spotify-Seite öffnen</a></div></li>
      <li>Im Formular „Create app“ diese drei Felder ausfüllen. Antippen kopiert den Text:
        <div class="sp-copy">${spApp(redirect).map(([label, text]) => `<div><small>${esc(label)}</small><button class="btn" data-copy="${esc(text)}">${icon('copy', 16)}<span class="mono">${esc(text)}</span></button></div>`).join('')}</div>
        Nach der Adresse bei „Redirect URIs“ auf „Add“ tippen. Über sie kommst du später zur Box zurück, wenn du das Spotify-Konto für Smart-Sync verbindest.</li>
      <li>Fragt Spotify nach der Schnittstelle („Which API/SDKs…“): <b>Web API</b> ankreuzen. Den Bedingungen zustimmen und „Save“ tippen.</li>
      <li>Auf der Seite der neuen App steht die <b>Client ID</b>: kopieren und unten einfügen. Dann „View client secret“ antippen und das <b>Client Secret</b> genauso.</li>
    </ol>
    <div class="field"><label for="sp-id">Client ID</label><input class="input mono" id="sp-id" autocomplete="off" spellcheck="false" placeholder="32 Zeichen"></div>
    <div class="field"><label for="sp-secret">Client Secret</label><input class="input mono" id="sp-secret" autocomplete="off" spellcheck="false" placeholder="32 Zeichen"></div>
    <div class="btns"><button class="btn primary" id="sp-save">Prüfen und speichern</button></div>`
  for (const b of $$('[data-copy]', el)) b.onclick = () => copyText(b.dataset.copy, b)
  $('#sp-save', el).onclick = async () => {
    const btn = $('#sp-save', el)
    if (btn.disabled) return
    btn.disabled = true
    btn.textContent = 'Prüfe bei Spotify …'
    const r = await api('/api/spotify/search', { method: 'POST', body: { clientId: $('#sp-id', el).value, clientSecret: $('#sp-secret', el).value } })
    btn.disabled = false
    btn.textContent = 'Prüfen und speichern'
    if (!r.ok) return toast(errText(r), 'info')
    toast('Die Spotify-Suche ist eingerichtet')
    done()
  }
}

/* ---------- Spotify einrichten (Bauplan 3.1a) ---------- */

async function pageSpotify(main) {
  let shownReady = false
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
    if (!r.ok) return
    const sp = r.body
    if (keepInput && document.activeElement?.id === 'key') return
    if (sp.state === 'ready') {
      // (schon gezeigt: nicht neu zeichnen, sonst wäre Getipptes weg – nur den Stand des Abgleichs)
      if (keepInput && shownReady) {
        const st = $('#sync-status')
        if (st) st.textContent = syncStatusText(sp)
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
            ? `<p class="help">Die Suche ist eingerichtet: Bibliothek › Hinzufügen › Spotify.</p><div class="btns"><button class="btn" id="sp-new">Neue Zugangsdaten</button><button class="btn" id="sp-off">Suche ausschalten</button></div><div id="sp-setup"></div>`
            : `<p class="help">Der Player spielt nur ab. Zum Suchen wie in der MuPiBox braucht die Box einmal eine eigene „App“ bei Spotify (kostet nichts, etwa drei Minuten). Damit gehen dann auch Smart-Sync und Künstler-Abos.</p><div id="sp-setup"></div>`,
        ) +
        (sp.search ? spotifySyncHtml(sp) + spotifyAbosHtml(sp) : '')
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
          confirmSheet('Suche ausschalten', 'Ohne Client ID und Secret gehen auch Smart-Sync und die Künstler-Abos nicht mehr. Die Kacheln auf der Box bleiben.', 'Ausschalten', async () => {
            const r = await api('/api/spotify/search', { method: 'POST', body: { clientId: '', clientSecret: '' } })
            if (!r.ok) return toast(errText(r), 'info')
            toast('Spotify-Suche ausgeschaltet')
            again()
          })
      if (sp.search) wireSpotifySync(main, sp, again)
      return
    }
    shownReady = false
    drawSteps(sp, false)
  }
  const drawSteps = (sp, forceKey) => {
    const step3 = sp.hasKey && !forceKey
    main.innerHTML = `
      ${card('Was du brauchst', `<p class="help">Die Anmeldedaten des <b>Spotify-Kontos dieser Box</b> (mit Premium) und ein Handy im selben WLAN wie die Box. Ohne Premium gibt Spotify keinen Schlüssel heraus.</p>`)}
      ${card('1 · Schlüssel holen', `<ol class="help steps">
          <li>Die Spotify-Seite öffnen und mit dem Konto <b>der Box</b> anmelden. Bist du schon mit deinem eigenen Konto angemeldet? Erst oben rechts abmelden – oder den Link in einem privaten Tab öffnen.</li>
          <li>Falls gefragt: die Bedingungen akzeptieren.</li><li>„Generate API key“ antippen.</li><li>Den Schlüssel kopieren und hierher zurückkommen.</li></ol>
        <div class="btns"><a class="btn primary" href="https://developer.spotify.com/dashboard/soloist" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}Spotify-Seite öffnen</a><button class="btn" id="copy">${icon('copy', 18)}Link kopieren</button></div>`)}
      ${card('2 · Schlüssel einfügen', `<div class="field"><label for="key">Schlüssel</label><input class="input mono" id="key" autocomplete="off" spellcheck="false" placeholder="Schlüssel hier einfügen"></div>
        <div class="btns"><button class="btn primary" id="savekey">Weiter</button></div>`)}
      ${step3 ? card('3 · Koppeln', `${sp.state === 'starting' ? note('Der Spotify-Player wird geladen …') : ''}${sp.state === 'broken' ? note(`Spotify geht gerade nicht. ${esc(sp.detail)}`, true) : ''}
        <p class="help">Öffne Spotify auf einem Handy <b>im selben WLAN</b>, angemeldet mit dem Konto der Box. Tippe auf das Geräte-Symbol und wähle <b>„${esc(sp.deviceName)}“</b>. Spiele kurz etwas ab.</p>
        <p class="help">Diese Seite wird von selbst grün, sobald die Box gekoppelt ist. Taucht die Box nicht auf: Ist das Handy im selben WLAN (kein Gast-WLAN, kein VPN)?</p>`) : ''}`
    $('#copy').onclick = async () => {
      try {
        await navigator.clipboard.writeText('https://developer.spotify.com/dashboard/soloist')
        toast('Link kopiert')
      } catch {
        toast('Kopieren geht hier nicht', 'info')
      }
    }
    $('#savekey').onclick = async () => {
      const r = await api('/api/spotify/key', { method: 'POST', body: { key: $('#key').value } })
      if (!r.ok) return toast(errText(r), 'info')
      toast('Schlüssel gespeichert – Spotify startet')
      setTimeout(() => draw(), 1500)
    }
  }
  await draw()
  every(3000, () => draw(true))
}

/* ---------- Smart-Sync und Künstler-Abos (wie im Fork) ---------- */

const SYNC_INTERVALS = [5, 15, 30, 60, 120, 240]
const catName = (c) => (CATS.find((x) => x[0] === c) || CATS[0])[1]

function syncStatusText(sp) {
  const st = sp.status || {}
  if (st.running) return 'Gleicht gerade ab …'
  const when = st.last ? new Date(st.last * 1000).toLocaleString('de-DE', { dateStyle: 'short', timeStyle: 'short' }) : ''
  if (st.text) return `${st.text}${when ? ` · ${when}` : ''}`
  return sp.sync.items ? `${sp.sync.items} Einträge von Spotify` : 'Noch nicht abgeglichen.'
}

function spotifySyncHtml(sp) {
  const s = sp.sync
  if (!sp.konto)
    return card(
      'Smart-Sync',
      `<p class="help">Playlists in deinem Spotify-Konto, deren Name mit <b>„${esc(s.prefix)}“</b> beginnt (z. B. „${esc(s.prefix)} Hörspiele“), landen von selbst auf der Box – jedes Album darin als eigene Kachel. Neue Alben in der Playlist kommen dazu, entfernte gehen. Dafür verbindest du das Spotify-Konto einmal mit der Box.</p>
      ${sp.redirectChanged ? note('Die Adresse der Box hat sich geändert. Bitte die neue Adresse aus Schritt 1 bei Spotify eintragen.', true) : ''}
      <ol class="help steps">
        <li>Auf der Spotify-Seite deine App öffnen (z. B. „ZePoBox Suche“), „Settings“ › „Edit“. Bei „Redirect URIs“ diese Adresse eintragen, „Add“ und ganz unten „Save“ tippen. Steht sie schon dort: weiter mit Schritt 2.
          <div class="sp-copy"><div><button class="btn" data-copy="${esc(sp.redirect)}">${icon('copy', 16)}<span class="mono">${esc(sp.redirect)}</span></button></div></div>
          <div class="btns"><a class="btn" href="https://developer.spotify.com/dashboard" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}Spotify-Seite öffnen</a></div></li>
        <li>„Mit Spotify verbinden“ antippen, mit dem Konto anmelden, dessen Playlists auf die Box sollen, und „Zustimmen“ tippen. Danach kommst du von selbst hierher zurück.
          <div class="btns"><button class="btn primary" id="sp-connect">Mit Spotify verbinden</button></div></li>
      </ol>
      <details class="help"><summary>Nicht von selbst zurückgekommen?</summary>
        <p>Die ganze Adresse aus der Adresszeile des Browsers kopieren (sie enthält „code=“) und hier einfügen:</p>
        <div class="field"><input class="input mono" id="sp-back" autocomplete="off" spellcheck="false" placeholder="Adresse einfügen"></div>
        <div class="btns"><button class="btn" id="sp-back-go">Übernehmen</button></div></details>`,
    )
  const lists = sp.status?.playlists || []
  return card(
    'Smart-Sync',
    `<div class="row"><span class="lbl"><b>Verbunden${sp.konto.name ? ` als ${esc(sp.konto.name)}` : ''}</b><small id="sync-status">${esc(syncStatusText(sp))}</small></span></div>
    ${sp.konto.premium ? '' : note('Dieses Konto hat kein Premium. Abgleichen geht trotzdem, abspielen kann die Box nur mit Premium.', true)}
    ${lists.length ? `<p class="help tight">Gefundene Playlists:</p>${lists.map(([name, cat, n]) => `<div class="row"><span class="lbl"><b>${esc(name)}</b><small>${esc(catName(cat))} · ${n} ${n === 1 ? 'Eintrag' : 'Einträge'}</small></span></div>`).join('')}` : ''}
    <div class="row"><span class="lbl"><b>Playlists abgleichen</b><small>Aus: Es kommt nichts mehr dazu, vorhandene Kacheln bleiben.</small></span><label class="switch"><input type="checkbox" id="sync-on" ${s.enabled ? 'checked' : ''} aria-label="Playlists abgleichen"><span></span></label></div>
    <div class="field"><label for="sync-prefix">Playlist-Präfix</label><input class="input" id="sync-prefix" maxlength="40" value="${esc(s.prefix)}" autocomplete="off"></div>
    <div class="field"><label for="sync-int">Abgleichen alle</label><select class="input" id="sync-int">${SYNC_INTERVALS.map((m) => `<option value="${m}" ${m === s.interval ? 'selected' : ''}>${m < 60 ? `${m} Minuten` : m === 60 ? '1 Stunde' : `${m / 60} Stunden`}</option>`).join('')}</select></div>
    <p class="help">Rubrik: Steht im Namen der Playlist „Hörspiel“ oder „Hörbuch“, kommen die Alben zu den Hörspielen, bei „Podcast“ oder „Radio“ zu Radio & Podcasts, sonst zur Musik.</p>
    <div class="btns"><button class="btn primary" id="sync-save">Speichern</button><button class="btn" id="sync-now">Jetzt abgleichen</button><button class="btn" id="sp-disconnect">Konto trennen</button></div>
    ${s.hidden ? `<p class="help">${s.hidden} gelöschte ${s.hidden === 1 ? 'Eintrag kommt' : 'Einträge kommen'} beim Abgleich nicht wieder. <button class="btn" id="sync-unhide">Zurückholen</button></p>` : ''}`,
  )
}

function spotifyAbosHtml(sp) {
  const abos = sp.sync.abos || []
  return card(
    'Künstler-Abos',
    (abos.length
      ? abos
          .map(
            (a, i) => `<div class="row"><span class="lbl"><b>${esc(a.name || 'Künstler')}</b><small>${esc(catName(a.category))} · Folge ${a.from}${a.to ? `–${a.to}` : ' bis zur neuesten'}${a.out?.length ? ` · ${a.out.length} ausgeschlossen` : ''}</small></span>
            <button class="btn" data-abo-edit="${i}">Ändern</button><button class="btn" data-abo-del="${i}">Entfernen</button></div>`,
          )
          .join('')
      : '') +
      `<p class="help">${abos.length ? 'Neue Folgen kommen von selbst auf die Box. ' : 'Bei einer Hörspielreihe kommen so neue Folgen von selbst auf die Box. '}Abonnieren: Bibliothek › Hinzufügen › Spotify, den Künstler suchen und antippen. Geht auch ohne verbundenes Konto.</p>`,
  )
}

// Zu Spotify „Zustimmen“. Zurück geht es über https zur Box: Traut dieses Gerät ihrem Zertifikat noch nicht, zeigt der
// Browser dabei eine Warnung – das sagt die Seite vorher.
async function connectSpotify(redirect, search) {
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

function wireSpotifySync(main, sp, again) {
  for (const b of $$('[data-copy]', main)) b.onclick = () => copyText(b.dataset.copy, b)
  const action = async (body, okText) => {
    const r = await api('/api/spotify/sync/action', { method: 'POST', body })
    if (!r.ok) return toast(errText(r), 'info')
    toast(okText)
    again()
  }
  $('#sp-connect')?.addEventListener('click', () => connectSpotify(sp.redirect, false))
  $('#sp-back-go')?.addEventListener('click', async () => {
    const r = await api('/api/spotify/konto/finish', { method: 'POST', body: { back: $('#sp-back').value } })
    if (!r.ok) return toast(errText(r), 'info')
    toast('Mit Spotify verbunden')
    again()
  })
  $('#sync-save')?.addEventListener('click', async () => {
    const body = { enabled: $('#sync-on').checked, prefix: $('#sync-prefix').value, interval: Number($('#sync-int').value) }
    const r = await api('/api/spotify/sync', { method: 'POST', body })
    if (!r.ok) return toast(errText(r), 'info')
    toast('Gespeichert – gleiche ab')
    again()
  })
  $('#sync-now')?.addEventListener('click', () => action({ action: 'now' }, 'Abgleich gestartet'))
  $('#sync-unhide')?.addEventListener('click', () => action({ action: 'unhide' }, 'Kommen beim nächsten Abgleich wieder'))
  $('#sp-disconnect')?.addEventListener('click', () =>
    confirmSheet('Konto trennen', 'Die Box liest die Playlists dann nicht mehr. Die Kacheln, die schon auf der Box sind, bleiben.', 'Trennen', async () => {
      const r = await api('/api/spotify/konto/end', { method: 'POST' })
      if (!r.ok) return toast(errText(r), 'info')
      toast('Konto getrennt')
      again()
    }),
  )
  const abos = sp.sync.abos || []
  for (const b of $$('[data-abo-edit]', main)) b.onclick = () => openAboSheet(abos[Number(b.dataset.aboEdit)], again)
  for (const b of $$('[data-abo-del]', main))
    b.onclick = () => {
      const a = abos[Number(b.dataset.aboDel)]
      confirmSheet('Abo entfernen', `„${a.name}“ nicht mehr abonnieren? Seine Folgen gehen beim nächsten Abgleich von der Box.`, 'Entfernen', () => action({ action: 'unabo', abo: a }, 'Abo entfernt'))
    }
}

// Künstler abonnieren oder das Abo ändern: Rubrik und Folge von–bis
async function openAboSheet(abo, after) {
  const a = { from: 1, to: 0, category: 'audiobook', ...abo }
  openSheet(`<h2>${esc(a.name || 'Künstler')} abonnieren</h2>
    <p class="help tight">Alle Alben des Künstlers kommen auf die Box, neue von selbst dazu. Gezählt wird ab der ältesten Veröffentlichung.</p>
    <div class="field"><label>Rubrik</label><div class="seg" id="f-cat">${CATS.map(([id, name]) => `<button type="button" data-v="${id}" aria-pressed="${id === a.category}">${name}</button>`).join('')}</div></div>
    <div id="abo-range"><p class="help">Folgen werden geladen …</p></div>
    <div class="btns"><button class="btn primary" id="abo-save">${abo.from ? 'Speichern' : 'Abonnieren'}</button></div>`, async (s, close) => {
    wireSeg(s)
    const r = await api('/api/spotify/artist', { method: 'POST', body: { id: a.id } })
    const albums = r.ok ? r.body.albums || [] : []
    const opts = (sel, last) =>
      (last ? `<option value="0" ${sel === 0 ? 'selected' : ''}>bis zur neuesten</option>` : '') +
      albums.map(([n, title]) => `<option value="${n}" ${n === sel ? 'selected' : ''}>${n} · ${esc(title)}</option>`).join('')
    $('#abo-range', s).innerHTML = albums.length
      ? `<div class="field"><label for="abo-from">Ab Folge</label><select class="input" id="abo-from">${opts(a.from, false)}</select></div>
         <div class="field"><label for="abo-to">Bis Folge</label><select class="input" id="abo-to">${opts(a.to, true)}</select></div>
         <p class="help">${albums.length} Alben bei Spotify.</p>
         <details class="help more"><summary>Einzelne Alben ein- oder ausschließen</summary><div class="rows abo-albums">${albums.map(([n, title, id]) => mehr.sw(`al-${id}`, `${n} · ${title}`, '', !(a.out || []).includes(id))).join('')}</div></details>`
      : `${r.ok ? '' : note(esc(errText(r)), true)}<div class="field"><label for="abo-from">Ab Folge (Nummer)</label><input class="input" id="abo-from" type="number" min="1" value="${a.from}"></div>
         <div class="field"><label for="abo-to">Bis Folge (0 = bis zur neuesten)</label><input class="input" id="abo-to" type="number" min="0" value="${a.to}"></div>`
    $('#abo-save', s).onclick = async () => {
      const body = {
        action: 'abo',
        abo: { id: a.id, name: a.name || '', category: $('#f-cat [aria-pressed="true"]', s)?.dataset.v || 'audiobook', from: Number($('#abo-from', s).value) || 1, to: Number($('#abo-to', s).value) || 0, out: albums.length ? albums.filter(([, , id]) => !$(`#al-${id}`, s).checked).map(([, , id]) => id) : a.out || [] },
      }
      const res = await api('/api/spotify/sync/action', { method: 'POST', body })
      if (!res.ok) return toast(errText(res), 'info')
      close()
      toast('Abonniert – die Folgen kommen gleich auf die Box')
      after?.()
    }
  })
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
        <div class="btns"><button class="btn primary" data-go="inhalte">Inhalte hinzufügen</button><button class="btn" data-go="start">Zur Startseite</button></div>`)))
        return
      for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
      return
    }
    const spotifyOk = s.spotify === 'ready'
    const steps = [
      {
        done: spotifyOk,
        title: 'Spotify verbinden',
        text: spotifyOk ? `Verbunden. In der Spotify-App heißt die Box „${esc(s.box_name)}“.` : `Für Hörspiele und Musik von Spotify (Konto mit Premium). Ohne Spotify gehen ARD Audiothek, Podcasts und Radio trotzdem.`,
        go: 'spotify',
        btn: spotifyOk ? 'Ansehen' : 'Einrichten',
      },
      {
        done: s.items > 0,
        title: 'Hörspiele und Musik auf die Box',
        text: s.items > 0 ? `${s.items} ${s.items === 1 ? 'Eintrag' : 'Einträge'} auf der Box. Es dürfen gern mehr werden.` : 'Ideen und Schritt-für-Schritt-Anleitung: Spotify, ARD Audiothek, Podcasts, Radio oder die Kacheln einer MuPiBox.',
        go: 'inhalte',
        btn: s.items > 0 ? 'Mehr hinzufügen' : 'Los geht\'s',
      },
      {
        done: st.diagnose_gefragt,
        title: 'Anonyme Fehlerberichte',
        text: st.diagnose_gefragt
          ? (st.diagnose_senden ? 'Ja: Die Box sendet anonyme Fehlerberichte. Jederzeit abschaltbar unter Einstellungen › Zustand & Fehlerberichte.' : 'Nein: Die Box sendet keine Fehlerberichte. Ändern unter Einstellungen › Zustand & Fehlerberichte.')
          : `${DIAG_KURZ} Darf die Box solche Berichte senden?`,
        go: 'zustand',
        btn: 'Ansehen',
        ask: !st.diagnose_gefragt,
      },
      {
        done: app.hasPassword,
        title: 'Passwort für den PC (freiwillig)',
        text: app.hasPassword ? 'Gesetzt. Die Eltern-Seite geht auch am PC.' : 'Dieses Handy bleibt 180 Tage angemeldet. Mit Passwort geht die Eltern-Seite auch am PC.',
        go: 'passwort',
        btn: app.hasPassword ? 'Ändern' : 'Passwort setzen',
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
            <div class="btns">${
              x.ask
                ? `<button class="btn primary" data-diag="1">Ja, senden</button><button class="btn" data-diag="0">Nein</button><button class="btn" data-go="${x.go}">Was wird gesendet?</button>`
                : `<button class="btn${i === next ? ' primary' : ''}" data-go="${x.go}">${x.btn}</button>`
            }</div>`,
          ),
        )
        .join('')}
      ${card('', `<p class="help">Fertig? Dann zeigt das Display die Startseite.</p><div class="btns"><button class="btn${next < 0 ? ' primary' : ''}" id="finish">Einrichtung abschließen</button></div>`)}`
    if (!show(html)) return
    for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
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
  const how = (title, steps, buttons, extra = '') =>
    card(title, `<ol class="help steps">${steps.map((x) => `<li>${x}</li>`).join('')}</ol>${extra}<div class="btns">${buttons}</div>`)
  const add = (kind, label = 'Link einfügen') => `<button class="btn primary" data-add="${kind}">${icon('plus', 18)}${label}</button>`
  const ext = (href, label) => `<a class="btn" href="${href}" target="_blank" rel="noopener noreferrer">${icon('ext', 18)}${label}</a>`
  main.innerHTML = `
    ${card('', `<p class="help">Auf der Box ist, was du hier hinzufügst – sie zeigt es sofort am Display. Jeder Eintrag ist ein Link: zu einem Album, einer Sendung, einem Podcast oder einem Sender.
      ${app.media.items.length ? `Gerade sind <b>${app.media.items.length}</b> Einträge auf der Box.` : 'Gerade ist die Box noch leer.'}</p>
      <p class="help"><b>Tipp:</b> Einträge mit gleichem „Künstler“ liegen am Display hinter einem Cover – praktisch für Hörspielserien mit vielen Folgen.</p>`)}
    ${how(
      'Hörspiele und Musik von Spotify',
      ['In der Spotify-App das Hörspiel, Album oder die Playlist öffnen.', 'Auf ⋯ (drei Punkte) › Teilen › <b>Link kopieren</b> tippen.', 'Hier „Link einfügen“ antippen und den Link einsetzen.'],
      spotifyOk ? add('spotify') : `<button class="btn primary" data-go="spotify">Erst Spotify einrichten</button>${add('spotify', 'Trotzdem einfügen')}`,
      spotifyOk ? '' : note('Spotify ist noch nicht eingerichtet: Einträge lassen sich schon anlegen, spielen aber erst danach.', true),
    )}
    ${how(
      'ARD Audiothek: kostenlos, ohne Konto',
      ['„Suchen“ antippen und den Namen einer Sendung eingeben (z. B. „Hörspiel“, „Kakadu“, „Gute Nacht“).', 'Einen Treffer antippen und „Hinzufügen“. Neue Folgen erscheinen dann von selbst auf der Box.'],
      `${add('ard', 'Suchen')}${ext('https://www.ardaudiothek.de/', 'ARD Audiothek ansehen')}`,
    )}
    ${how(
      'Podcasts',
      ['„Suchen“ antippen und den Namen des Podcasts eingeben.', 'Einen Treffer antippen und „Hinzufügen“. Die Box holt neue Folgen selbst.'],
      add('podcast', 'Suchen'),
      '<p class="help">Nicht gefunden? Im Blatt auf „Link“ wechseln und die Adresse des Feeds (RSS) einfügen.</p>',
    )}
    ${how(
      'Radio',
      ['„Suchen“ antippen und den Namen des Senders eingeben.', 'Einen Treffer antippen und „Hinzufügen“.'],
      add('radio', 'Suchen'),
    )}
    ${card(
      'Von einer MuPiBox übernehmen',
      `<p class="help">Die Datei <b>data.json</b> einer MuPiBox enthält ihre Kacheln. Wähle sie hier aus: Neue Einträge kommen dazu, vorhandene bleiben. Was die ZePoBox noch nicht spielen kann (z. B. ganze Künstler, lokale Dateien), wird ausgelassen und gezählt.</p>
      <div class="field"><input class="input" type="file" id="mupi-file" accept="application/json,.json"></div>
      <div class="btns"><button class="btn primary" id="mupi-go">${icon('download', 18)}Übernehmen</button></div><div id="mupi-out"></div>`,
    )}
    ${card('', `<div class="navlist">${navRow('backup')}</div><p class="help">Backup einer anderen ZePoBox einspielen: dort unter Einstellungen › Backup herunterladen und hier zurückholen.</p>`, 'nav-card')}
    ${s.setup ? card('', `<div class="btns"><button class="btn primary" data-go="einrichten">Zurück zur Einrichtung</button></div>`) : ''}`
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  for (const b of $$('[data-add]', main))
    b.onclick = () =>
      openAddSheet(main, b.dataset.add, async () => {
        await loadSnap()
        pageContent(main)
      })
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
    <div id="set-hits"></div><div id="set-all" class="stack">${GROUPS.map(([title, ids]) => card(title, `<div class="navlist">${ids.map((id) => navRow(id)).join('')}</div>`, 'nav-card')).join('')}</div>`
  mehr.wireFind(main)
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
}

async function loadSettings() {
  const r = await api('/api/settings')
  if (!r.ok) throw new Error(errText(r))
  return r.body
}
async function saveSettings(change) {
  const now = await loadSettings()
  const r = await api('/api/settings', { method: 'PUT', body: { ...now, ...change } })
  if (r.ok) toast('Gespeichert')
  else toast(errText(r), 'info')
  return r.ok ? r.body : null
}

async function pageVolume(main) {
  const st = await loadSettings()
  const s = (await loadSnap()) || { volume: st.volume_start }
  main.innerHTML = card('', `${slider('vol', 'Lautstärke jetzt', s.volume, 0, st.volume_max, 5)}
    ${slider('volMax', 'Maximum (Hörschutz)', st.volume_max, 10, 100, 5)}<small class="help">Gilt für Display, Eltern-Seite und Bluetooth-Kopfhörer.</small>
    ${mehr.sw('vol-fixed', 'Beim Start auf festen Wert setzen', 'Aus: Die Box ist nach dem Einschalten so laut wie vor dem Ausschalten.', st.volume_fixed_start)}
    ${st.volume_fixed_start ? slider('volStart', 'Lautstärke beim Einschalten', st.volume_start, 0, 100, 5) : ''}`)
  $('#vol-fixed', main).onchange = async (e) => (await saveSettings({ volume_fixed_start: e.target.checked })) && pageVolume(main)
  const pct = (v) => `${v} %`
  wireSlider(main, 'vol', pct, (v) => api('/api/control', { method: 'POST', body: { action: 'volume', value: v } }))
  wireSlider(main, 'volMax', pct, async (v) => (await saveSettings({ volume_max: v })) && pageVolume(main))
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

async function pageAutoOff(main) {
  const st = await loadSettings()
  const never = (v) => (v === 0 ? 'nie' : `${v} min`)
  const pick = (list, v) => Math.max(0, list.findIndex((x) => x >= v))
  main.innerHTML = card('', `${slider('idle', 'Box aus, wenn nichts läuft und niemand drückt, nach', pick(IDLE, st.idle_off_minutes), 0, IDLE.length - 1, 1, (i) => never(IDLE[i]))}
    ${slider('disp', 'Display dunkel ohne Berührung nach', pick(DISPLAY, st.display_off_minutes), 0, DISPLAY.length - 1, 1, (i) => never(DISPLAY[i]))}
    ${slider('hold', 'Ein-/Aus-Taster: so lange drücken, bis die Box ausgeht', st.button_hold, 1, 5, 1, (v) => `${v} s`)}
    <small class="help">Den Schlaftimer stellst du unter „Spielzeit“ oder auf der Startseite.</small>`)
  wireSlider(main, 'idle', (i) => never(IDLE[i]), (i) => saveSettings({ idle_off_minutes: IDLE[i] }))
  wireSlider(main, 'hold', (v) => `${v} s`, (v) => saveSettings({ button_hold: v }))
  wireSlider(main, 'disp', (i) => never(DISPLAY[i]), (i) => saveSettings({ display_off_minutes: DISPLAY[i] }))
}

const EP_DAYS = [['1 Monat', 30], ['3 Monate', 90], ['6 Monate', 180], ['1 Jahr', 365], ['Unbegrenzt', 0]]
const tenths = (v) => `${(v / 10).toLocaleString('de-DE')} s`

// Display & Bedienung (wie im Fork): Helligkeit, abends dunkler, Rubriken, Haltezeiten, Podcasts
async function pageDisplay(main) {
  const st = await loadSettings()
  const d = { brightness: 100, night_dim: false, night_from: 19, night_to: 7, night_brightness: 40, hidden: [], ...st.display }
  const hours = (sel) => Array.from({ length: 24 }, (_, h) => `<option value="${h}" ${h === sel ? 'selected' : ''}>${h} Uhr</option>`).join('')
  const save = async (change) => {
    const saved = await saveSettings({ display: { ...d, ...change } })
    if (saved) Object.assign(d, saved.display)
    return saved
  }
  main.innerHTML =
    card('Helligkeit', `${slider('bright', 'Helligkeit', d.brightness, 10, 100, 5)}
      <small class="help">Ab Werk 100 %. Weniger kann bei manchen Displays (z. B. Waveshare) flackern.</small>`) +
    card('Abends dunkler', `<div class="row"><span class="lbl"><b>Abends dunkler</b><small>Nach der Uhr der Box</small></span><label class="switch"><input type="checkbox" id="night-on" ${d.night_dim ? 'checked' : ''} aria-label="Abends dunkler"><span></span></label></div>
      <div class="field"><label for="night-from">Ab</label><select class="input" id="night-from">${hours(d.night_from)}</select></div>
      <div class="field"><label for="night-to">Bis</label><select class="input" id="night-to">${hours(d.night_to)}</select></div>
      ${slider('nightBright', 'Helligkeit am Abend', d.night_brightness, 10, 100, 5)}`) +
    card('Rubriken am Display', `${CATS.map(([id, name]) => `<div class="row"><span class="lbl"><b>${name}</b><small>${d.hidden.includes(id) ? 'ausgeblendet' : 'wird gezeigt'}</small></span><label class="switch"><input type="checkbox" data-cat="${id}" ${d.hidden.includes(id) ? '' : 'checked'} aria-label="${name} zeigen"><span></span></label></div>`).join('')}
      <small class="help">Ausgeblendete Rubriken sieht das Kind nicht mehr; die Einträge bleiben in der Bibliothek. Eine Rubrik bleibt immer.</small>
      <div id="start-cat-box"></div>`) +
    card('Haltezeiten & Fortsetzen', `${slider('resume', 'Einträge unter „Weiterhören“', d.resume_count, 1, 99, 1, (v) => String(v))}
      ${slider('listHold', 'Haltezeit für die Titelliste', d.list_hold, 5, 50, 5, tenths)}<small class="help">So lange das Cover im Player gedrückt halten, bis die Titelliste aufgeht.</small>
      ${slider('setHold', 'Haltezeit für den Einstellungszugang', d.settings_hold, 10, 100, 10, tenths)}<small class="help">So lange das WLAN-Zeichen oben rechts drücken, bis die Einstellungen aufgehen.</small>`) +
    card('Podcasts', `<p class="help">Wo eine Folge aufgehört wurde, was neu ist und wie weit gehört.</p>
      ${mehr.sw('ep-resume', 'An der letzten Stelle weiterhören', '', d.episode_resume)}
      <div class="field"><label for="ep-days">Stelle merken für</label><select class="input" id="ep-days">${EP_DAYS.map(([l, v]) => `<option value="${v}" ${v === d.episode_days ? 'selected' : ''}>${l}</option>`).join('')}</select></div>
      ${mehr.sw('ep-new', 'Neue Folgen markieren', 'Ein Punkt auf dem Podcast und der neuen Folge. Weg, sobald die Folge angespielt wurde oder die Zeit um ist.', d.episode_new)}
      <div class="field"><label>Als neu markieren für</label>${mehr.seg('ep-new-days', [3, 7, 14].map((n) => [n, `${n} Tage`]), d.episode_new_days)}</div>
      ${mehr.sw('ep-progress', 'Hörstand auf dem Display zeigen', 'Ein Balken bei angefangenen Folgen, ein Haken bei zu Ende gehörten.', d.episode_progress)}`) +
    card('Spotify', mehr.sw('stall', 'Hängenden Titel neu laden', 'Bleibt ein Spotify-Titel beim Start bei 0:00 stehen, lädt die Box ihn von selbst neu.', d.stall_retry))
  wireSlider(main, 'resume', (v) => String(v), (v) => save({ resume_count: v }))
  wireSlider(main, 'listHold', tenths, (v) => save({ list_hold: v }))
  wireSlider(main, 'setHold', tenths, (v) => save({ settings_hold: v }))
  for (const [id, key] of [['ep-resume', 'episode_resume'], ['ep-new', 'episode_new'], ['ep-progress', 'episode_progress'], ['stall', 'stall_retry']]) $(`#${id}`, main).onchange = (e) => save({ [key]: e.target.checked })
  $('#ep-days', main).onchange = (e) => save({ episode_days: Number(e.target.value) })
  mehr.onSeg(main, 'ep-new-days', (v) => save({ episode_new_days: Number(v) }))
  const pct = (v) => `${v} %`
  wireSlider(main, 'bright', pct, (v) => save({ brightness: v }))
  wireSlider(main, 'nightBright', pct, (v) => save({ night_brightness: v }))
  $('#night-on').onchange = (e) => save({ night_dim: e.target.checked })
  $('#night-from').onchange = (e) => save({ night_from: Number(e.target.value) })
  $('#night-to').onchange = (e) => save({ night_to: Number(e.target.value) })
  // „Startet mit“: nur sichtbare Rubriken; bei einer einzigen gibt es nichts zu wählen
  const drawStart = () => {
    const shown = CATS.filter(([id]) => !d.hidden.includes(id))
    const now = shown.some(([id]) => id === d.start_category) ? d.start_category : shown[0][0]
    $('#start-cat-box').innerHTML = shown.length < 2 ? '' : `<div class="field"><label for="start-cat">Startet mit</label><select class="input" id="start-cat">${shown.map(([id, name]) => `<option value="${id}" ${id === now ? 'selected' : ''}>${name}</option>`).join('')}</select><small class="help">Diese Rubrik ist offen, wenn das Display startet.</small></div>`
    const el = $('#start-cat')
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
  $('#reboot').onclick = () => confirmSheet('Neu starten', 'Die Box jetzt neu starten?', 'Neu starten', () => api('/api/control', { method: 'POST', body: { action: 'reboot' } }), false)
  $('#off').onclick = () => confirmSheet('Ausschalten', 'Die Box jetzt ausschalten? Einschalten geht dann nur an der Box.', 'Ausschalten', () => api('/api/control', { method: 'POST', body: { action: 'poweroff' } }))
}

async function pageBt(main) {
  const r = await api('/api/bt')
  if (!r.ok) throw new Error(errText(r))
  btAuto = (await loadSettings()).bt_auto
  drawBt(main, r.body, [])
}
let btAuto = false
function drawBt(main, bt, found, scanning = false) {
  main.innerHTML = `${card('', `<div class="row"><span class="lbl"><b>Bluetooth</b><small>Für Kopfhörer und Lautsprecher</small></span>
      <label class="switch"><input type="checkbox" id="bt-on" ${bt.powered ? 'checked' : ''} aria-label="Bluetooth"><span></span></label></div>
      ${bt.powered ? mehr.sw('bt-auto', 'Automatisch verbinden', 'Ist kein Gerät verbunden, versucht die Box es alle 30 Sekunden mit den gekoppelten.', btAuto) : ''}`)}
    ${bt.powered ? card('Gekoppelte Geräte', bt.paired.length ? `<div class="rows">${bt.paired.map((d) => `<div class="entry"><span class="avatar">${icon('phones', 18)}</span>
        <span class="lbl"><b>${esc(d.name)}</b><small>${d.connected ? 'verbunden' : 'nicht verbunden'}</small></span>
        <button class="btn" data-bt="${d.connected ? 'disconnect' : 'connect'}" data-mac="${esc(d.mac)}">${d.connected ? 'Trennen' : 'Verbinden'}</button>
        <button class="icon-btn" data-bt="remove" data-mac="${esc(d.mac)}" aria-label="Entfernen">${icon('close', 18)}</button></div>`).join('')}</div>` : '<p class="help">Noch keine Geräte gekoppelt.</p>') : ''}
    ${bt.powered ? card('Neue Kopfhörer finden', `<p class="help">Kopfhörer in den Kopplungsmodus bringen (meist lange auf den Ein-Knopf drücken), dann „Suchen“.</p>
        <div class="btns"><button class="btn primary" id="bt-scan" ${scanning ? 'disabled' : ''}>${icon('search', 18)}${scanning ? 'Suche …' : 'Suchen'}</button></div>
        ${found.length ? `<div class="rows">${found.map((d) => `<div class="entry"><span class="avatar">${icon('bt', 18)}</span><span class="lbl"><b>${esc(d.name)}</b><small>${esc(d.mac)}</small></span>
          <button class="btn primary" data-bt="pair" data-mac="${esc(d.mac)}">Koppeln</button></div>`).join('')}</div>` : ''}`) : ''}`
  $('#bt-auto', main)?.addEventListener('change', async (e) => {
    const saved = await saveSettings({ bt_auto: e.target.checked })
    if (saved) btAuto = saved.bt_auto
  })
  $('#bt-on').onchange = async (e) => {
    const r = await api('/api/bt', { method: 'POST', body: { action: e.target.checked ? 'on' : 'off' } })
    if (r.ok) drawBt(main, r.body, [])
    else toast(errText(r), 'info')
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
  if (!r.ok) throw new Error(errText(r))
  const w = r.body
  main.innerHTML = `${card('', kv([['Verbunden mit', w.ssid || 'keinem WLAN'], ['Adresse der Box', w.ip], ['Router', w.gateway], ['Name der Box', w.host]]))}
    ${note('Wechselst du hier das WLAN, verliert dieses Handy die Verbindung zur Box, wenn es nicht im selben Netz ist.')}
    ${card('Netze', `<div class="rows">${w.networks.map((n, i) => `<div class="entry"><span class="avatar">${icon('wifi', 18)}</span>
        <span class="lbl"><b>${esc(n.ssid)}${n.secured ? ' 🔒' : ''}</b><small>${esc([n.current ? 'verbunden' : n.saved ? 'gespeichert' : '', n.signal != null ? `Signal ${n.signal} %` : 'nicht in Reichweite'].filter(Boolean).join(' · '))}</small></span>
        ${n.current ? '' : `<button class="btn" data-net="${i}">Verbinden</button>`}${n.saved ? `<button class="icon-btn" data-forget="${i}" aria-label="Vergessen">${icon('close', 18)}</button>` : ''}</div>`).join('')}</div>
      <div class="btns"><button class="btn" id="w-reload">${icon('search', 18)}Neu suchen</button></div>`)}
    ${
      w.onboard && (w.stick || w.onboardOff)
        ? card(
            'Empfänger',
            `<div class="row"><span class="lbl"><b>Eingebautes WLAN</b><small>Steckt ein WLAN-Stick, reicht der. Aus: Die Box nutzt nur den Stick (wie in der MuPiBox). Ohne Stick bleibt das eingebaute WLAN immer an.</small></span>
            <label class="switch"><input type="checkbox" id="w-onboard" ${w.onboardOff ? '' : 'checked'} aria-label="Eingebautes WLAN"><span></span></label></div>`,
          )
        : ''
    }`
  $('#w-reload').onclick = () => pageWifi(main)
  $('#w-onboard')?.addEventListener('change', async (e) => {
    const r = await api('/api/wifi/onboard', { method: 'POST', body: { off: !e.target.checked } })
    if (!r.ok) toast(errText(r), 'info')
    else toast(e.target.checked ? 'Eingebautes WLAN ist an' : 'Eingebautes WLAN ist aus')
    pageWifi(main)
  })
  for (const b of $$('[data-net]', main)) {
    const n = w.networks[Number(b.dataset.net)]
    b.onclick = () => {
      if (n.saved || !n.secured) return wifiConnect(main, { ssid: n.ssid, password: '', secured: false, saved: n.saved })
      openSheet(`<h2>${esc(n.ssid)}</h2><div class="field"><label for="w-pw">WLAN-Passwort</label><input class="input" id="w-pw" type="text" autocomplete="off" spellcheck="false" maxlength="64"></div>
        <div class="btns"><button class="btn primary" id="w-go">Verbinden</button></div>`, (s, close) => {
        $('#w-go', s).onclick = () => {
          close()
          wifiConnect(main, { ssid: n.ssid, password: $('#w-pw', s).value, secured: true, saved: null })
        }
      })
    }
  }
  for (const b of $$('[data-forget]', main)) {
    const n = w.networks[Number(b.dataset.forget)]
    b.onclick = () =>
      confirmSheet('Vergessen', `„${n.ssid}“ vergessen?`, 'Vergessen', async () => {
        const r = await api('/api/wifi/forget', { method: 'POST', body: { name: n.saved } })
        if (!r.ok) toast(errText(r), 'info')
        pageWifi(main)
      })
  }
}
async function wifiConnect(main, body) {
  toast(`Verbinde mit „${body.ssid}“ …`, 'info')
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
  main.innerHTML = `${card('Name der Box', `<p class="help">So heißt die Box überall: in der Spotify-App, am Display (Update, Neustart, Ausschalten), hier auf der Eltern-Seite und in Home Assistant. Zum Übernehmen startet die Box kurz neu.</p>
      <div class="field"><label for="box-name">Name</label><input class="input" id="box-name" maxlength="30" value="${esc(i.name)}" autocomplete="off"></div>
      <div class="btns"><button class="btn primary" id="name-save">Speichern</button></div>`)}
    ${card('', kv([['Version', versionText(`${i.version} (${i.build})`, i.date)], ['Adresse', i.ip], ['WLAN', i.ssid], ['Name im Netz', `${i.host}.local`], ['Angemeldete Geräte', String(i.sessions)]]))}
    ${storageCard(i.storage)}
    ${card('', `<div class="navlist">${navRow('rechtliches')}</div>`, 'nav-card')}`
  for (const el of $$('[data-w]', main)) el.style.setProperty('--w', `${el.dataset.w}%`)
  for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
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

// Betriebssystem (Pakete von Raspberry Pi OS), Karte unter „Updates“
async function systemUpdateCard(box) {
  const r = await api('/api/system-update')
  if (!box.isConnected) return
  if (!r.ok) {
    box.innerHTML = ''
    return
  }
  const s = r.body
  const busy = s.zustand === 'laeuft'
  const text = {
    laeuft: note('Wird gerade aktualisiert. Bitte die Box nicht vom Strom trennen. Du kannst die Seite verlassen.'),
    fertig: note('Das Betriebssystem ist aktualisiert. Starte die Box jetzt einmal neu.'),
    fehler: note('Das hat nicht geklappt. Woran es lag, steht in der Ausgabe. Du kannst es einfach noch einmal versuchen.', true),
    fehlt: note('Dafür braucht die Box erst die neueste ZePoBox-Version.'),
  }
  box.innerHTML = card('Betriebssystem', `<p class="help">Aktualisiert die Pakete des Systems (apt). Dauert auf älteren Raspberry Pis bis zu 30 Minuten; die Box läuft dabei weiter. Danach neu starten.</p>
    ${text[s.zustand] || ''}
    ${s.ausgabe.length ? `<pre class="log-box" id="sys-log">${esc(s.ausgabe.join('\n'))}</pre>` : ''}
    <div class="btns">${s.zustand === 'fertig' ? `<button class="btn primary" id="sys-reboot">${icon('sync', 18)}Box neu starten</button>` : ''}<button class="btn" id="sys-go" ${busy || s.zustand === 'fehlt' ? 'disabled' : ''}>${icon('download', 18)}${busy ? 'Läuft …' : 'Betriebssystem aktualisieren'}</button></div>`)
  const log = $('#sys-log', box)
  if (log) log.scrollTop = log.scrollHeight
  $('#sys-reboot', box)?.addEventListener('click', () => confirmSheet('Neu starten', 'Die Box jetzt neu starten?', 'Neu starten', () => api('/api/control', { method: 'POST', body: { action: 'reboot' } }), false))
  $('#sys-go', box).onclick = () =>
    confirmSheet('Betriebssystem aktualisieren', 'Das dauert einige Minuten. Bitte die Box solange nicht vom Strom trennen.', 'Aktualisieren', async () => {
      const r = await api('/api/system-update', { method: 'POST' })
      if (!r.ok) return toast(errText(r), 'info')
      systemUpdateCard(box)
    }, false)
  if (busy) setTimeout(() => box.isConnected && systemUpdateCard(box), 3000)
}

async function pageUpdates(main) {
  main.innerHTML = '<div id="upd-box"></div><div id="sys-box"></div>'
  systemUpdateCard($('#sys-box', main))
  await zepoboxUpdateCard($('#upd-box', main))
}
async function zepoboxUpdateCard(main) {
  main.innerHTML = card('', '<p class="help">Frage GitHub nach einer neuen Version …</p>')
  const r = await api('/api/update')
  if (!r.ok) throw new Error(errText(r))
  const u = r.body
  main.innerHTML = card('ZePoBox', `${kv([['Installiert', versionText(u.installed, u.installed_date)], ['Neueste', u.latest ? versionText(u.latest, u.published) : '–']])}
    ${!u.reachable ? note('GitHub ist gerade nicht erreichbar. Ist die Box online?', true) : !u.latest ? note('Es gibt noch keine veröffentlichte Version.') : u.broken ? note('Diese Version lief auf deiner Box nicht. Sie ist von selbst zur vorigen zurückgekehrt. Am besten auf die nächste Version warten.', true) : u.available ? note('Eine neue Version ist da.') : note('Die Box ist auf dem neuesten Stand.')}
    <div class="btns">${u.available ? `<button class="btn primary" id="upd">${icon('download', 18)}Jetzt aktualisieren</button>` : ''}<button class="btn" id="chk">Nochmal prüfen</button></div>`)
  $('#chk').onclick = () => zepoboxUpdateCard(main)
  $('#upd')?.addEventListener('click', () =>
    confirmSheet('Aktualisieren', 'Die Box lädt die neue Version und startet das Programm neu. Was gerade läuft, hört kurz auf.', 'Aktualisieren', async () => {
      const r = await api('/api/update', { method: 'POST' })
      if (!r.ok) return toast(errText(r), 'info')
      main.innerHTML = card('', '<div class="loading"><p>Update läuft. Die Seite lädt sich gleich von selbst neu …</p></div>')
      let tries = 0
      every(5000, async () => {
        tries++
        const s = await api('/api/session')
        if (s.ok && tries > 2) location.reload()
      })
    }, false),
  )
}

async function pageBackup(main) {
  main.innerHTML = `${card('Sichern', `<p class="help">Eine Datei mit allen Einträgen, den Einstellungen und wo jedes Hörspiel weiterläuft. Ohne Passwort und ohne Spotify-Schlüssel.</p>
      <div class="btns"><a class="btn primary" href="/api/backup" download>${icon('download', 18)}Backup herunterladen</a></div>`)}
    ${card('Zurückholen', `<p class="help">Ersetzt Einträge und Einstellungen der Box durch die aus dem Backup.</p>
      <div class="field"><input class="input" type="file" id="file" accept="application/json,.json"></div>
      <div class="btns"><button class="btn danger" id="restore">Backup einspielen</button></div>`)}
    ${card('Zurücksetzen', `<p class="help">Spotify, WLAN, Name, Passwort und Spielzeit bleiben, wie sie sind. Am besten vorher ein Backup herunterladen.</p>
      <div class="btns"><button class="btn danger" data-reset="settings">Einstellungen zurücksetzen</button><button class="btn danger" data-reset="library">Bibliothek leeren</button></div>`)}`
  const RESET = {
    settings: ['Einstellungen zurücksetzen', 'Aussehen, Display, Suche, Lautstärke, Sprachausgabe und Ausschaltzeiten auf den Stand ab Werk?', 'Zurücksetzen', 'Einstellungen zurückgesetzt'],
    library: ['Bibliothek leeren', 'Alle Einträge von der Box nehmen? Das lässt sich nur mit einem Backup zurückholen. Einträge aus Smart-Sync und Künstler-Abos kommen erst über Spotify › „Zurückholen“ wieder.', 'Alles löschen', 'Bibliothek geleert'],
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
    if (f.size > 30 * 1024 * 1024) return toast('Die Datei ist zu groß.', 'info')
    let data
    try {
      data = JSON.parse(await f.text())
    } catch {
      return toast('Das ist keine Backup-Datei.', 'info')
    }
    confirmSheet('Backup einspielen', 'Einträge und Einstellungen der Box werden ersetzt.', 'Einspielen', async () => {
      const r = await api('/api/restore', { method: 'POST', body: data })
      toast(r.ok ? 'Backup eingespielt' : errText(r), r.ok ? 'ok' : 'info')
    })
  }
}

/* ---------- Zustand & Fehlerberichte (Diagnose) ---------- */

const DIAG_KURZ = 'Wenn etwas hakt (z. B. Spotify hört auf), merkt sich die Box, was davor passiert ist – nur als Fehler-Nummern und Messwerte, ohne Namen, ohne Hörinhalte, ohne Uhrzeit. Einmal am Tag kann sie das verschlüsselt an die Entwickler der ZePoBox senden, damit die Box besser wird.'
const DIAG_DETAIL = `
  <h2>Was wird gesendet?</h2>
  <p class="help">Einmal am Tag die Diagnose-Datei des Vortags, verschlüsselt. Lesen kann sie nur, wer den privaten Schlüssel der Entwickler hat.</p>
  <p class="help"><b>Enthalten:</b> Fehler-Nummern (z. B. „Spotify-Player abgestürzt“), die Abläufe davor in Millisekunden seit dem Start, gerundete Messwerte (Temperatur in 5-°C-Stufen, freier Speicher, WLAN-Signal gut/mittel/schwach, Stromversorgung), Bildmodus des Displays, Bauart des WLAN-Empfängers, welcher Dienst nicht antwortete (nie, wonach gesucht wurde), die Art des Gespielten (z. B. „Spotify-Album“, „Podcast“), Programmversion und Gerätetyp.</p>
  <p class="help"><b>Nie enthalten:</b> Titel, Sender, Podcasts, Kacheln, Suchbegriffe, Namen (auch nicht der Box), WLAN-Name, Adressen, Uhrzeiten, Datum, Spielzeit-Regeln, Lautstärke, Protokolle. Es gibt keine Kennung der Box und keine Seriennummer.</p>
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
    <p class="help tight"><b>Wo hakt es?</b></p>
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
    ${card('Zustand der Box', ampel || '<p class="help">Noch keine Messung. Gleich nochmal ansehen.</p>')}
    ${card('Was zuletzt gehakt hat', `${befunde}<small class="help">Die Box merkt sich 7 Tage. Bei Problemen hilft die Diagnose-Datei bei der Fehlersuche – sie enthält nichts Persönliches.</small>`)}
    ${card('Anonyme Fehlerberichte', `<p class="help">${DIAG_KURZ}</p>
      ${d.gefragt ? `${toggleRow('senden', 'Fehlerberichte senden', d.senden)}${status}` : `<div class="btns"><button class="btn primary" data-diag="1">Ja, senden</button><button class="btn" data-diag="0">Nein</button></div>`}
      <div class="btns"><button class="btn" id="diag-info">${icon('info', 18)}Was wird gesendet?</button>
      <a class="btn" href="/api/diagnose/datei" download>${icon('download', 18)}Diagnose-Datei herunterladen</a></div>`)}`
  const setzen = async (on) => {
    const res = await saveSettings({ diagnose_senden: on, diagnose_gefragt: true })
    if (res && app.snap) app.snap.diagnose_gefragt = true
    pageDiagnose(main)
  }
  $('[data-toggle="senden"]', main)?.addEventListener('change', (e) => setzen(e.target.checked))
  for (const b of $$('[data-diag]', main)) b.onclick = () => setzen(b.dataset.diag === '1')
  $('#diag-melden', main)?.addEventListener('click', openProblemSheet)
  $('#diag-info').onclick = () => openSheet(`${DIAG_DETAIL}<div class="btns"><button class="btn primary" id="diag-ok">Verstanden</button></div>`, (sheet, close) => ($('#diag-ok', sheet).onclick = close))
}


boot()
