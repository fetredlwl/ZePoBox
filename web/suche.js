// Suche am Display auf der Eltern-Seite: „Wünsche“, „Für die Suche freigegeben“ und die Schalter „Suche am Display“
// (Aufbau und Texte wie im Fork). app.js gibt seine Bausteine hinein.
import { icon } from './icons.js'

const KIND = { artist: 'Künstler', album: 'Album', track: 'Song', playlist: 'Playlist', show: 'Podcast', podcast: 'Podcast', ard: 'Podcast', radio: 'Radiosender' }
const TAB = { audiobook: 'Hörspiele', music: 'Musik', other: 'Radio & Podcasts' }
const SIZES = [5, 10, 20, 50, 0]

export function suchePages({ $, $$, esc, api, errText, toast, card, note, confirmSheet, go }) {
  const norm = (t) => String(t || '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '')
  const load = async () => {
    const r = await api('/api/suche')
    if (!r.ok) throw new Error(errText(r))
    return r.body
  }
  const post = async (path, body, okText) => {
    const r = await api(`/api/suche/${path}`, { method: 'POST', body })
    if (!r.ok) toast(errText(r), 'info')
    else if (okText) toast(okText)
    return r
  }
  const date = (at) => (at ? new Date(at * 1000).toLocaleDateString('de-DE', { dateStyle: 'short' }) : '')
  const row = (e, sub, buttons) => `<div class="hit"><span class="hit-cover">${icon(e.art === 'radio' ? 'wifi' : 'music', 20)}${/^https:\/\//.test(e.cover || '') ? `<img src="${esc(e.cover)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''}</span>
    <span class="lbl"><b>${esc(e.name)}</b><small>${esc(sub.filter(Boolean).join(' · '))}</small></span>${buttons}</div>`

  // Lange Listen: Suchfeld und Seiten (die Größe merkt sich dieser Browser)
  function pager(key) {
    const store = `zepobox-${key}-seite`
    let size = 10
    try {
      const saved = Number(localStorage.getItem(store) ?? 10)
      if (SIZES.includes(saved)) size = saved
    } catch {}
    return { q: '', at: {}, size, store }
  }
  const controls = (v, placeholder) => `<div class="search">${icon('search')}<input class="input" id="list-q" type="search" placeholder="${esc(placeholder)}" aria-label="${esc(placeholder)}" autocomplete="off" value="${esc(v.q)}"></div>
    <div class="field"><label>Pro Seite</label><div class="seg" id="list-size">${SIZES.map((n) => `<button type="button" data-v="${n}" aria-pressed="${n === v.size}">${n || 'Alle'}</button>`).join('')}</div></div>`
  function wireControls(main, v, draw) {
    const q = $('#list-q', main)
    if (q)
      q.oninput = () => {
        v.q = q.value
        v.at = {}
        draw()
      }
    for (const b of $$('#list-size button', main))
      b.onclick = () => {
        v.size = Number(b.dataset.v)
        v.at = {}
        try {
          localStorage.setItem(v.store, String(v.size))
        } catch {}
        for (const x of $$('#list-size button', main)) x.setAttribute('aria-pressed', String(x === b))
        draw()
      }
  }
  function drawList(main, v, key, list, empty, html, draw) {
    const box = $(`#rows-${key}`, main)
    if (!box) return
    const q = norm(v.q.trim())
    const found = list.filter((e) => !q || norm(e.name).includes(q) || norm(e.artist).includes(q))
    const pages = v.size ? Math.max(1, Math.ceil(found.length / v.size)) : 1
    const at = Math.min(Math.max(0, v.at[key] || 0), pages - 1)
    v.at[key] = at
    const shown = v.size ? found.slice(at * v.size, (at + 1) * v.size) : found
    box.innerHTML = `<div class="hits">${shown.map(html).join('') || `<p class="help">${q ? 'Nichts gefunden.' : empty}</p>`}</div>${
      pages > 1
        ? `<div class="btns pager"><button class="btn" data-step="-1" ${at === 0 ? 'disabled' : ''}>Zurück</button><span class="help">Seite ${at + 1} von ${pages} · ${found.length} Einträge</span><button class="btn" data-step="1" ${at >= pages - 1 ? 'disabled' : ''}>Weiter</button></div>`
        : ''
    }`
    for (const b of $$('[data-step]', box))
      b.onclick = () => {
        v.at[key] = at + Number(b.dataset.step)
        draw()
      }
  }

  /* ---------- Wünsche ---------- */

  const wishView = pager('wunsch')
  async function pageWishes(main) {
    const d = await load()
    const open = d.wishes.filter((w) => w.stand === 'open')
    const decided = d.wishes.filter((w) => w.stand !== 'open')
    const again = () => pageWishes(main)
    const target = (w) => (w.playlist ? `in Playlist „${w.playlist.name}“` : TAB[w.category])
    main.innerHTML = `<p class="page-intro">Was das Kind in der Suche am Display bei Spotify gefunden und sich gewünscht hat. Freigegeben kommt es auf die Startseite – unter den Reiter, den das Kind gewählt hat. Die Freigabe bleibt: Das Kind kann es selbst entfernen und über die Suche wieder holen, bis du sie widerrufst.</p>
      ${d.settings.display && d.settings.wishes ? '' : note('Wünsche sind ausgeschaltet: Einstellungen › Suche am Display › „Wünsche aus Spotify“.')}
      ${d.wishes.length + d.archive.length > 5 ? card('', controls(wishView, 'In den Wünschen suchen')) : ''}
      ${card('Offene Wünsche', `<div id="rows-open"></div>${open.length > 1 ? `<div class="btns"><button class="btn primary" id="w-all">${icon('check', 18)}Alle freigeben</button></div>` : ''}`)}
      ${
        decided.length
          ? card(
              'Entschieden',
              `<div id="rows-decided"></div><p class="help">Aus der Liste entfernen: Freigaben kommen ins Archiv und lassen sich dort weiter widerrufen, Abgelehnte werden gelöscht. Zu Beginn jedes Quartals räumt die Box die Liste selbst so auf.</p>
        <div class="btns">${decided.some((w) => w.stand === 'rejected') ? '<button class="btn" id="w-rejected">Abgelehnte löschen</button>' : ''}<button class="btn" id="w-clear">Liste leeren</button></div>`,
            )
          : ''
      }
      ${d.archive.length ? card('Archiv', `<p class="help">Ältere Freigaben. Sie gelten weiter – widerrufen geht auch hier.</p><div id="rows-archive"></div>`) : ''}`
    const all = [...d.wishes, ...d.archive]
    const act = async (b, body, text) => {
      b.disabled = true
      const r = await post('wuensche', body, text)
      if (r.ok) again()
      else b.disabled = false
    }
    const draw = () => {
      const sub = (w) => [w.artist, KIND[w.art], target(w), date(w.at)]
      const revoke = (w) => `<button class="btn" data-w-revoke="${esc(w.id)}">Widerrufen</button>`
      drawList(main, wishView, 'open', open, 'Gerade keine offenen Wünsche.', (w) => row(w, sub(w), `<button class="btn" data-w-no="${esc(w.id)}">Ablehnen</button><button class="btn primary" data-w-yes="${esc(w.id)}">Freigeben</button>`), draw)
      const word = { approved: 'Freigegeben', rejected: 'Abgelehnt', revoked: 'Zurückgenommen' }
      drawList(main, wishView, 'decided', decided, '', (w) => row(w, [word[w.stand], ...sub(w)], `${w.stand === 'approved' ? revoke(w) : ''}<button class="icon-btn" data-w-forget="${esc(w.id)}" aria-label="Aus der Liste entfernen" title="Aus der Liste entfernen">${icon('close', 18)}</button>`), draw)
      drawList(main, wishView, 'archive', d.archive, '', (w) => row(w, sub(w), revoke(w)), draw)
      const by = (id) => all.find((w) => w.id === id)
      for (const b of $$('[data-w-yes]', main)) b.onclick = () => act(b, { action: 'approve', id: b.dataset.wYes }, `Freigegeben: ${by(b.dataset.wYes).name}`)
      for (const b of $$('[data-w-no]', main)) b.onclick = () => act(b, { action: 'reject', id: b.dataset.wNo }, `Abgelehnt: ${by(b.dataset.wNo).name}`)
      for (const b of $$('[data-w-forget]', main)) b.onclick = () => act(b, { action: 'forget', what: b.dataset.wForget }, 'Aus der Liste entfernt')
      for (const b of $$('[data-w-revoke]', main))
        b.onclick = () => {
          const w = by(b.dataset.wRevoke)
          const text = w.art === 'track' ? `„${w.name}“ verschwindet aus den Playlists des Kindes.` : `„${w.name}“ verschwindet von der Startseite und aus der Suche am Display. Das Kind kann es sich wieder wünschen.`
          confirmSheet('Freigabe widerrufen?', text, 'Widerrufen', () => act(b, { action: 'revoke', id: w.id }, `Zurückgenommen: ${w.name}`))
        }
    }
    draw()
    wireControls(main, wishView, draw)
    const ask = (id, title, text, yes, body, danger) => {
      const b = $(id, main)
      if (b) b.onclick = () => confirmSheet(title, text, yes, () => act(b, body, 'Erledigt'), danger)
    }
    ask('#w-rejected', 'Abgelehnte löschen?', 'Die abgelehnten Wünsche verschwinden aus der Liste. Das Kind kann sie sich wieder wünschen.', 'Löschen', { action: 'forget', what: 'rejected' })
    ask('#w-clear', 'Liste leeren?', 'Freigaben kommen ins Archiv und gelten weiter, Abgelehnte werden gelöscht.', 'Leeren', { action: 'forget', what: 'decided' })
    const every = $('#w-all', main)
    if (every)
      every.onclick = () =>
        confirmSheet(
          'Alle freigeben?',
          `Alle ${open.length} offenen Wünsche werden freigegeben – Songs kommen in die gewünschte Playlist, alles andere auf die Startseite unter den gewählten Reiter.`,
          'Alle freigeben',
          async () => {
            every.disabled = true
            const r = await post('wuensche', { action: 'all' })
            if (r.ok) toast(r.body.problem ? `${r.body.approved} freigegeben, dann: ${r.body.problem}` : `${r.body.approved} Wünsche freigegeben`, r.body.problem ? 'info' : 'ok')
            again()
          },
          false,
        )
  }

  /* ---------- Für die Suche freigegeben ---------- */

  const poolView = pager('vorrat')
  async function pageReleases(main) {
    const d = await load()
    const again = () => pageReleases(main)
    const pool = [...d.pool].sort((a, b) => a.name.localeCompare(b.name, 'de', { numeric: true }))
    main.innerHTML = `<p class="page-intro">Was das Kind in der Suche am Display finden und selbst auf die Startseite holen darf, und was es schon geholt hat.</p>
      ${pool.length + d.kid.length > 5 ? card('', controls(poolView, 'Im Vorrat suchen')) : ''}
      ${card(
        'Vorrat der Suche',
        `<p class="help">${d.settings.pool ? 'Hinzufügen: Bibliothek › Hinzufügen › Spotify oder Podcast › „Nur in der Suche“. ' : ''}Nichts davon steht auf der Startseite. Freigegebene Wünsche kommen auch hierher.</p><div id="rows-pool"></div>
        ${pool.length ? `<div class="btns"><button class="btn danger" id="p-clear">Alle Freigaben löschen</button></div>` : ''}`,
      )}
      ${d.kid.length ? card('Vom Kind auf die Startseite geholt', `<p class="help">Das Kind kann diese am Display wieder entfernen, du hier. Was im Vorrat ist, bleibt dort – das Kind kann es wieder holen.</p><div id="rows-kid"></div>`) : ''}`
    const draw = () => {
      const albums = (p) => (p.art !== 'artist' ? '' : p.albums == null ? 'Alben werden im Hintergrund geladen' : `${p.albums} Alben`)
      drawList(main, poolView, 'pool', pool, 'Noch leer.', (p) => row(p, [KIND[p.art], p.artist, albums(p), p.there ? 'steht auf der Startseite' : ''], `<button class="btn" data-p-del="${esc(p.id)}">Entfernen</button>`), draw)
      drawList(main, poolView, 'kid', d.kid, '', (o) => row(o, [KIND[o.art], o.artist, TAB[o.category], date(o.at)], `<button class="btn" data-k-del="${esc(o.ident)}">Entfernen</button>`), draw)
      for (const b of $$('[data-p-del]', main))
        b.onclick = async () => {
          b.disabled = true
          await post('vorrat', { action: 'remove', id: b.dataset.pDel }, 'Aus der Suche entfernt')
          again()
        }
      for (const b of $$('[data-k-del]', main))
        b.onclick = () => {
          const o = d.kid.find((x) => x.ident === b.dataset.kDel)
          confirmSheet(`„${o.name}“ entfernen?`, 'Der Eintrag verschwindet von der Startseite der Box. Ist er im Vorrat, kann das Kind ihn über die Suche wieder holen.', 'Entfernen', async () => {
            await post('vorrat', { action: 'removeown', ident: o.ident }, `Von der Startseite entfernt: ${o.name}`)
            again()
          })
        }
    }
    draw()
    wireControls(main, poolView, draw)
    const clear = $('#p-clear', main)
    if (clear)
      clear.onclick = () =>
        confirmSheet('Alle Freigaben löschen?', `${pool.length} Einträge verschwinden aus der Suche am Display. Was das Kind schon auf die Startseite geholt hat, bleibt dort.`, 'Alle löschen', async () => {
          await post('vorrat', { action: 'clear' }, 'Alle Freigaben gelöscht')
          again()
        })
  }

  /* ---------- Schalter ---------- */

  async function connect() {
    const r = await api('/api/spotify/konto/start', { method: 'POST', body: { host: location.host } })
    if (!r.ok) return toast(errText(r), 'info')
    sessionStorage.setItem('spWohin', 'suche')
    location.href = r.body.url
  }

  async function pageSearch(main) {
    const d = await load()
    const s = d.settings
    const again = () => pageSearch(main)
    const lists = s.playlists && s.playlist_create
    const sw = (key, label, help, off = false) => `<div class="row"><span class="lbl"><b>${esc(label)}</b><small>${esc(help)}</small></span><label class="switch"><input type="checkbox" data-s="${key}" ${s[key] ? 'checked' : ''} ${off ? 'disabled' : ''} aria-label="${esc(label)}"><span></span></label></div>`
    const spotifyOff = !s.display
    main.innerHTML =
      card(
        'Suche',
        sw('display', 'Suche auf dem Display', 'Eine Lupe oben links auf der Startseite öffnet eine Suche mit Bildschirmtastatur. Gesucht wird in der Bibliothek der Box – in den Reitern, die sichtbar sind – und im Vorrat.') +
          sw('pool', '„Nur in der Suche“ in der App', 'Zeigt beim Hinzufügen den Knopf „Nur in der Suche“. Aus: ausgeblendet, der Vorrat bleibt erhalten – die Suche am Display findet ihn weiter, solange sie an ist.') +
          `<div class="btns"><button class="btn" data-go="wuensche">Wünsche</button><button class="btn" data-go="freigaben">Für die Suche freigegeben</button></div>`,
      ) +
      card(
        'Spotify',
        (d.keys ? '' : note('Dafür braucht die Box zuerst die Spotify-Suche: Bibliothek › Spotify einrichten › Suchen.', true)) +
          sw('wishes', 'Wünsche aus Spotify', 'In der Suche am Display sucht eine Kachel „Bei Spotify suchen“ nach Alben, Künstlern und Podcasts. Das Kind kann sich etwas wünschen und den Reiter wählen; du gibst es hier frei (Bibliothek › Wünsche). Spotify wird erst beim Tippen auf die Kachel gefragt, jeweils 10 Treffer, weitere erst beim Weiterblättern; jede Seite merkt sich die Box einen Tag.', spotifyOff) +
          sw('tracks', 'Einzelne Songs aus Spotify', 'Die Spotify-Suche am Display findet auch einzelne Songs (Songs mit anstößigem Text nie). Kann das Kind den Song schon hören, legt es ihn gleich in eine seiner Playlists auf der Startseite; sonst wünscht es ihn sich für eine davon. Braucht „Wünsche aus Spotify“.', spotifyOff || !s.wishes) +
          sw('playlists', 'Playlists in der Suche', 'Eine Kachel „Playlists“ zeigt die Playlists, die du für die Suche freigegeben hast (Hinzufügen › Meine Playlists › „Nur in der Suche“). Das Kind hört sie an und holt sie selbst auf die Startseite. Songs kommen nur in Playlists, die dem Konto der Box selbst gehören.', spotifyOff) +
          sw('playlist_create', 'Kind darf Playlists anlegen', 'Hinter der Kachel „Playlists“ legt das Kind mit „Neue Playlist“ eine eigene, private Playlist im Spotify-Konto der Box an und holt sie unter einen Reiter seiner Wahl.', spotifyOff || !s.playlists) +
          (lists
            ? sw('playlist_delete', 'Kind darf eigene Playlists löschen', 'Nur Playlists, die das Kind am Display selbst angelegt hat: Unter „Einträge verwalten“ gibt es dann „Ganz löschen“ (einmal nachgefragt). Aus: Das Kind kann sie nur von der Startseite nehmen.', spotifyOff) +
              `<div class="field"><label for="s-day">Neue Playlists pro Tag</label><select class="input" id="s-day">${Array.from({ length: 20 }, (_, i) => `<option ${i + 1 === s.playlists_per_day ? 'selected' : ''}>${i + 1}</option>`).join('')}</select></div>`
            : '') +
          (d.missing || ((s.tracks || s.playlists) && d.keys && !d.konto)
            ? note(d.konto ? 'Spotify einmal neu verbinden: Für neue Playlists und Songs braucht die Box das Recht, private Playlists zu ändern. Bis dahin bleiben „Neue Playlist“ und die Songs am Display aus.' : 'Für Playlists und Songs muss das Spotify-Konto der Box einmal verbunden sein.', true) +
              `<div class="btns">${d.konto ? '<button class="btn primary" id="s-connect">Spotify neu verbinden</button>' : '<button class="btn primary" data-go="spotify">Spotify verbinden</button>'}</div>`
            : ''),
      ) +
      card(
        'Podcasts und Radio',
        sw('podcasts', 'Podcasts für Kinder', 'Eine Kachel „Podcasts“ sucht nur in den Rubriken für Kinder (Apples Podcast-Verzeichnis und ARD Audiothek). Was das Kind findet, holt es ohne deine Freigabe selbst auf die Startseite.', spotifyOff) +
          sw('radio', 'Radio für Kinder', 'Eine Kachel „Radio“ sucht nur Sender, die als Kinderradio eingetragen sind (radio-browser.info). Was das Kind findet, holt es ohne deine Freigabe selbst auf die Startseite.', spotifyOff),
      ) +
      card(
        'Startseite',
        sw('sort_start', 'Kind darf die Startseite sortieren', 'Lange auf ein Cover drücken, dann mit den Pfeilen an seinen Platz schieben. „A–Z“ sortiert wieder alphabetisch. Neues kommt nach vorne.'),
      ) +
      card(
        'Hintergrund-Abfragen',
        `<div class="field"><label for="s-bg">Sekunden zwischen Spotify-Anfragen</label><select class="input" id="s-bg">${[5, 10, 15, 20, 30, 45, 60, 90, 120].map((n) => `<option value="${n}" ${n === s.background_seconds ? 'selected' : ''}>${n} s</option>`).join('')}</select></div>
        <p class="help">So lange wartet die Box zwischen zwei Anfragen, wenn sie im Hintergrund viele Seiten holt – z. B. alle Alben eines freigegebenen Künstlers. Mehr Sekunden: Freigegebene Künstler sind später vollständig, die Box ist aber vor Sperren durch Spotify sicherer.</p>
        ${d.blocked ? note('Spotify macht gerade Pause: zu viele Anfragen. Die Box versucht es von selbst wieder.', true) : ''}`,
      )
    const save = async (change) => {
      const r = await post('settings', { ...s, ...change }, 'Gespeichert')
      const need = r.ok && r.body.missing && ['tracks', 'playlist_create', 'playlist_delete'].some((k) => change[k])
      await again()
      if (need) confirmSheet('Recht bei Spotify fehlt', 'Für neue Playlists und einzelne Songs braucht die Box das Recht, private Playlists im Spotify-Konto zu ändern. Jetzt bei Spotify neu anmelden (mit dem Konto der Box)?', 'Bei Spotify anmelden', connect, false)
    }
    for (const el of $$('[data-s]', main)) el.onchange = () => save({ [el.dataset.s]: el.checked })
    for (const [id, key] of [['#s-day', 'playlists_per_day'], ['#s-bg', 'background_seconds']]) {
      const el = $(id, main)
      if (el) el.onchange = () => save({ [key]: Number(el.value) })
    }
    for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
    const c = $('#s-connect', main)
    if (c) c.onclick = connect
  }

  /* ---------- Hinzufügen: „Nur in der Suche“, „Meine Playlists“ ---------- */

  // Knopf unter einem Treffer; h: { title, artist, cover, source }
  const canRelease = (source) => ['spotify', 'podcast', 'ard'].includes(source?.kind)
  async function releaseButton(el, h) {
    const d = await load().catch(() => null)
    if (!el || !d?.settings.pool || !canRelease(h.source)) return
    el.innerHTML = `<button class="btn" type="button">${icon('search', 18)}Nur in der Suche</button>`
    const b = $('button', el)
    b.onclick = async () => {
      b.disabled = true
      const r = await post('vorrat', { action: 'add', title: h.title, artist: h.artist || '', cover: h.cover || '', source: h.source })
      if (!r.ok) return (b.disabled = false)
      toast(r.body.already ? 'Ist schon freigegeben' : 'Freigegeben: Das Kind findet es in der Suche am Display')
      b.innerHTML = `${icon('check', 18)}In der Suche`
    }
  }

  async function myPlaylists() {
    const r = await api('/api/suche/playlists')
    if (!r.ok) return { error: errText(r) }
    return { hits: r.body.playlists.map((p) => ({ title: p.name, sub: 'Playlist', cover: p.cover, category: 'music', source: { kind: 'spotify', uri: `spotify:playlist:${p.key}` } })) }
  }

  return { pageWishes, pageReleases, pageSearch, releaseButton, myPlaylists }
}
