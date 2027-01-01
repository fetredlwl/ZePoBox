// Bibliothek der Eltern-App: Liste nach Künstlern, „Was möchtest du hinzufügen?“, Suche bei Spotify mit „Meine
// Playlists“, Podcasts, Radiosender, Link, „Abos & Alben“. Aufbau, Ablauf und Texte wie im Fork.
// app.js gibt seine Bausteine hinein.
import { icon } from './icons.js'

const CATS = [
  ['audiobook', 'Hörspiele', 'Hörspiele'],
  ['music', 'Musik', 'Musik'],
  ['other', 'Radio & Podcasts', 'Radio & Podcasts'],
]
const catShort = (c) => CATS.find(([id]) => id === c)?.[2] ?? ''
const SOURCES = [
  ['all', 'alle'],
  ['spotify', 'Spotify'],
  ['sync', 'automatisch geholt'],
  ['podcast', 'Podcasts'],
  ['radio', 'Radio'],
]
const COLORS = ['#F2B45A', '#7FC7F0', '#9ED8A6', '#F4A3B4', '#C9B6F2', '#8FD6C8', '#F6C58A', '#A8C6F5']
const POOL_HELP = '„Nur in der Suche“: nicht auf der Startseite. Das Kind findet es mit der Suche am Display, kann es abspielen und selbst in eine Rubrik holen.'
const POOL_IN = 'In der Suche am Display. „Aus der Suche nehmen“: das Kind findet es nicht mehr – was es schon auf die Startseite geholt hat, bleibt dort.'

export function bibliothekPages({ route, artOf, artText, inFolder, spInfo, $, $$, esc, api, errText, toast, card, note, nochNichtAlle, openSheet, confirmSheet, go, every, app, currentId, loadMedia, newId, coverSrc, spotifyText, catSeg, itemForm, readForm, wireSeg, openItemSheet, spotifySearchSetup, hasEpisodes }) {
  const norm = (t) => String(t || '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '')
  const byName = (a, b) => a.localeCompare(b, 'de', { numeric: true })
  const initials = (name) => {
    const w = String(name).trim().split(/\s+/).filter(Boolean)
    return ((w[0]?.[0] ?? '?') + (w.length > 1 ? w[w.length - 1][0] : '')).toUpperCase()
  }
  const color = (name) => COLORS[[...String(name)].reduce((h, ch) => (h * 31 + ch.codePointAt(0)) >>> 0, 7) % COLORS.length]
  const img = (src) => (src ? `<img src="${esc(src)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : '')
  // (ein Bild, das nicht lädt, verschwindet: darunter liegt das Zeichen)
  const wireImages = (el) => $$('img', el).forEach((i) => i.addEventListener('error', () => i.remove(), { once: true }))
  const spotifyKey = (item) => /^spotify:([a-z]+):([\w.%-]+)$/.exec(item?.source?.uri || '')

  // Was es schon gibt: Bibliothek, Abos, Freigaben. Schlüssel: „album:…“, „artist:…“, „podcast:…“
  // (wie `ident` auf der Box: ein Feed ist mit http und https derselbe)
  const keyOf = (source) => (source.kind === 'spotify' ? source.uri.replace(/^spotify:/, '') : source.kind === 'ard' ? `ard:${source.show}` : `${source.kind}:${(source.feed || source.stream || '').replace(/^https?:\/\//, '').replace(/\/+$/, '')}`)
  const know = { items: new Set(), abos: new Map(), pool: new Map(), poolOn: false, spotify: null }
  async function loadKnown() {
    const [, sp, su] = await Promise.all([loadMedia(), api('/api/spotify'), api('/api/suche')])
    know.items = new Set(app.media.items.map((i) => keyOf(i.source)))
    know.spotify = sp.ok ? sp.body : null
    know.abos = new Map((know.spotify?.sync?.abos ?? []).map((a) => [a.id, a]))
    know.poolOn = su.ok && su.body.settings.pool
    know.pool = new Map((know.poolOn ? su.body.pool : []).map((p) => [p.ident, p.id]))
    know.wishes = su.ok ? su.body.wishes.filter((w) => w.stand === 'open').length : 0
    know.kid = su.ok ? su.body.kid.length : 0
    know.released = su.ok ? su.body.pool.length : 0
  }

  // Etwas in der Bibliothek ändern. Hat der Abgleich sie inzwischen geändert: neu lesen und noch einmal
  async function change(edit) {
    for (let i = 0; i < 3; i++) {
      if ((await loadMedia().catch(() => null)) === null) break
      const items = edit(app.media.items)
      const r = await api('/api/media', { method: 'PUT', body: { items, version: app.media.version } })
      if (r.ok) {
        app.media.items = items
        app.media.version = r.body?.version
        return true
      }
      if (r.status !== 409) {
        toast(errText(r), 'info')
        return false
      }
    }
    toast('Das hat nicht geklappt. Bitte gleich noch einmal versuchen.', 'info')
    return false
  }
  async function addItem(item) {
    const key = keyOf(item.source)
    if (!(await change((items) => (items.some((i) => keyOf(i.source) === key) ? items : [...items, { id: newId(), artist: '', cover: '', ...item }])))) return false
    know.items.add(key)
    return true
  }
  async function saveAbo(abo, action = 'abo') {
    const r = await api('/api/spotify/sync/action', { method: 'POST', body: { action, abo } })
    if (!r.ok) toast(errText(r), 'info')
    else if (action === 'abo') know.abos.set(abo.id, abo)
    else know.abos.delete(abo.id)
    return r.ok && (r.body || {})
  }

  /* ---------- „Nur in der Suche“ (Freigaben) ---------- */

  const poolButton = (key) => (know.poolOn ? `<button class="btn" data-pool>${icon(know.pool.has(key) ? 'close' : 'search', 18)}${know.pool.has(key) ? 'Aus der Suche nehmen' : 'Nur in der Suche'}</button>` : '')
  const poolHelp = (key) => (know.poolOn ? `<p class="help tight">${esc(know.pool.has(key) ? POOL_IN : POOL_HELP)}</p>` : '')
  // hinein oder heraus; wahr: hat geklappt
  async function togglePool(h) {
    const key = keyOf(h.source)
    const id = know.pool.get(key)
    const r = await api('/api/suche/vorrat', { method: 'POST', body: id ? { action: 'remove', id } : { action: 'add', title: h.title, artist: h.artist || '', cover: h.cover || '', source: h.source } })
    if (!r.ok) {
      toast(errText(r), 'info')
      if (r.status < 500) return false
      // (es gilt vielleicht, ließ sich aber nicht speichern: nachsehen, wie es jetzt ist)
      await loadKnown().catch(() => {})
      return know.pool.has(key) === !id
    }
    await loadKnown().catch(() => {})
    toast(id ? `Aus der Suche genommen: ${h.title}` : key.startsWith('artist:') ? `In der Suche: ${h.title} – die Alben lädt die Box im Hintergrund nach` : `In der Suche: ${h.title}`)
    return true
  }

  /* ---------- Hinzufügen: das Blatt zu einem Treffer ---------- */

  const catSelect = (id, value) => `<select class="input" id="${id}">${CATS.map(([c, name]) => `<option value="${c}" ${c === value ? 'selected' : ''}>${esc(name)}</option>`).join('')}</select>`

  /* ---------- Folge vor dem Hinzufügen anhören (nur am Handy, die Box bleibt still) ---------- */

  const canProbe = (source) => source.kind === 'podcast' || source.kind === 'ard'
  const PROBE = `<div class="field probe" data-probe><button type="button" class="btn" data-probe-open>${icon('phones', 18)}Folgen ansehen und reinhören</button></div>`
  function wireProbe(root, source) {
    const box = $('[data-probe]', root)
    if (!box) return
    $('[data-probe-open]', box).onclick = async () => {
      box.innerHTML = '<p class="help tight">Lade die Folgen …</p>'
      const r = await api('/api/episodes/probe', { method: 'POST', body: { source } })
      if (!box.isConnected) return
      if (!r.ok) return (box.innerHTML = note(esc(errText(r)), true))
      const list = r.body.episodes
      if (!list.length) return (box.innerHTML = '<p class="help tight">Keine Folgen gefunden.</p>')
      let shown = 5
      let on = -1
      box.innerHTML = `<label>Reinhören <small>(am Handy, nicht auf der Box)</small></label><audio controls preload="none" hidden></audio><div class="rows"></div>
        <p class="help tight">${list.length === r.body.total ? `${list.length} ${list.length === 1 ? 'Folge' : 'Folgen'}` : `Die neuesten ${list.length} von ${r.body.total} Folgen`}</p>`
      const audio = $('audio', box)
      const rows = $('.rows', box)
      const draw = () => {
        rows.innerHTML =
          list
            .slice(0, shown)
            .map((e, i) => {
              const sub = [e.date, e.duration ? `${Math.max(1, Math.round(e.duration / 60))} min` : ''].filter(Boolean).join(' · ')
              const playing = i === on && !audio.paused
              return `<button type="button" class="entry lib-row" data-ep="${i}" aria-pressed="${playing}" ${e.url ? '' : 'disabled'}><span class="lib-thumb">${icon(playing ? 'pause' : 'play', 18)}</span><span class="lbl"><b>${esc(e.title)}</b><small>${esc(sub)}</small></span></button>`
            })
            .join('') + (shown < list.length ? '<div class="btns"><button type="button" class="btn sm" data-more>Weitere Folgen</button></div>' : '')
        for (const b of $$('[data-ep]', rows))
          b.onclick = () => {
            const i = Number(b.dataset.ep)
            if (i === on && !audio.paused) return audio.pause()
            if (i !== on) {
              on = i
              audio.src = list[i].url
              audio.hidden = false
            }
            // (wer schnell weitertippt, bricht das Laden ab: das ist kein Fehler)
            audio.play().catch((e) => e.name === 'NotAllowedError' && toast('Bitte noch einmal tippen.', 'info'))
          }
        const more = $('[data-more]', rows)
        if (more) more.onclick = () => ((shown += 10), draw())
      }
      for (const what of ['play', 'pause', 'ended']) audio.addEventListener(what, draw)
      audio.addEventListener('error', () => {
        on = -1
        audio.hidden = true
        draw()
        toast('Diese Folge lässt sich hier nicht abspielen.', 'info')
      })
      draw()
    }
  }

  // h: { title, sub, artist, cover, source }; have: Text, wenn es schon da ist; abo: nur die Rubrik ist zu wählen;
  // pool: auch „Nur in der Suche“ anbieten. Sonst dasselbe Formular wie beim Bearbeiten.
  // onAdd(der fertige Eintrag) → wahr, wenn fertig
  function addSheet(h, { have = '', cat, text = '', ok = 'Hinzufügen', abo = false, pool = true, done = null }, onAdd) {
    const key = keyOf(h.source)
    const item = { id: newId(), title: h.title, artist: h.artist || '', category: cat, cover: h.cover || '', source: h.source, options: {} }
    openSheet(
      `<div class="ard-head">${have || abo ? img(h.cover) : ''}<span class="lbl"><h2>${esc(h.title)}</h2><small>${esc(h.sub)}</small></span></div>
      ${text ? `<p class="help tight">${esc(text)}</p>` : ''}
      ${
        have
          ? `<p class="help tight">${esc(have)}</p><div class="btns"><button class="btn" data-close>Schließen</button></div>`
          : `${canProbe(h.source) ? PROBE : ''}${abo ? catSeg(cat) : itemForm(item)}${pool ? poolHelp(key) : ''}
        <div class="sheet-foot"><button class="btn" data-close>Abbrechen</button>${pool ? poolButton(key) : ''}<button class="btn primary" data-add>${icon('plus', 18)}${esc(ok)}</button></div>`
      }`,
      (s, close) => {
        wireImages(s)
        $('[data-close]', s).onclick = close
        if (have) return
        wireProbe(s, h.source)
        wireSeg(s)
        const read = () => (abo ? { ...item, category: $('#f-cat [aria-pressed="true"]', s).dataset.v } : readForm(s, item))
        const run = (b, what) => async () => {
          const full = read()
          if (!full.title) {
            $('#f-title', s).focus()
            return toast('Bitte einen Namen eingeben.', 'info')
          }
          b.disabled = true
          const fine = await what(full)
          b.disabled = false
          if (!fine) return
          close()
          done?.()
        }
        const p = $('[data-pool]', s)
        if (p) p.onclick = run(p, togglePool)
        const add = $('[data-add]', s)
        add.onclick = run(add, onAdd)
      },
    )
  }
  const addFound = async (full) => {
    if (!(await addItem(full))) return false
    search.cat = full.category
    toast(`Hinzugefügt: ${full.title}`)
    return true
  }

  /* ---------- „Was möchtest du hinzufügen?“ ---------- */

  const WAYS = [
    ['spotifysuche', 'search', 'Auf Spotify suchen', 'Hörspiele, Alben und Künstler finden'],
    ['podsuche', 'globe', 'Podcasts suchen', 'Kinderpodcasts und ARD Sounds'],
    ['radiosuche', 'vol', 'Radiosender suchen', 'Kinderradio und Sender aus vielen Ländern'],
    ['link', 'link', 'Link einfügen', 'Spotify-Link, Radiosender oder Podcast'],
    ['inhalte', 'bulb', 'Ideen und Anleitung', 'Auch: von einer MuPiBox übernehmen'],
  ]
  const wayRow = ([id, ic, title, sub]) => `<button class="navrow" data-go="${id}"><span class="tile">${icon(ic, 18)}</span><span class="lbl"><b>${esc(title)}</b><small>${esc(sub)}</small></span><span class="chev">${icon('chevron', 18)}</span></button>`
  function openWays(title, ways) {
    openSheet(`<h2>${title}</h2><div class="navlist">${ways.map(wayRow).join('')}</div>`, (s, close) => {
      for (const el of $$('[data-go]', s))
        el.onclick = () => {
          close()
          go(el.dataset.go)
        }
    })
  }
  const openAdd = () => openWays('Was möchtest du hinzufügen?', WAYS)

  /* ---------- Auf Spotify suchen ---------- */

  const TYPES = { Alle: '', Künstler: 'artist', Alben: 'album', Titel: 'track', Playlists: 'playlist' }
  // (bleibt, solange die Seite offen ist: wer kurz in die Bibliothek schaut, findet seine Suche wieder)
  const search = { q: '', type: 'Alle', cat: 'audiobook', result: null, artist: null, mine: null, mineAll: false }
  const view = { q: '', kind: 'Alle', sort: 'new' }

  const album = (a) => ({
    kind: 'album',
    id: a.id,
    title: a.name,
    row: a.name,
    sub: [a.artists, (a.release || '').slice(0, 4), a.tracks === 1 ? 'Song' : a.tracks ? `Album, ${a.tracks} Titel` : 'Album'].filter(Boolean).join(' · '),
    artist: a.artist || a.artists || '',
    cover: a.cover,
    date: a.release || '',
    single: !!a.single,
    artistIds: a.artistIds || [],
    source: { kind: 'spotify', uri: `spotify:album:${a.id}` },
  })
  // Eine Zeile: öffnet, was sie ist; mit Haken, was schon da ist
  function row(r, i, list) {
    const key = `${r.kind}:${r.id}`
    const there = know.items.has(key) || know.abos.has(r.id) ? 'In der Bibliothek' : (r.artistIds ?? []).some((id) => know.abos.has(id)) ? 'Künstler abonniert' : ''
    const pooled = !there && know.pool.has(key)
    const mark = there || (pooled ? 'Nur in der Suche' : '')
    return `<button class="entry lib-row" data-list="${list}" data-i="${i}"><span class="lib-thumb">${icon(r.kind === 'artist' ? 'folder' : 'music', 18)}${img(r.cover)}</span>
      <span class="lbl"><b>${esc(r.row ?? r.title)}</b><small>${esc(r.sub)}${mark ? `${r.sub ? ' · ' : ''}<span class="in-lib">${mark}</span>` : ''}</small></span>${mark ? `<span class="in-lib" aria-hidden="true">${icon(there ? 'check' : 'search', 18)}</span>` : ''}<span class="chev">${icon('chevron', 18)}</span></button>`
  }
  const openHit = (r) => (r.kind === 'artist' ? openArtist(r) : r.kind === 'playlist' ? openPlaylist(r) : openAlbum(r))
  function wireRows(box, lists) {
    wireImages(box)
    for (const b of $$('[data-list]', box)) b.onclick = () => openHit(lists[b.dataset.list][Number(b.dataset.i)])
  }

  async function pageSpotifySearch(main) {
    await loadKnown()
    const sp = know.spotify
    if (!sp?.search) {
      main.innerHTML = card(
        'Suche einrichten',
        `<p class="help">Zum Suchen braucht die Box einmal eine eigene „App“ bei Spotify (kostet nichts, etwa drei Minuten). Ohne sie geht es auch: mit einem Link aus der Spotify-App.</p><div id="s-setup"></div><div class="btns"><button class="btn" id="s-link">${icon('link', 18)}Stattdessen Link einfügen</button></div>`,
      )
      spotifySearchSetup($('#s-setup', main), sp?.redirect || '', () => pageSpotifySearch(main))
      $('#s-link', main).onclick = () => go('link')
      return
    }
    main.innerHTML = `${sp.state === 'ready' ? '' : note('Abspielen kann die Box das erst, wenn der Spotify-Player eingerichtet ist (Einstellungen › Spotify).', true)}
      <section class="card wide">
        <p class="help tight">Findet Hörspiele, Alben, Künstler und Playlists auf Spotify. Antippen zeigt ein Album zum Hinzufügen oder die Alben eines Künstlers – die Rubrik wählst du beim Hinzufügen.</p>
        <div class="search">${icon('search')}<input class="input" id="s-q" type="search" placeholder="Künstler, Album oder Titel …" aria-label="Suchen" autocomplete="off" maxlength="100" value="${esc(search.q)}" enterkeyhint="search"></div>
        <div class="seg" id="s-type">${Object.keys(TYPES).map((t) => `<button aria-pressed="${search.type === t}" data-v="${t}">${t}</button>`).join('')}</div>
        <div class="btns"><button class="btn primary" id="s-go">Suchen</button></div>
      </section>
      <div id="s-results" class="wide-stack"></div>
      <section class="card wide"><h2>Meine Playlists</h2>
        <p class="help">Deine eigenen Playlists und die, denen du bei Spotify folgst – auch private, die die Suche nicht findet.</p><div class="rows" id="s-mine"></div></section>`
    const q = $('#s-q', main)
    q.oninput = () => (search.q = q.value)
    q.onkeydown = (e) => {
      if (e.key !== 'Enter') return
      q.blur()
      doSearch()
    }
    $('#s-go', main).onclick = doSearch
    for (const b of $$('#s-type button', main))
      b.onclick = () => {
        search.type = b.dataset.v
        for (const x of $$('#s-type button', main)) x.setAttribute('aria-pressed', String(x === b))
        if (search.q.trim().length >= 2) doSearch()
      }
    drawSearch()
    loadMine()
  }

  let searching = 0
  async function doSearch() {
    const q = search.q.trim()
    if (q.length < 2) return toast('Bitte mindestens 2 Zeichen eingeben', 'info')
    const box = $('#s-results')
    const mine = ++searching
    box.innerHTML = '<div class="loading small"><p>Suche …</p></div>'
    const type = search.type
    const [r] = await Promise.all([api('/api/media/search', { method: 'POST', body: { kind: 'spotify', q, only: TYPES[type] } }), loadKnown().catch(() => {})])
    if (mine !== searching || !box.isConnected) return
    if (!r.ok) return (box.innerHTML = note(esc(errText(r)), true))
    search.result = { ...r.body, type }
    search.artist = null
    drawSearch()
  }

  function drawSearch() {
    const box = $('#s-results')
    if (!box) return
    if (search.artist) return drawArtist(box)
    const d = search.result
    if (!d) return (box.innerHTML = '')
    const lists = {
      artists: d.artists.map((a) => ({ kind: 'artist', id: a.id, title: a.name, sub: 'Künstler', cover: a.cover, source: { kind: 'spotify', uri: `spotify:artist:${a.id}` } })),
      albums: d.albums.map(album),
      tracks: d.tracks.map((t) => ({ ...album(t.album), row: t.name, sub: `${t.artists} · ${t.album.tracks === 1 ? 'Song' : `kommt mit dem ganzen Album „${t.album.name}“`}` })),
      playlists: d.playlists.map((p) => playlist(p, ['Playlist', p.owner, p.tracks ? `${p.tracks} Titel` : ''])),
    }
    const part = (key, title, foot = '') => (lists[key].length ? `<section class="card"><h2>${title}</h2><div class="rows">${lists[key].map((r, i) => row(r, i, key)).join('')}</div>${foot}</section>` : '')
    box.innerHTML =
      part('artists', 'Künstler') + part('albums', 'Alben') + part('tracks', 'Titel', '<p class="help tight">Ein Titel kommt mit seinem ganzen Album auf die Box.</p>') + part('playlists', 'Playlists') || '<p class="help">Nichts gefunden.</p>'
    wireRows(box, lists)
  }
  // (nach dem Hinzufügen: der Haken sofort)
  const redraw = () => {
    drawSearch()
    drawMine()
  }

  // Ein Künstler: seine Alben zum Aussuchen, oder ganz abonnieren. Die erste Seite; mehr nur auf Wunsch, denn bei zu
  // vielen Anfragen sperrt Spotify die Box für Stunden
  async function openArtist(r) {
    view.q = ''
    const a = { ...r, albums: null, total: 0, complete: false, loading: false }
    search.artist = a
    drawSearch()
    $('#s-results')?.scrollIntoView({ block: 'start' })
    const res = await api('/api/spotify/artist', { method: 'POST', body: { id: a.id, from: 0 } })
    a.albums = res.ok ? res.body.albums.map((x) => album({ ...x, artist: a.title })) : []
    Object.assign(a, { total: res.body?.total ?? 0, complete: !res.ok || res.body.complete, failed: res.ok ? '' : errText(res) })
    if (search.artist === a) drawSearch()
  }
  async function moreAlbums() {
    const a = search.artist
    if (!a || a.complete || a.loading) return
    a.loading = true
    drawSearch()
    const res = await api('/api/spotify/artist', { method: 'POST', body: { id: a.id, from: a.albums.length } })
    a.loading = false
    if (!res.ok) toast(errText(res), 'info')
    else {
      const got = res.body.albums.map((x) => album({ ...x, artist: a.title }))
      const known = new Set(a.albums.map((x) => x.id))
      a.albums = res.body.complete && got.length >= a.total ? got : [...a.albums, ...got.filter((x) => !known.has(x.id))]
      a.complete = res.body.complete
      if (a.complete) a.total = a.albums.length
    }
    if (search.artist === a) drawSearch()
  }
  function drawArtist(box) {
    const a = search.artist
    const key = `artist:${a.id}`
    const abo = know.abos.has(a.id)
    const pool = abo && !know.pool.has(key) ? '' : poolButton(key)
    box.innerHTML = `<div class="btns"><button class="btn" id="s-back">${icon('back', 18)}Zurück zur Suche</button></div>
      <section class="card"><div class="ard-head">${img(a.cover)}<span class="lbl"><h2>${esc(a.title)}</h2><small>Künstler auf Spotify${abo ? ' · abonniert' : know.items.has(key) ? ' · als Kachel auf der Box' : ''}</small></span></div>
        <p class="help tight">Abonnieren holt alle Alben und Folgen auf die Box und später auch neue. Bei Musik sind Singles und EPs dabei. Einzelne Alben fügst du unten hinzu.</p>
        <div class="btns"><button class="btn primary" id="s-sub">${icon(abo ? 'check' : 'plus', 18)}${abo ? 'Abonniert' : 'Ganzen Künstler abonnieren'}</button>${pool}</div>${pool ? poolHelp(key) : ''}</section>
      <section class="card"><h2>Alben</h2>
        <div class="search">${icon('search')}<input class="input" id="s-aq" type="search" placeholder="In den Alben suchen" aria-label="In den Alben suchen" autocomplete="off" value="${esc(view.q)}"></div>
        <div class="seg" id="s-ak">${['Alle', 'Alben', 'EPs & Singles'].map((t) => `<button aria-pressed="${view.kind === t}" data-v="${t}">${t}</button>`).join('')}</div>
        <div class="field"><label for="s-as">Reihenfolge</label><select class="input" id="s-as">${[['new', 'Neueste zuerst'], ['old', 'Älteste zuerst'], ['az', 'Alphabetisch A–Z']].map(([v, l]) => `<option value="${v}" ${v === view.sort ? 'selected' : ''}>${l}</option>`).join('')}</select></div>
        <div class="rows" id="s-alist"></div><div id="s-amore"></div></section>`
    // (nur die Liste neu: das Suchfeld behält beim Tippen den Fokus)
    const list = () => {
      const el = $('#s-alist', box)
      if (!a.albums) return (el.innerHTML = '<div class="loading small"><p>Lade …</p></div>')
      const q = norm(view.q.trim())
      const rows = a.albums.filter((r) => (!q || norm(r.title).includes(q)) && (view.kind === 'Alle' || (view.kind === 'EPs & Singles') === r.single))
      rows.sort((x, y) => (view.sort === 'az' ? byName(x.title, y.title) : (view.sort === 'old' ? 1 : -1) * x.date.localeCompare(y.date)))
      el.innerHTML = rows.map((r, i) => row(r, i, 'albums')).join('') || (a.failed ? note(esc(a.failed), true) : `<p class="help tight">${a.albums.length ? 'Nichts gefunden.' : 'Keine Alben gefunden.'}</p>`)
      wireRows(el, { albums: rows })
      $('#s-amore', box).innerHTML = a.complete
        ? ''
        : `<p class="help tight">${a.albums.length} von ${a.total} Alben. Zum Abonnieren${pool ? ' oder für „Nur in der Suche“' : ''} musst du hier nichts laden: Die Box holt die übrigen selbst.</p>
          <div class="btns"><button class="btn" id="s-more" ${a.loading ? 'disabled' : ''}>Weitere 10 laden</button></div>`
      if (a.complete) return
      $('#s-more', box).onclick = moreAlbums
    }
    wireImages(box)
    list()
    $('#s-aq', box).oninput = (e) => {
      view.q = e.target.value
      list()
    }
    for (const b of $$('#s-ak button', box))
      b.onclick = () => {
        view.kind = b.dataset.v
        for (const x of $$('#s-ak button', box)) x.setAttribute('aria-pressed', String(x === b))
        list()
      }
    $('#s-as', box).onchange = (e) => {
      view.sort = e.target.value
      list()
    }
    $('#s-back', box).onclick = () => {
      search.artist = null
      drawSearch()
    }
    $('#s-sub', box).onclick = () => subscribe(a)
    const p = $('[data-pool]', box)
    if (p)
      p.onclick = async () => {
        p.disabled = true
        await togglePool(a)
        redraw()
      }
  }

  function openAlbum(r) {
    addSheet(r, { have: know.items.has(`album:${r.id}`) ? 'Schon in der Bibliothek.' : '', cat: search.cat, done: redraw }, addFound)
  }
  function subscribe(a) {
    addSheet(
      { ...a, sub: 'Künstler auf Spotify' },
      {
        have: know.abos.has(a.id) ? 'Schon abonniert – den Bereich änderst du in der Bibliothek beim Künstler.' : '',
        cat: search.cat,
        text: know.abos.has(a.id) ? '' : 'Die ersten Folgen kommen gleich auf die Box, bei großen Reihen der Rest in den nächsten Tagen, neue später von selbst. Den Bereich kannst du danach in der Bibliothek beim Künstler eingrenzen.',
        ok: 'Abonnieren',
        abo: true,
        pool: false,
        done: redraw,
      },
      async ({ category }) => {
        if (!(await saveAbo({ id: a.id, name: a.title, category, from: 1, to: 0, out: [], singles: category === 'music' }))) return false
        search.cat = category
        toast(`Abonniert: ${a.title}. Die ersten Folgen kommen gleich, bei großen Reihen dauert der Rest ein paar Tage.`)
        return true
      },
    )
  }
  const playlist = (p, sub) => ({ kind: 'playlist', id: p.id, title: p.name, sub: sub.filter(Boolean).join(' · '), cover: p.cover, source: { kind: 'spotify', uri: `spotify:playlist:${p.id}` } })
  function openPlaylist(r) {
    const cat = search.cat === 'audiobook' ? 'music' : search.cat
    addSheet(r, { have: know.items.has(`playlist:${r.id}`) ? 'Schon in der Bibliothek.' : '', text: r.note, cat, pool: !/^37i9dQZF/.test(r.id), done: redraw }, addFound)
  }

  // „Meine Playlists“: die eigenen zuerst, dann die gemerkten
  async function loadMine() {
    const el = $('#s-mine')
    if (!el) return
    if (!know.spotify?.konto) {
      search.mine = null
      el.innerHTML = `<p class="help tight">Dafür verbindest du einmal das Spotify-Konto der Box.</p><div class="btns"><button class="btn" id="s-konto">Spotify-Konto verbinden</button></div>`
      $('#s-konto', el).onclick = () => go('spotify')
      return
    }
    if (search.mine) drawMine()
    else el.innerHTML = '<div class="loading small"><p>Lade …</p></div>'
    const r = await api('/api/suche/playlists')
    if (!el.isConnected) return
    if (r.ok) {
      search.mine = r.body.playlists
      drawMine()
    } else if (!search.mine) el.innerHTML = note(esc(errText(r)), true)
  }
  function drawMine() {
    const el = $('#s-mine')
    if (!el || !search.mine) return
    if (!search.mine.length) return (el.innerHTML = '<p class="help tight">In deinem Spotify-Konto sind noch keine Playlists.</p>')
    const mine = search.mine.map((p) => ({
      ...playlist(p, [p.own ? 'Eigene Playlist' : p.bySpotify ? 'von Spotify' : p.owner ? `von ${p.owner}` : '', p.tracks ? `${p.tracks} Titel` : '', p.viaSync ? 'kommt automatisch von Spotify' : p.bySpotify ? 'spielt evtl. nicht' : '']),
      note: p.viaSync
        ? 'Diese Playlist kommt schon automatisch von Spotify auf die Box. Zusätzlich hinzugefügt stünde sie dort zweimal.'
        : p.bySpotify
          ? 'Eine Playlist von Spotify selbst (z. B. ein Mix): Spotify gibt sie anderen Geräten oft nicht heraus – sie spielt dann nicht.'
          : '',
    }))
    const shown = search.mineAll ? mine : mine.slice(0, 8)
    el.innerHTML = shown.map((p, i) => row(p, i, 'mine')).join('') + (shown.length < mine.length ? `<div class="btns"><button class="btn" id="s-mine-all">Alle ${mine.length} zeigen</button></div>` : '')
    wireRows(el, { mine })
    const all = $('#s-mine-all', el)
    if (all)
      all.onclick = () => {
        search.mineAll = true
        drawMine()
      }
  }

  /* ---------- Podcasts und Radiosender suchen ---------- */

  const DIRECTORIES = {
    podcast: {
      kinds: ['ard', 'podcast'],
      intro: 'Findet Podcasts vieler Sender und Anbieter und die Sendungen von ARD Sounds (früher ARD Audiothek). Eine Sendung kommt wie ein Podcast auf die Box, neue Folgen erscheinen von selbst. Der Suchbegriff geht an Apples Podcast-Verzeichnis und an die ARD.',
      placeholder: 'Sendung suchen – z. B. Gutenachtgeschichten',
      suggested: 'Vorschläge für Kinder',
      icon: 'music',
      cat: 'audiobook',
    },
    radio: {
      kinds: ['radio'],
      intro: 'Findet Radiosender aus vielen Ländern, auch Kinderradio. Der Sender kommt unter Radio & Podcasts auf die Box. Das Verzeichnis (radio-browser.info) wird von seinen Nutzern gepflegt; der Suchbegriff geht dorthin.',
      placeholder: 'Sender suchen – z. B. Die Maus',
      suggested: 'Kinderradio',
      icon: 'vol',
      cat: 'other',
    },
  }
  const directories = { podcast: { q: '', kids: true, result: null, suggestions: null }, radio: { q: '', kids: true, result: null, suggestions: null } }

  const pageDirectory = (kind) => async (main) => {
    const d = DIRECTORIES[kind]
    const st = directories[kind]
    await loadKnown()
    main.innerHTML = `<section class="card wide"><p class="help tight">${esc(d.intro)}</p>
        <div class="search">${icon('search')}<input class="input" id="d-q" type="search" placeholder="${esc(d.placeholder)}" aria-label="Suchen" autocomplete="off" maxlength="100" value="${esc(st.q)}" enterkeyhint="search"></div>
        <div class="seg" id="d-kids"><button aria-pressed="${st.kids}" data-v="1">Für Kinder</button><button aria-pressed="${!st.kids}" data-v="0">Alles</button></div>
        <div class="btns"><button class="btn primary" id="d-go">Suchen</button></div></section>
      <div id="d-results" class="wide-stack"></div>`
    const box = $('#d-results', main)
    const draw = () => {
      const list = st.result ?? st.suggestions ?? []
      box.innerHTML = list.length
        ? `<section class="card"><h2>${st.result ? 'Gefunden' : d.suggested}</h2><div class="rows">${list
            .map((h, i) => {
              const there = know.items.has(keyOf(h.source))
              return `<button class="entry lib-row" data-i="${i}"><span class="lib-thumb">${icon(d.icon, 18)}${img(h.cover)}</span><span class="lbl"><b>${esc(h.title)}</b><small>${esc([h.sub, h.source.kind === 'ard' && !/ARD/.test(h.sub) ? 'ARD Sounds' : ''].filter(Boolean).join(' · '))}${there ? ' · <span class="in-lib">In der Bibliothek</span>' : ''}</small></span>${there ? `<span class="in-lib" aria-hidden="true">${icon('check', 18)}</span>` : ''}<span class="chev">${icon('chevron', 18)}</span></button>`
            })
            .join('')}</div></section>`
        : st.result
          ? `<p class="help">${st.kids ? 'Nichts für Kinder gefunden – mit „Alles“ noch einmal suchen?' : 'Nichts gefunden.'}</p>`
          : ''
      wireImages(box)
      for (const b of $$('[data-i]', box)) b.onclick = () => open(list[Number(b.dataset.i)])
    }
    const open = (h) => {
      addSheet(h, { have: know.items.has(keyOf(h.source)) ? 'Schon in der Bibliothek.' : '', cat: d.cat, pool: kind === 'podcast', done: draw }, async (full) => {
        // (ein Podcast ohne Ordner steht unter seinem eigenen Namen)
        if (!(await addItem({ ...full, artist: full.artist || (kind === 'podcast' ? full.title : '') }))) return false
        toast(`Hinzugefügt: ${full.title}`)
        return true
      })
    }
    let turn = 0
    const run = async () => {
      const q = st.q.trim()
      if (q.length < 2) return toast('Bitte mindestens 2 Zeichen eingeben', 'info')
      const mine = ++turn
      box.innerHTML = '<div class="loading small"><p>Suche …</p></div>'
      const all = await Promise.all(d.kinds.map((k) => api('/api/media/search', { method: 'POST', body: { kind: k, q, kids: st.kids } })))
      if (mine !== turn || !box.isConnected) return
      // (eines der beiden Verzeichnisse darf fehlen)
      if (!all.some((r) => r.ok)) return (box.innerHTML = note(esc(errText(all[0])), true))
      st.result = all.flatMap((r) => (r.ok ? r.body.hits : []))
      draw()
    }
    const q = $('#d-q', main)
    q.oninput = () => (st.q = q.value)
    q.onkeydown = (e) => {
      if (e.key !== 'Enter') return
      q.blur()
      run()
    }
    $('#d-go', main).onclick = run
    for (const b of $$('#d-kids button', main))
      b.onclick = () => {
        st.kids = b.dataset.v === '1'
        for (const x of $$('#d-kids button', main)) x.setAttribute('aria-pressed', String(x === b))
        if (st.q.trim().length >= 2) run()
      }
    if (st.result || st.suggestions) return draw()
    box.innerHTML = '<div class="loading small"><p>Vorschläge werden geladen …</p></div>'
    // (nicht darauf warten: gesucht werden kann schon)
    api('/api/media/suggest', { method: 'POST', body: { kind } }).then((r) => {
      st.suggestions = r.ok ? r.body.hits : null
      if (box.isConnected && !turn) draw()
    })
  }

  /* ---------- Link einfügen ---------- */

  async function pageLink(main) {
    await loadKnown()
    main.innerHTML = card(
      '',
      `<p class="help tight">Ein Link aus Spotify (Album, Hörbuch, Künstler, Playlist oder Podcast: ⋯ › Teilen › Link kopieren), ARD Sounds, die Adresse eines Podcast-Feeds (RSS) oder eines Radio-Streams. Ein Künstler kommt als eine Kachel auf die Box, die alle seine Alben zeigt.</p>
      <div class="field"><label for="l-url">Link</label><input class="input" id="l-url" type="url" inputmode="url" maxlength="2000" autocomplete="off" placeholder="https://open.spotify.com/album/…" enterkeyhint="go"></div>
      <div class="btns"><button class="btn primary" id="l-check">Prüfen</button></div>`,
      'wide',
    ) + (know.spotify?.search
      ? card(
          'Spotify-Suche als Kachel',
          `<p class="help tight">Eine Kachel mit einem festen Suchbegriff: Das Kind tippt sie an und sieht die gefundenen Alben (höchstens 100). Einschränken geht wie bei Spotify, zum Beispiel <b>artist:"…"</b> oder <b>album:"…"</b>.</p>
      <div class="field"><label for="l-query">Suchbegriff</label><input class="input" id="l-query" maxlength="200" autocomplete="off" enterkeyhint="go"></div>
      <div class="btns"><button class="btn" id="l-search">Prüfen</button></div>`,
          'wide',
        )
      : '') + '<div id="l-form" class="wide-stack"></div>'
    const check = async (query) => {
      const b = $(query ? '#l-search' : '#l-check', main)
      if (b.disabled) return
      b.disabled = true
      b.textContent = 'Prüfe …'
      const r = await api('/api/media/resolve', { method: 'POST', body: query ? { query } : { link: $('#l-url', main).value } })
      b.disabled = false
      b.textContent = 'Prüfen'
      const box = $('#l-form', main)
      if (!box) return
      box.innerHTML = ''
      if (!r.ok) return toast(errText(r), 'info')
      const h = r.body
      if (know.items.has(keyOf(h.source))) return (box.innerHTML = note(`„${esc(h.title)}“ ist schon in der Bibliothek.`))
      const item = { id: newId(), artist: '', title: h.title || '', category: h.category || search.cat, cover: h.cover || '', source: h.source }
      const key = keyOf(h.source)
      const pool = query || h.source.kind === 'radio' ? '' : poolButton(key)
      box.innerHTML = card(query ? `Gefunden: ${h.count} ${h.count === 1 ? 'Album' : 'Alben'}` : 'Gefunden', `${query ? '<p class="help tight">Bitte noch einen Namen eingeben.</p>' : ''}${canProbe(h.source) ? PROBE : ''}${itemForm(item)}<div class="btns">${pool}<button class="btn primary" id="l-add">${icon('plus', 18)}Hinzufügen</button></div>${pool ? poolHelp(key) : ''}`)
      wireSeg(box)
      wireProbe(box, h.source)
      const p = $('[data-pool]', box)
      if (p)
        p.onclick = async () => {
          p.disabled = true
          const full = readForm(box, item)
          if (await togglePool(full)) go('bibliothek')
          else p.disabled = false
        }
      $('#l-add', box).onclick = async (e) => {
        const full = readForm(box, item)
        if (!full.title) return toast('Bitte einen Namen eingeben.', 'info')
        e.currentTarget.disabled = true
        const fine = await addItem(full)
        if ($('#l-add', box)) $('#l-add', box).disabled = false
        if (!fine) return
        toast(`Hinzugefügt: ${full.title}`)
        go('bibliothek')
      }
      box.scrollIntoView({ block: 'nearest' })
    }
    $('#l-check', main).onclick = () => check()
    const search = () => {
      const q = $('#l-query', main).value.trim()
      if (q.length < 2) return toast('Bitte einen Suchbegriff eingeben.', 'info')
      check(q)
    }
    if ($('#l-search', main)) {
      $('#l-search', main).onclick = search
      $('#l-query', main).onkeydown = (e) => e.key === 'Enter' && search()
    }
    $('#l-url', main).onkeydown = (e) => e.key === 'Enter' && check()
  }

  /* ---------- Bibliothek: nach Künstlern, wie am Display ---------- */

  const lib = { cat: 'all', src: 'all', q: '', seen: 0 }
  const inSource = (i, src) =>
    src === 'all' || (src === 'spotify' && i.source.kind === 'spotify') || (src === 'sync' && !!i.sync) || (src === 'podcast' && (i.source.kind === 'podcast' || i.source.kind === 'ard')) || (src === 'radio' && i.source.kind === 'radio')

  // Die Abos, deren Alben in dieser Gruppe liegen (der Abgleich legt sie unter dem Namen des Künstlers ab)
  const abosOf = (items, artist) => (items.some((i) => i.sync) ? [...know.abos.values()].filter((a) => a.name && a.name === artist) : [])
  const range = (a) => (a.from > 1 || a.to ? `Folgen ${a.from || 1}–${a.to || '…'}` : 'alle Folgen')
  const aboSummary = (a) => `${range(a)} · ${catShort(a.category)}${a.singles || a.kid ? ' · mit Singles und EPs' : ''}${a.out?.length ? ` · ${a.out.length} ausgeschlossen` : ''}`

  function groups() {
    const q = norm(lib.q.trim())
    const all = new Map()
    for (const item of app.media.items) {
      if ((lib.cat !== 'all' && item.category !== lib.cat) || !inSource(item, lib.src)) continue
      if (q && !norm(`${item.title} ${item.artist}`).includes(q)) continue
      const key = `${item.sync || ''}|${item.category}|${item.artist || `#${item.id}`}`
      if (!all.has(key)) all.set(key, { artist: item.artist || item.title, sync: !!item.sync, cat: item.category, cover: '', items: [] })
      const g = all.get(key)
      g.items.push(item)
      g.cover ||= coverSrc(item.options?.artist_cover) || coverSrc(item.cover)
    }
    // (gerade abonniert, noch keine Folge da: steht trotzdem schon in der Liste)
    if (lib.src !== 'podcast' && lib.src !== 'radio')
      for (const a of know.abos.values()) {
        if (app.media.items.some((i) => i.sync && i.artist === a.name)) continue
        if ((lib.cat !== 'all' && a.category !== lib.cat) || (q && !norm(a.name).includes(q))) continue
        all.set(`abo|${a.id}`, { artist: a.name || 'Künstler', sync: true, cat: a.category, cover: '', items: [], abo: a })
      }
    return [...all.values()].sort((a, b) => byName(a.artist, b.artist))
  }
  const isAlbum = (i) => ['album', 'audiobook'].includes(spotifyKey(i)?.[1])
  // Ein Ordner der Eltern (gemischt, Playlists, Sender) – die Alben eines Künstlers sind keiner
  const isFolder = (g) => !g.sync && g.items.some((i) => inFolder(i) && !isAlbum(i) && spotifyKey(i)?.[1] !== 'track')
  // beim Suchen: ein einzelner Treffer steht für sich, nicht für seinen Ordner
  const isHit = (g) => !!lib.q.trim() && g.items.length === 1
  // Nennt der Titel den Künstler schon („Ivo 1: Der Mondgarten“), steht er allein da
  const rowTitle = (g) => (g.items.length === 1 && (isHit(g) || (!isFolder(g) && norm(g.items[0].title).includes(norm(g.artist)))) ? g.items[0].title : g.artist)
  const eintraege = (n) => (n === 1 ? '1 Eintrag' : `${n} Einträge`)
  function sub(g) {
    if (!g.items.length) return `Abo · noch keine ${g.cat === 'music' ? 'Alben' : 'Folgen'} · Spotify · automatisch`
    const first = g.items[0]
    const auto = g.sync ? ' · automatisch' : ''
    if (isHit(g)) return `${artText(first)}${auto}${inFolder(first) && isFolder(g) ? ` · im Ordner „${first.artist}“` : ''}`
    const where = { spotify: 'Spotify', podcast: 'Podcast', ard: 'Podcast · ARD Sounds', radio: 'Radio' }[first.source.kind]
    const src = g.items.every((i) => i.source.kind === first.source.kind) ? ` · ${where}${auto}` : ''
    if (isFolder(g)) return `Ordner · ${eintraege(g.items.length)}`
    if (g.items.length > 1) return `${g.items.every(isAlbum) ? `${g.items.length} ${g.cat === 'music' ? 'Alben' : 'Folgen'}` : eintraege(g.items.length)}${src}`
    if (spotifyKey(first)?.[1] === 'artist') return `${g.cat === 'music' ? 'Alle Alben' : 'Alle Folgen'} · Spotify${auto}`
    return `${first.title !== rowTitle(g) ? `${first.title} · ` : ''}${artText(first)}${auto}`
  }

  // Einträge ohne Bild: das Bild von Spotify, erst wenn die Zeile zu sehen ist und immer nur eins auf einmal
  let bilder = Promise.resolve()
  const sieht = new IntersectionObserver((zeilen) => {
    for (const z of zeilen) {
      if (!z.isIntersecting) continue
      sieht.unobserve(z.target)
      bilder = bilder.then(async () => {
        const thumb = $('.lib-thumb', z.target)
        if (!z.target.isConnected || !thumb) return
        const cover = (await spInfo(z.target.ohneBild))?.cover
        if (!cover || $('img', thumb)) return
        thumb.insertAdjacentHTML('beforeend', img(cover))
        wireImages(thumb)
      })
    }
  })
  function bildNachladen(zeile, items) {
    if (items.some((i) => i.cover || i.options?.artist_cover)) return
    zeile.ohneBild = items.find((i) => spotifyKey(i) && spotifyKey(i)[1] !== 'search')
    if (zeile.ohneBild) sieht.observe(zeile)
  }

  const wishRow = () => ['wuensche', 'bulb', 'Wünsche', know.wishes ? `${know.wishes} offen` : 'Keine offenen']
  // Was man seltener braucht (oben über der Liste: darunter findet es bei vielen Einträgen niemand)
  function openMore() {
    const sp = know.spotify
    const n = know.abos.size
    const albums = app.media.items.filter(singleAlbum).length
    const last = sp?.status?.last ? ` · zuletzt ${new Date(sp.status.last * 1000).toLocaleTimeString('de-DE', { timeStyle: 'short' })} Uhr` : ''
    openWays('Mehr', [
      wishRow(),
      ['freigaben', 'search', 'Freigaben', `${know.released} freigegeben · ${know.kid} vom Kind geholt`],
      ['verwaltet', 'lib', 'Abos & Alben', `${n} ${n === 1 ? 'Abo' : 'Abos'} · ${albums} ${albums === 1 ? 'Album' : 'Alben'}`],
      ['spotify', 'music', 'Spotify', sp?.state !== 'ready' ? spotifyText(sp?.state) : !sp.search ? 'Suche nicht eingerichtet' : sp.konto ? `Automatisch holen ${sp.sync.enabled ? `an${last}` : 'aus'}` : 'Suche eingerichtet'],
    ])
  }
  // (Wünsche stehen nur oben, wenn welche warten; unter „Mehr“ immer)
  function drawWishes() {
    $('#lib-wish').hidden = !know.wishes
    $('#lib-wish').innerHTML = `<div class="navlist">${wayRow(wishRow())}</div>`
    $('#lib-wish [data-go]').onclick = () => go('wuensche')
  }
  function drawLib() {
    const list = $('#lib-list')
    if (!list) return
    drawWishes()
    const shown = groups()
    const count = shown.reduce((n, g) => n + g.items.length, 0)
    const total = app.media.items.length
    $('#lib-count').textContent = count === total ? `${total} ${total === 1 ? 'Eintrag' : 'Einträge'}` : `${count} von ${total} Einträgen`
    // (genau ein Eintrag hinter der Zeile, wie in openGroup: kein Ordner, kein Abo)
    const einzeln = (g) => (g.items.length === 1 && !g.abo && !(g.sync && abosOf(g.items, g.artist).length) && (!isFolder(g) || isHit(g)) ? g.items[0] : null)
    list.innerHTML =
      shown
        .map(
          (g, i) => `<button class="entry lib-row" data-group="${i}"><span class="lib-thumb"><b>${esc(initials(g.artist))}</b>${img(g.cover)}${spielbar(einzeln(g)) ? zeichen('am-bild') : ''}</span>
          <span class="lbl"><b>${isFolder(g) && !isHit(g) ? `<span class="lib-folder">${icon('folder', 16)}</span>` : ''}${esc(rowTitle(g))}</b><small>${esc(sub(g))}</small></span><span class="chip cat-${g.cat}">${esc(catShort(g.cat))}</span><span class="chev">${icon('chevron', 18)}</span></button>`,
        )
        .join('') || `<p class="help covers-empty">${lib.q ? 'Nichts gefunden.' : 'Hier ist noch nichts. Mit „Hinzufügen“ kommt etwas auf die Box.'}</p>`
    wireImages(list)
    for (const b of $$('[data-group]', list)) {
      const g = shown[Number(b.dataset.group)]
      // (als Eigenschaft: `style="…"` im Text verbietet die Seite aus Sicherheitsgründen)
      $('.lib-thumb', b).style.background = color(g.artist)
      b.onclick = () => openGroup(g)
      bildNachladen(b, g.items)
    }
  }
  async function reload() {
    await loadKnown().catch(() => {})
    if (currentId() === 'bibliothek') drawLib()
  }

  async function pageLibrary(main) {
    await loadKnown()
    if (!SOURCES.some(([id]) => id === lib.src && (id === 'all' || app.media.items.some((i) => inSource(i, id))))) lib.src = 'all'
    main.innerHTML = `<section class="card nav-card" id="lib-wish" hidden></section>
      <div class="lib-add"><button class="btn primary" id="add">${icon('plus', 18)}Hinzufügen</button><button class="btn" id="folder-new">${icon('folder', 18)}Neuer Ordner</button></div>
      <div class="lib-ways"><button class="btn" id="lib-sort">${icon('sort', 18)}Startseite sortieren</button><button class="btn" id="lib-manage" aria-haspopup="dialog">Mehr</button></div>
      <div class="search">${icon('search')}<input class="input" id="lib-q" type="search" placeholder="In der Bibliothek suchen" aria-label="In der Bibliothek suchen" autocomplete="off" value="${esc(lib.q)}"></div>
      <div class="pills" role="tablist">${[['all', '', 'Alle'], ...CATS].map(([id, , name]) => `<button role="tab" data-cat="${id}" aria-selected="${lib.cat === id}">${name}</button>`).join('')}</div>
      <div class="lib-line"><span id="lib-count"></span>
        <select id="lib-src" aria-label="Quelle">${SOURCES.filter(([id]) => id === 'all' || app.media.items.some((i) => inSource(i, id)))
          .map(([id, name]) => `<option value="${id}" ${lib.src === id ? 'selected' : ''}>Quelle: ${name}</option>`)
          .join('')}</select></div>
      <section class="card lib-card"><div class="rows" id="lib-list"></div></section>`
    $('#add', main).onclick = openAdd
    $('#folder-new', main).onclick = () => openFolder()
    $('#lib-sort', main).onclick = () => go('reihenfolge')
    $('#lib-manage', main).onclick = openMore
    $('#lib-q', main).oninput = (e) => {
      lib.q = e.target.value
      drawLib()
    }
    for (const b of $$('[data-cat]', main))
      b.onclick = () => {
        lib.cat = b.dataset.cat
        for (const x of $$('[data-cat]', main)) x.setAttribute('aria-selected', String(x === b))
        drawLib()
      }
    $('#lib-src', main).onchange = (e) => {
      lib.src = e.target.value
      drawLib()
    }
    drawLib()
    lib.seen = know.spotify?.status?.last ?? 0
    // (läuft gerade ein Abgleich, z. B. nach einem neuen Abo: seine Folgen erscheinen von selbst)
    every(4000, async () => {
      if (!$('#sheet').hidden || document.hidden) return
      const r = await api('/api/spotify')
      const last = r.body?.status?.last ?? 0
      if (!r.ok || last === lib.seen) return
      lib.seen = last
      reload()
    })
  }

  // Ordner anlegen oder ändern. Ein Ordner ist der gemeinsame Künstler seiner Einträge (wie in der MuPiBox): einen
  // leeren gibt es nicht, und mit dem letzten Eintrag verschwindet er.
  function openFolder(old = '', oldCat = lib.cat === 'all' ? 'other' : lib.cat) {
    // (was der Abgleich mit Spotify verwaltet, bleibt bei seinem Künstler: daran erkennt er es wieder)
    const auto = app.media.items.filter((i) => i.sync).length
    const list = app.media.items.filter((i) => !i.sync).sort((a, b) => (b.category === oldCat) - (a.category === oldCat) || byName(a.title, b.title))
    const inside = (i) => !!old && i.artist === old && i.category === oldCat
    const kind = artText
    openSheet(
      `<h2>${old ? 'Ordner ändern' : 'Neuer Ordner'}</h2>
      <p class="help tight">Alles darin liegt am Display hinter einem Cover. Von einem Podcast stehen dort gleich seine Folgen.</p>
      <div class="field"><label for="fo-name">Name des Ordners</label><input class="input" id="fo-name" maxlength="200" autocomplete="off" placeholder="z. B. Unsere Radiosender" value="${esc(old)}"></div>
      <div class="field"><label for="fo-cat">Rubrik</label>${catSelect('fo-cat', oldCat)}</div>
      <div class="field"><label for="fo-q">Was soll hinein?</label><input class="input" id="fo-q" type="search" placeholder="Einträge filtern" autocomplete="off"></div>
      <div class="rows" id="fo-list">${list
        .map(
          (i, n) => `<div class="entry" data-row="${n}"><span class="lbl"><b>${esc(i.title)}</b><small>${esc([kind(i), i.artist && i.artist !== i.title ? `in „${i.artist}“` : '', catShort(i.category)].filter(Boolean).join(' · '))}</small></span>
          <label class="switch"><input type="checkbox" data-in="${n}" ${inside(i) ? 'checked' : ''} aria-label="${esc(i.title)} in den Ordner"><span></span></label></div>`,
        )
        .join('')}</div>
      ${auto ? '<p class="help tight">Was die Box von selbst von Spotify holt, steht hier nicht zur Wahl.</p>' : ''}
      <div class="btns"><button class="btn" data-close>Abbrechen</button><button class="btn primary" data-save>Speichern</button></div>`,
      (s, close) => {
        $('[data-close]', s).onclick = close
        $('#fo-q', s).oninput = (e) => {
          const q = norm(e.target.value.trim())
          for (const r of $$('[data-row]', s)) {
            const i = list[Number(r.dataset.row)]
            r.hidden = !!q && !norm(`${i.title} ${i.artist} ${kind(i)}`).includes(q)
          }
        }
        const save = $('[data-save]', s)
        save.onclick = async () => {
          const name = $('#fo-name', s).value.trim()
          const category = $('#fo-cat', s).value
          const chosen = new Set($$('[data-in]', s).filter((c) => c.checked).map((c) => list[Number(c.dataset.in)].id))
          const out = new Set(list.filter((i) => inside(i) && !chosen.has(i.id)).map((i) => i.id))
          if (!name) {
            $('#fo-name', s).focus()
            return toast('Bitte einen Namen für den Ordner eintragen', 'info')
          }
          if (!chosen.size && !out.size) return toast('Bitte mindestens einen Eintrag auswählen', 'info')
          save.disabled = true
          // (herausgenommen: wieder eine eigene Kachel; ein Podcast steht wie beim Hinzufügen unter seinem Namen)
          const fine = await change((items) =>
            items.map((i) => (chosen.has(i.id) ? { ...i, artist: name, category } : out.has(i.id) ? { ...i, artist: i.source.kind === 'podcast' || i.source.kind === 'ard' ? i.title : '' } : i)),
          )
          save.disabled = false
          if (!fine) return
          close()
          toast(chosen.size ? `„${name}“ gespeichert: ${chosen.size} ${chosen.size === 1 ? 'Eintrag' : 'Einträge'}` : 'Ordner aufgelöst')
          reload()
        }
      },
    )
  }

  // Kleines Zeichen an Zeilen, hinter denen genau ein Eintrag steht, der gleich spielen kann: Im geöffneten Eintrag steht
  // dann „Auf der Box abspielen“. Kein eigener Knopf: Ein Fehltipp beim Blättern soll im Kinderzimmer nichts starten
  const spielbar = (item) => !!item && !hasEpisodes(item)
  const zeichen = (klasse) => `<span class="lib-spielt ${klasse}" aria-hidden="true">${icon('play', 12)}</span><span class="sr-only">, zum Abspielen öffnen</span>`

  // Eine Gruppe: ein einzelner Eintrag öffnet sich gleich, mehrere stehen erst in einer Liste, ein Ordner immer
  function openGroup(g) {
    const again = () => openGroup({ ...g, items: app.media.items.filter((i) => g.items.some((x) => x.id === i.id)) })
    const items = [...g.items].sort((a, b) => byName(a.title, b.title))
    const abos = g.abo ? [g.abo] : g.sync ? abosOf(items, g.artist) : []
    const folder = isFolder(g)
    if (!abos.length && items.length === 1 && (!folder || isHit(g))) return openItemSheet(items[0], reload)
    const abo = abos[0]
    openSheet(
      `<h2>${esc(g.artist)}</h2><p class="help tight">${esc(sub(g))}</p>
      ${abo ? `<div class="section-label">Abo</div><p class="help tight">${esc(aboSummary(abo))}</p>${aboControls(abo)}<div class="section-label">Auf der Box</div>` : ''}
      ${items.length ? `<div class="rows">${items.map((i, n) => `<button class="entry lib-row" data-entry="${n}"><span class="lbl"><b>${esc(i.title)}</b>${folder || !items.every(isAlbum) ? `<small>${esc(artOf(i))}</small>` : ''}</span>${spielbar(i) ? zeichen('') : ''}<span class="chev">${icon('chevron', 18)}</span></button>`).join('')}</div>` : '<p class="help tight">Noch keine Folgen auf der Box. Was der Bereich und die Schalter zulassen, holt die Box beim nächsten Mal.</p>'}
      <div class="btns">${abo ? '<button class="btn danger" data-end>Abo beenden</button>' : `${g.sync ? '' : `<button class="btn primary" data-folder>${icon('folder', 18)}${folder ? 'Ordner ändern' : 'Name und Einträge ändern'}</button>`}<button class="btn danger" data-all>${items.length === 1 ? 'Von der Box löschen' : 'Alle von der Box löschen'}</button>`}<button class="btn" data-close>Schließen</button></div>`,
      (s, close) => {
        $('[data-close]', s).onclick = close
        for (const b of $$('[data-entry]', s)) b.onclick = () => openItemSheet(items[Number(b.dataset.entry)], reload, { title: g.artist, open: again })
        const edit = $('[data-folder]', s)
        if (edit) edit.onclick = () => openFolder(g.artist, g.cat)
        if (abo) {
          wireAbo(s, abo, close)
          $('[data-end]', s).onclick = () => endAbo(abo)
        } else
          $('[data-all]', s).onclick = () =>
            confirmSheet('Von der Box löschen', items.length === 1 ? `„${items[0].title}“ von der Box löschen?` : `Alle ${items.length} Einträge in „${g.artist}“ von der Box löschen?`, 'Löschen', async () => {
              const ids = new Set(items.map((i) => i.id))
              if (await change((list) => list.filter((i) => !ids.has(i.id)))) toast(`${items.length} gelöscht`)
              reload()
            })
      },
    )
  }

  // Was ein Abo auf die Box bringt: Folge von–bis, Rubrik, einzelne Alben
  function aboControls(a) {
    return `<p class="help tight">„Folge“ ist die Position nach Erscheinungsdatum (1 = die älteste). Leer = offen.</p>
      <div class="rule-times"><div class="field"><label for="abo-from">Folge von</label><input class="input" id="abo-from" type="number" min="1" inputmode="numeric" value="${a.from > 1 ? a.from : ''}"></div>
        <div class="field"><label for="abo-to">Folge bis</label><input class="input" id="abo-to" type="number" min="1" inputmode="numeric" value="${a.to || ''}"></div></div>
      <div class="field"><label for="abo-cat">Rubrik</label>${catSelect('abo-cat', a.category)}</div>
      ${a.kid ? '' : `<div class="row"><span class="lbl"><b>Auch Singles und EPs</b><small>Sie zählen bei „Folge von–bis“ mit.</small></span><label class="switch"><input type="checkbox" id="abo-singles" ${a.singles ? 'checked' : ''} aria-label="Auch Singles und EPs"><span></span></label></div>`}
      <div class="btns"><button class="btn primary" data-range>Übernehmen</button><button class="btn" data-albums>Alben ein-/ausschließen</button></div><div id="abo-albums"></div>`
  }
  function wireAbo(s, a, close) {
    const singles = () => !!a.kid || $('#abo-singles', s).checked
    $('[data-range]', s).onclick = async () => {
      const num = (id) => Math.floor(Number($(id, s).value)) || 0
      const next = { ...a, from: Math.max(1, num('#abo-from')), to: num('#abo-to'), category: $('#abo-cat', s).value, singles: singles() }
      if (next.to && next.to < next.from) return toast('Bitte einen gültigen Bereich eintragen', 'info')
      const r = await saveAbo(next)
      if (!r) return
      close()
      toast(r.complete === false && (next.from > 1 || next.to) ? 'Gespeichert. Der Bereich gilt, sobald die Box alle Alben kennt. Das kann ein paar Tage dauern.' : 'Übernommen – die Box holt gleich, was fehlt')
      reload()
    }
    $('[data-albums]', s).onclick = async () => {
      const box = $('#abo-albums', s)
      box.innerHTML = '<p class="help tight">Lade die Alben von Spotify …</p>'
      const r = await api('/api/spotify/artist', { method: 'POST', body: { id: a.id, singles: singles() } })
      if (!box.isConnected) return
      if (!r.ok) return (box.innerHTML = note(esc(errText(r)), true))
      if (!r.body.complete) return (box.innerHTML = note(nochNichtAlle(r.body.loaded, r.body.total)))
      const inRange = (n) => n >= (a.from || 1) && (!a.to || n <= a.to)
      box.innerHTML = `<div class="rows">${r.body.albums
        .map(([n, title, id]) => `<div class="entry${inRange(n) ? '' : ' out'}"><span class="pos">${n}</span><span class="lbl"><b>${esc(title)}</b>${inRange(n) ? '' : '<small>außerhalb des Bereichs</small>'}</span>
          <label class="switch"><input type="checkbox" data-al="${esc(id)}" ${inRange(n) && !a.out?.includes(id) ? 'checked' : ''} ${inRange(n) ? '' : 'disabled'} aria-label="${esc(title)} auf der Box"><span></span></label></div>`)
        .join('')}</div>`
      for (const cb of $$('[data-al]', box))
        cb.onchange = async () => {
          const out = new Set(a.out ?? [])
          if (cb.checked) out.delete(cb.dataset.al)
          else out.add(cb.dataset.al)
          const next = { ...a, out: [...out] }
          if (!(await saveAbo(next))) return (cb.checked = !cb.checked)
          a.out = next.out
          toast(cb.checked ? 'Wieder dabei' : 'Aus dem Abo ausgeschlossen')
        }
    }
  }
  function endAbo(a) {
    const n = app.media.items.filter((i) => i.sync && i.artist === a.name).length
    confirmSheet('Abo beenden', n ? `„${a.name}“ abbestellen? Seine Folgen (${n}) gehen gleich von der Box.` : `„${a.name}“ abbestellen?`, 'Abo beenden', async () => {
      if (!(await saveAbo(a, 'unabo'))) return
      toast(`Abo beendet: ${a.name}`)
      if (currentId() === 'verwaltet') pageManaged($('#content'))
      else reload()
    })
  }

  /* ---------- Abos & Alben: Abos und einzelne Alben ---------- */

  const singleAlbum = (i) => !i.sync && spotifyKey(i)?.[1] === 'album'
  async function pageManaged(main) {
    await loadKnown()
    const abos = [...know.abos.values()].sort((a, b) => byName(a.name, b.name))
    const albums = app.media.items.filter(singleAlbum).sort((a, b) => byName(a.title, b.title))
    main.innerHTML = `<p class="page-intro">Über die Suche hinzugefügte Künstler-Abos und Alben. Beim Künstler den Bereich (Folge von–bis) eingrenzen und einzelne Alben aus- oder einschließen.</p>
      ${card(
        'Künstler-Abos',
        abos.length
          ? `<div class="rows">${abos.map((a, i) => `<button class="entry lib-row" data-abo="${i}"><span class="avatar">${esc(initials(a.name))}</span><span class="lbl"><b>${esc(a.name || 'Künstler')}</b><small>${esc(aboSummary(a))}</small></span><span class="chev">${icon('chevron', 18)}</span></button>`).join('')}</div>`
          : '<p class="help tight">Noch keine. Über „Auf Spotify suchen“ einen Künstler öffnen und abonnieren.</p>',
      )}
      ${card(
        'Einzelne Alben',
        albums.length
          ? `<div class="rows">${albums.map((a, i) => `<div class="entry"><span class="avatar">${esc(initials(a.artist || a.title))}</span><span class="lbl"><b>${esc(a.title)}</b><small>${esc([a.artist, catShort(a.category)].filter(Boolean).join(' · '))}</small></span><button class="btn danger sm" data-del="${i}">Entfernen</button></div>`).join('')}</div>`
          : '<p class="help tight">Noch keine.</p>',
      )}`
    for (const b of $$('[data-abo]', main))
      b.onclick = () => {
        const a = abos[Number(b.dataset.abo)]
        openSheet(`<h2>${esc(a.name)}</h2>${aboControls(a)}<div class="btns"><button class="btn danger" data-end>Abo beenden</button><button class="btn" data-close>Schließen</button></div>`, (s, close) => {
          $('[data-close]', s).onclick = close
          $('[data-end]', s).onclick = () => endAbo(a)
          wireAbo(s, a, () => {
            close()
            pageManaged(main)
          })
        })
      }
    for (const b of $$('[data-del]', main))
      b.onclick = () => {
        const a = albums[Number(b.dataset.del)]
        confirmSheet('Entfernen', `„${a.title}“ von der Box nehmen?`, 'Entfernen', async () => {
          if (await change((items) => items.filter((i) => i.id !== a.id))) toast('Entfernt')
          pageManaged(main)
        })
      }
  }

  /* ---------- Startseite sortieren ---------- */

  // Je Rubrik die Cover, wie sie am Display stehen: am Griff ziehen oder mit den Pfeilen. Gespeichert wird gleich.
  // Sortiert das Kind am Display, zeigt die Seite nur an (es sortiert immer nur einer)
  let ordnungCat = ''
  async function pageOrder(main) {
    const lesen = async () => {
      const a = await api('/api/startseite', { timeout: 12000 })
      if (!a.ok) throw new Error(errText(a))
      return a
    }
    const [r] = await Promise.all([lesen(), loadMedia()])
    const { parents, tabs } = r.body
    const voll = tabs.filter((t) => t.covers.length)
    if (!voll.length) return void (main.innerHTML = card('', '<p class="help">Auf der Startseite ist noch nichts. Unter Bibliothek › Hinzufügen kommt etwas darauf.</p>'))
    if (!voll.some((t) => t.tab === ordnungCat)) ordnungCat = voll[0].tab
    const tab = voll.find((t) => t.tab === ordnungCat)
    const hier = () => main.isConnected && currentId() === 'reihenfolge'
    // (ist die Box weg, steht danach da, woran es liegt, mit „Nochmal“: nie eine Reihenfolge, die nicht gilt)
    const again = () => hier() && pageOrder(main).catch(() => hier() && route())
    const neuLaden = () => hier() && route()
    main.innerHTML = `<p class="page-intro">In dieser Reihenfolge stehen die Cover am Display. Neues kommt nach vorn.</p>
      ${parents ? '' : `${note('Gerade sortiert dein Kind am Display selbst. Möchtest du es übernehmen, schalte „Kind darf die Startseite sortieren“ aus. Die Reihenfolge bleibt dabei.')}<div class="btns"><button class="btn" id="order-switch">Zur Einstellung</button></div>`}
      ${voll.length > 1 ? `<div class="pills" role="tablist">${voll.map((t) => `<button role="tab" data-order-cat="${t.tab}" aria-selected="${t.tab === ordnungCat}">${catShort(t.tab)}</button>`).join('')}</div>` : ''}
      ${tab.hidden ? note('Diese Rubrik ist am Display ausgeblendet.') : ''}
      <section class="card"><div class="rows order" id="order-list"></div>
      ${parents && tab.covers.length > 1 ? '<div class="btns"><button class="btn" id="order-az">Von A bis Z</button></div>' : ''}</section>
      <p class="sr-only" id="order-say" aria-live="polite"></p>`
    for (const b of $$('[data-order-cat]', main))
      b.onclick = () => {
        ordnungCat = b.dataset.orderCat
        again()
      }
    const schalter = $('#order-switch', main)
    if (schalter) schalter.onclick = () => go('suche')

    const list = $('#order-list', main)
    const bewegen = parents && tab.covers.length > 1
    const zeile = (c) => {
      const items = c.items.map((id) => app.media.items.find((i) => i.id === id)).filter(Boolean)
      const src = coverSrc(items.map((i) => i.options?.artist_cover).find(Boolean) || items.map((i) => i.cover).find(Boolean))
      const el = document.createElement('div')
      el.className = 'entry'
      el.dataset.key = c.key
      el.innerHTML = `${bewegen ? `<span class="grip" aria-hidden="true">${icon('grip', 22)}</span>` : ''}<span class="lib-thumb"><b>${esc(initials(c.name))}</b>${img(src)}</span><span class="lbl"><b>${esc(c.name)}</b></span>
        ${bewegen ? `<button class="btn icon-only" data-up aria-label="${esc(c.name)} nach oben">${icon('raise', 20)}</button><button class="btn icon-only" data-down aria-label="${esc(c.name)} nach unten">${icon('lower', 20)}</button>` : ''}`
      // (nicht als `style="…"` im Text, siehe Bibliothek)
      $('.lib-thumb', el).style.background = color(c.name)
      return el
    }
    list.append(...tab.covers.map(zeile))
    wireImages(list)
    if (!bewegen) return

    const rows = () => [...list.children]
    const keys = () => rows().map((e) => e.dataset.key)
    const pfeile = () => rows().forEach((e, i, alle) => (($('[data-up]', e).disabled = i === 0), ($('[data-down]', e).disabled = i === alle.length - 1)))
    pfeile()
    // Nacheinander speichern; wer schnell mehrmals tippt, löst nur noch einen weiteren Versand aus
    let stand = keys()
    let laeuft = false
    async function sichern() {
      pfeile()
      if (laeuft) return
      laeuft = true
      while (keys().join('\n') !== stand.join('\n')) {
        const neu = keys()
        const a = await api('/api/startseite', { method: 'POST', timeout: 12000, body: { tab: tab.tab, keys: neu, before: stand } })
        if (!a.ok) {
          toast(errText(a), 'info')
          return neuLaden()
        }
        stand = neu
      }
      laeuft = false
    }
    for (const e of rows())
      for (const [sel, hoch] of [['[data-up]', true], ['[data-down]', false]])
        $(sel, e).onclick = (ev) => {
          const andere = hoch ? e.previousElementSibling : e.nextElementSibling
          if (!andere) return
          if (hoch) andere.before(e)
          else andere.after(e)
          sichern()
          // (der Knopf bleibt unter dem Finger bedienbar, auch mit der Tastatur)
          const knopf = ev.currentTarget
          if (knopf.disabled) $(hoch ? '[data-down]' : '[data-up]', e).focus()
          else knopf.focus()
          $('#order-say', main).textContent = `${$('.lbl', e).textContent.trim()}: Platz ${rows().indexOf(e) + 1} von ${rows().length}`
        }
    for (const e of rows()) {
      const griff = $('.grip', e)
      griff.onpointerdown = (start) => {
        if (start.button) return
        start.preventDefault()
        griff.setPointerCapture(start.pointerId)
        e.classList.add('dragging')
        let y = start.clientY
        // (Abstand des Fingers zur Mitte der Zeile bleibt gleich, auch wenn sie den Platz wechselt)
        const griffbei = y - e.getBoundingClientRect().top
        // (versetzt wird die Nachbarzeile: Nimmt man die gezogene aus der Seite, verliert der Browser den Finger)
        const folge = () => {
          e.style.transform = ''
          const hoehe = e.offsetHeight
          const mitte = y - griffbei + hoehe / 2
          for (let v; (v = e.previousElementSibling) && mitte < v.getBoundingClientRect().top + v.offsetHeight / 2; ) e.after(v)
          for (let n; (n = e.nextElementSibling) && mitte > n.getBoundingClientRect().top + n.offsetHeight / 2; ) e.before(n)
          e.style.transform = `translateY(${y - griffbei - e.getBoundingClientRect().top}px)`
        }
        // Am Rand läuft die Seite mit
        const rand = setInterval(() => {
          const d = y < 110 ? -12 : y > innerHeight - 130 ? 12 : 0
          if (!d) return
          scrollBy(0, d)
          folge()
        }, 16)
        griff.onpointermove = (m) => {
          y = m.clientY
          folge()
        }
        const ende = () => {
          clearInterval(rand)
          griff.onpointermove = griff.onpointerup = griff.onpointercancel = griff.onlostpointercapture = null
          e.classList.remove('dragging')
          e.style.transform = ''
          sichern()
        }
        griff.onpointerup = griff.onpointercancel = griff.onlostpointercapture = ende
      }
    }
    $('#order-az', main).onclick = () =>
      confirmSheet('Von A bis Z sortieren?', `Deine Reihenfolge in „${catShort(tab.tab)}“ geht dabei verloren.`, 'Von A bis Z', async () => {
        const a = await api('/api/startseite', { method: 'POST', timeout: 12000, body: { tab: tab.tab, keys: [], before: stand } })
        toast(a.ok ? 'Von A bis Z sortiert' : errText(a), a.ok ? 'ok' : 'info')
        again()
      }, false)
  }

  return { pageOrder, openFolder, pageLibrary, pageSpotifySearch, pagePodcasts: pageDirectory('podcast'), pageRadio: pageDirectory('radio'), pageLink, pageManaged }
}
