// Weitere Seiten der Eltern-Seite, Aufbau und Texte wie im Fork: Sprachausgabe, Ansicht, Texte auf dem Display,
// Display live, Passwort & Anmeldung, Protokolle, Rechtliches und die Suche in den Einstellungen.
// app.js gibt seine Bausteine hinein.
import { icon } from './icons.js'

const mb = (n) => `${Math.round(n / 1e6)} MB`

export function mehrPages({ $, $$, esc, api, errText, toast, card, note, confirmSheet, openSheet, go, every, loadSettings, saveSettings, currentId, pages, app }) {
  // Zeile mit Schalter
  const sw = (id, label, help, on, off = false) =>
    `<div class="row"><span class="lbl"><b>${esc(label)}</b>${help ? `<small>${esc(help)}</small>` : ''}</span><label class="switch"><input type="checkbox" id="${id}" ${on ? 'checked' : ''} ${off ? 'disabled' : ''} aria-label="${esc(label)}"><span></span></label></div>`
  // Auswahl nebeneinander
  const seg = (id, options, value) =>
    `<div class="seg" id="${id}">${options.map(([v, l]) => `<button type="button" data-v="${esc(v)}" aria-pressed="${String(v) === String(value)}">${esc(l)}</button>`).join('')}</div>`
  const onSeg = (root, id, fn) => {
    for (const b of $$(`#${id} button`, root))
      b.onclick = () => {
        if (b.getAttribute('aria-pressed') === 'true') return
        for (const x of $$(`#${id} button`, root)) x.setAttribute('aria-pressed', String(x === b))
        fn(b.dataset.v)
      }
  }
  const links = (main) => {
    for (const el of $$('[data-go]', main)) el.onclick = () => go(el.dataset.go)
  }

  /* ---------- Sprachausgabe ---------- */

  const MUSIC_HELP = {
    duck: 'Die Musik wird leiser, solange der Name gesprochen wird.',
    pause: 'Die Musik hält an und läuft danach weiter.',
    over: 'Die Musik läuft in gleicher Lautstärke weiter.',
  }

  async function pageSpeech(main) {
    const [st, r] = await Promise.all([loadSettings(), api('/api/speech')])
    if (!r.ok) throw new Error(errText(r))
    const info = r.body
    const s = st.speech
    const again = () => currentId() === 'sprachausgabe' && pageSpeech(main)
    const save = async (change) => {
      const saved = await saveSettings({ speech: { ...s, ...change } })
      if (saved) Object.assign(s, saved.speech)
      return saved
    }
    const own = info.voices.find((v) => v.key === s.voice && v.installed)
    const name = (v) => `${v.name} (${v.quality})`
    const job = info.job?.running ? info.job : null
    const row = (v) => {
      const right =
        job?.voice === v.key
          ? `<span class="chip" id="v-job">lädt … ${Math.round((job.done / job.total) * 100)} %</span>`
          : v.installed
            ? `${v.key === s.voice ? '<span class="chip ok">aktiv</span>' : `<button class="btn sm" data-use="${esc(v.key)}">Verwenden</button>`}<button class="btn danger sm" data-rm="${esc(v.key)}">Löschen</button>`
            : `<button class="btn sm" data-load="${esc(v.key)}" ${job ? 'disabled' : ''}>Laden</button>`
      return `<div class="entry"><span class="lbl"><b>${esc(v.name)}</b><small>Qualität ${esc(v.quality)} · ${mb(v.size)}</small></span>${right}</div>`
    }
    const text = (id, value, standard, hint) =>
      `<div class="field"><label for="${id}">Text</label><div class="field-pick"><input class="input" id="${id}" maxlength="300" value="${esc(value)}" placeholder="${esc(standard)}"><button type="button" class="btn" data-try="${id}">${icon('vol', 16)}Probe</button></div><small>${esc(hint)}Leer: der graue Text.</small></div>`
    const voices = [['', 'Eingebaute Stimme'], ...info.voices.filter((v) => v.installed).map((v) => [v.key, name(v)])]
    main.innerHTML =
      card(
        'Stimme',
        sw('sp-on', 'Die Box spricht', 'Ansagen, Durchsagen und vorgelesene Namen. Aus: Die Box bleibt stumm.', s.on) +
          `<div class="status-line"><span>${s.on ? (own ? `Die Box spricht mit <b>${esc(own.name)}</b> – ohne Internet.` : 'Die Box spricht mit der eingebauten Stimme. Natürlicher klingen die Stimmen unten.') : 'Die Box spricht nicht.'}</span></div>`,
      ) +
      card(
        'Stimmen',
        `<p class="help">Natürliche Stimmen von Piper. Jede wird einmal aus dem Internet geladen, danach spricht die Box ohne Internet: Was sie sagt, bleibt auf der Box.</p>
        <div class="rows"><div class="entry"><span class="lbl"><b>Eingebaut</b><small>immer da, klingt nach Computer</small></span>${own ? '<button class="btn sm" data-use="">Verwenden</button>' : '<span class="chip ok">aktiv</span>'}</div>${info.voices.map(row).join('')}</div>
        ${info.job?.error ? note(esc(info.job.error), true) : ''}
        <div class="field"><label for="sp-try">Probe auf der Box</label><textarea class="input say" id="sp-try" rows="2" maxlength="300">Hallo! Ich bin deine Musikbox.</textarea></div>
        <div class="field-pick"><select class="input" id="sp-try-voice" aria-label="Stimme">${voices.map(([v, l]) => `<option value="${esc(v)}" ${v === (own ? s.voice : '') ? 'selected' : ''}>${esc(l)}</option>`).join('')}</select><button class="btn primary" id="sp-try-go">${icon('vol', 16)}Anhören</button></div>`,
      ) +
      card(
        'Automatische Ansagen',
        `<p class="help">Die Box sagt selbst etwas, während etwas läuft.</p>
        ${sw('sp-rest', 'Restzeit ansagen', 'Bevor die Spielzeit für heute endet.', s.rest)}
        <div class="dep" data-dep="sp-rest" ${s.rest ? '' : 'hidden'}><div class="field"><label>Wie lange vorher</label>${seg('sp-rest-min', [2, 5, 10, 15].map((m) => [m, `${m} min`]), s.rest_minutes)}</div>
          ${text('text_rest', s.text_rest, info.standard.rest, '{min} setzt die Box ein. ')}</div>
        ${sw('sp-bed', 'Ruhezeit ansagen', 'Wenn eine Ruhezeit beginnt, z. B. die Schlafenszeit.', s.bedtime)}
        <div class="dep" data-dep="sp-bed" ${s.bedtime ? '' : 'hidden'}>${text('text_bedtime', s.text_bedtime, info.standard.bedtime, '{name} ist der Name der Ruhezeit. ')}</div>
        ${sw('sp-sleep', 'Ende des Schlaftimers ansagen', 'Eine Minute, bevor der Schlaftimer die Box ausschaltet.', s.sleep_end)}
        <div class="dep" data-dep="sp-sleep" ${s.sleep_end ? '' : 'hidden'}>${text('text_sleep', s.text_sleep, info.standard.sleep, '')}</div>
        <div class="field"><label>Lautstärke der Ansagen</label>${seg('sp-level', [[40, 'Leise'], [70, 'Mittel'], [100, 'Wie die Musik']], s.level)}<small>Nie lauter, als die Box gerade ist (Hörschutz).</small></div>`,
      ) +
      card(
        'Eltern-Durchsagen',
        `<p class="help">Vom Handy etwas auf der Box sagen lassen: über „Durchsage“ auf der Startseite.</p>
        ${sw('sp-parents', 'Durchsagen erlauben', '', s.parents)}
        <div class="rows">${s.templates.map((t, i) => `<div class="entry"><span class="lbl"><b>${esc(t)}</b></span><button class="btn primary sm" data-say="${i}">Jetzt</button><button class="btn sm" data-tpl-rm="${i}">Entfernen</button></div>`).join('')}</div>
        <div class="field-pick"><input class="input" id="sp-tpl" maxlength="300" placeholder="Neue Vorlage, z. B. „Oma ist da!“" aria-label="Neue Vorlage"><button class="btn" id="sp-tpl-add">${icon('plus', 16)}Hinzufügen</button></div>
        ${sw('sp-gong', 'Gong vorher', 'Ein kurzer Ton, damit das Kind aufhorcht.', s.gong)}
        ${sw('sp-pause', 'Wiedergabe anhalten und danach weiter', 'Sonst wird die Musik während der Durchsage nur leiser.', s.announce_pause)}`,
      ) +
      card(
        'Vorgelesene Namen',
        `${sw('sp-auto', 'Namen vorlesen, wenn das Cover stehen bleibt', st.display.stage ? 'Beim Wischen, sobald ein Cover in der Mitte stehen bleibt.' : 'Nur mit der Bühne – die ist gerade aus (Einstellungen › Ansicht).', st.display.auto_read)}
        <div class="field"><label>Musik währenddessen</label>${seg('sp-names', [['duck', 'Leiser'], ['pause', 'Anhalten'], ['over', 'Unverändert']], s.names_music)}<small id="sp-names-help">${esc(MUSIC_HELP[s.names_music])}</small></div>`,
      )
    const speak = async (words, voice) => {
      const res = await api('/api/speech', { method: 'POST', body: { action: 'try', text: words, ...(voice === undefined ? {} : { voice }) } })
      toast(res.ok ? 'Die Box spricht …' : errText(res), res.ok ? 'ok' : 'info')
    }
    $('#sp-on', main).onchange = async (e) => (await save({ on: e.target.checked }), again())
    for (const [id, key] of [['sp-rest', 'rest'], ['sp-bed', 'bedtime'], ['sp-sleep', 'sleep_end'], ['sp-parents', 'parents'], ['sp-gong', 'gong'], ['sp-pause', 'announce_pause']])
      $(`#${id}`, main).onchange = async (e) => {
        const on = e.target.checked
        const dep = $(`[data-dep="${id}"]`, main)
        if (dep) dep.hidden = !on
        await save({ [key]: on })
      }
    onSeg(main, 'sp-rest-min', (v) => save({ rest_minutes: Number(v) }))
    onSeg(main, 'sp-level', (v) => save({ level: Number(v) }))
    onSeg(main, 'sp-names', (v) => {
      $('#sp-names-help', main).textContent = MUSIC_HELP[v]
      save({ names_music: v })
    })
    $('#sp-auto', main).onchange = (e) => saveSettings({ display: { ...st.display, auto_read: e.target.checked } })
    for (const key of ['text_rest', 'text_bedtime', 'text_sleep']) $(`#${key}`, main).onchange = (e) => save({ [key]: e.target.value })
    for (const b of $$('[data-try]', main))
      b.onclick = () => {
        const el = $(`#${b.dataset.try}`, main)
        speak((el.value || el.placeholder).replace('{min}', '5').replace('{name}', 'Schlafenszeit'))
      }
    $('#sp-try-go', main).onclick = () => speak($('#sp-try', main).value, $('#sp-try-voice', main).value)
    for (const b of $$('[data-say]', main))
      b.onclick = async () => {
        const res = await api('/api/announce', { method: 'POST', body: { text: s.templates[Number(b.dataset.say)] } })
        toast(res.ok ? 'Die Box sagt es gleich' : errText(res), res.ok ? 'ok' : 'info')
      }
    for (const b of $$('[data-tpl-rm]', main)) b.onclick = async () => (await save({ templates: s.templates.filter((_, i) => i !== Number(b.dataset.tplRm)) }), again())
    $('#sp-tpl-add', main).onclick = async () => {
      const v = $('#sp-tpl', main).value.trim()
      if (!v) return
      if (s.templates.length >= 20) return toast('Höchstens 20 Vorlagen.', 'info')
      await save({ templates: [...s.templates, v] })
      again()
    }
    for (const b of $$('[data-use]', main)) b.onclick = async () => (await save({ voice: b.dataset.use }), again())
    for (const b of $$('[data-load]', main))
      b.onclick = async () => {
        const res = await api('/api/speech', { method: 'POST', body: { action: 'load', voice: b.dataset.load } })
        if (!res.ok) return toast(errText(res), 'info')
        toast('Die Stimme wird geladen …')
        again()
      }
    for (const b of $$('[data-rm]', main))
      b.onclick = () => {
        const v = info.voices.find((x) => x.key === b.dataset.rm)
        confirmSheet('Stimme löschen', `„${v.name}“ von der Box löschen? Sie lässt sich jederzeit neu laden.`, 'Löschen', async () => {
          if (s.voice === v.key) await save({ voice: '' })
          const res = await api('/api/speech', { method: 'POST', body: { action: 'remove', voice: v.key } })
          if (!res.ok) toast(errText(res), 'info')
          again()
        })
      }
    // Fortschritt: nur die Zahl; ist die Stimme da, die Seite neu (die erste geladene gleich verwenden)
    if (job && !main.dataset.poll) {
      main.dataset.poll = '1'
      const first = !own
      const t = setInterval(async () => {
        if (currentId() !== 'sprachausgabe') return stop()
        const now = (await api('/api/speech')).body?.job
        const chip = $('#v-job', main)
        if (now?.running) {
          if (chip) chip.textContent = `lädt … ${Math.round((now.done / now.total) * 100)} %`
          return
        }
        stop()
        if (now && !now.error && first) await save({ voice: now.voice })
        again()
      }, 1000)
      const stop = () => {
        clearInterval(t)
        delete main.dataset.poll
      }
    }
  }

  /* ---------- Ansicht ---------- */

  async function pageView(main) {
    const st = await loadSettings()
    const d = st.display
    const save = async (change) => {
      const saved = await saveSettings({ display: { ...d, ...change } })
      if (saved) Object.assign(d, saved.display)
    }
    main.innerHTML =
      card(
        'Startseite',
        sw('vw-stage', 'Cover-Flow-Ansicht (Bühne)', 'Ein großes Cover in der Mitte, die anderen kleiner daneben. Aus: drei gleich große Cover nebeneinander.', d.stage) +
          `<div class="field"><label>Scrollleiste unter den Covern</label>${seg('vw-bar', [['standard', 'Standard'], ['full', 'Breit'], ['hide', 'Keine']], d.scrollbar)}<small>Breit: über die ganze Seite und dicker, leichter zu treffen.</small></div>`,
      ) +
      card(
        'Farb-Themes',
        `<p class="help">Gilt für die einfarbigen Themes (Blau, Schokolade, Mint …), nicht für die mit Bild.</p>
        ${sw('vw-band', 'Band hinter der Kopfzeile', 'Aus: Die Zeichen oben stehen direkt auf dem Hintergrund.', d.header_band)}
        ${sw('vw-panel', 'Fläche hinter den Knöpfen im Player', '', d.player_panel)}`,
      ) +
      card('', `<div class="btns"><button class="btn" data-go="aussehen">${icon('pal', 18)}Theme wählen</button><button class="btn" data-go="sprachausgabe">${icon('vol', 18)}Namen vorlesen</button><button class="btn" data-go="displaylive">${icon('eye', 18)}Display ansehen</button></div>`)
    links(main)
    for (const [id, key] of [['vw-stage', 'stage'], ['vw-band', 'header_band'], ['vw-panel', 'player_panel']]) $(`#${id}`, main).onchange = (e) => save({ [key]: e.target.checked })
    onSeg(main, 'vw-bar', (v) => save({ scrollbar: v }))
  }

  /* ---------- Texte auf dem Display ---------- */

  const TEXTS = {
    blocked: ['Limit erreicht', [['blocked_heading', 'Überschrift'], ['blocked_sub', 'Text darunter']]],
    quiet: ['Ruhezeit', [['quiet_sub', 'Text darunter']]],
    parents: ['QR-Code für Eltern', [['parents_title', 'Titel'], ['parents_hint', 'Hinweis'], ['parents_countdown', 'Countdown ({s} = Sekunden)'], ['parents_close', 'Knopf „Schließen“']]],
  }
  let textScreen = 'blocked'

  async function pageTexts(main) {
    const [st, r] = await Promise.all([loadSettings(), api('/api/speech')])
    if (!r.ok) throw new Error(errText(r))
    const standard = r.body.displayTexts
    const own = { ...st.display.texts }
    const draw = () => {
      main.innerHTML = card(
        'Texte',
        `<p class="help">Was das Kind sieht, wenn die Spielzeit aufgebraucht ist oder eine Ruhezeit läuft, dazu der QR-Code für Eltern. Leer: der graue Text.</p>
        ${seg('dt-seg', Object.entries(TEXTS).map(([k, [l]]) => [k, l]), textScreen)}
        <div class="dt-preview" id="dt-preview" aria-label="Vorschau"></div>
        ${TEXTS[textScreen][1].map(([key, label]) => `<div class="field"><label for="dt-${key}">${esc(label)}</label><input class="input" id="dt-${key}" data-dt="${key}" maxlength="120" value="${esc(own[key])}" placeholder="${esc(standard[key])}"></div>`).join('')}
        ${textScreen === 'quiet' ? '<p class="help">Die Überschrift ist der Name der Ruhezeit (Spielzeit › Ruhezeiten), z. B. „Hausaufgaben“ oder „Gute Nacht“.</p>' : ''}
        <div class="btns"><button class="btn primary" id="dt-save">Texte speichern</button></div>`,
      )
      const t = (k) => esc(own[k].trim() || standard[k])
      const preview = () => {
        $('#dt-preview', main).innerHTML =
          textScreen === 'parents'
            ? `<b>${t('parents_title')}</b><span class="dt-qr">${icon('grid', 44)}</span><span>${t('parents_hint')}</span><small>${t('parents_countdown').replace('{s}', '90')}</small><span class="dt-btn">${t('parents_close')}</span>`
            : `<span class="dt-moon">${icon(textScreen === 'quiet' ? 'moon' : 'time', 40)}</span><b>${textScreen === 'quiet' ? 'Gute Nacht' : t('blocked_heading')}</b><span>${t(textScreen === 'quiet' ? 'quiet_sub' : 'blocked_sub')}</span>`
      }
      preview()
      onSeg(main, 'dt-seg', (v) => {
        textScreen = v
        draw()
      })
      for (const el of $$('[data-dt]', main))
        el.oninput = () => {
          own[el.dataset.dt] = el.value
          preview()
        }
      $('#dt-save', main).onclick = () => saveSettings({ display: { ...st.display, texts: own } })
    }
    draw()
  }

  /* ---------- Display live ---------- */

  async function pageLive(main) {
    main.innerHTML = card(
      'Aktuelles Bild',
      `<p class="help">So sieht das Display gerade aus. Aktualisiert sich alle 5 Sekunden, solange die Seite offen ist.</p>
      <div class="live-shot"><img id="lv-img" alt="Bild des Displays" hidden></div><p class="help" id="lv-note">Lade …</p>
      <div class="btns"><button class="btn" id="lv-refresh">${icon('sync', 18)}Aktualisieren</button></div>`,
    )
    const shot = async () => {
      const url = `/api/display/bild?t=${Date.now()}`
      const res = await fetch(url, { credentials: 'same-origin' }).catch(() => null)
      const img = $('#lv-img', main)
      if (!img) return
      if (!res?.ok) {
        const body = await res?.json().catch(() => null)
        img.hidden = true
        $('#lv-note', main).textContent = body?.error || 'Das Bild ließ sich nicht holen.'
        return
      }
      // (die Sicherheitsregeln der Seite erlauben Bilder nur von der Box oder als data:)
      const reader = new FileReader()
      reader.onload = () => {
        img.src = reader.result
        img.hidden = false
        $('#lv-note', main).textContent = `Stand ${new Date().toLocaleTimeString('de-DE')}`
      }
      reader.readAsDataURL(await res.blob())
    }
    $('#lv-refresh', main).onclick = shot
    shot()
    every(5000, () => document.visibilityState === 'visible' && shot())
  }

  /* ---------- Passwort & Anmeldung ---------- */

  const ago = (secs) => {
    const min = Math.round((Date.now() / 1000 - secs) / 60)
    if (min < 2) return 'gerade eben'
    if (min < 60) return `vor ${min} min`
    if (min < 24 * 60) return `vor ${Math.round(min / 60)} h`
    if (min < 48 * 60) return 'gestern'
    return `am ${new Date(secs * 1000).toLocaleDateString('de-DE', { day: 'numeric', month: 'numeric' })}`
  }

  async function pageSecurity(main) {
    const r = await api('/api/sessions')
    if (!r.ok) throw new Error(errText(r))
    const d = r.body
    app.hasPassword = d.hasPassword
    const again = () => pageSecurity(main)
    main.innerHTML =
      card(
        'Passwort',
        `<p class="help">Ohne Passwort meldest du dich mit dem QR-Code am Display an (lange auf das WLAN-Zeichen drücken › „Eltern-WebApp“). Mit Passwort geht es auch am PC ohne Kamera.</p>
        <div class="field"><label for="pw1">${d.hasPassword ? 'Neues Passwort' : 'Passwort (mindestens 6 Zeichen)'}</label><input class="input" id="pw1" type="password" autocomplete="new-password" maxlength="200"></div>
        <div class="field"><label for="pw2">Noch einmal</label><input class="input" id="pw2" type="password" autocomplete="new-password" maxlength="200"></div>
        <div class="btns"><button class="btn primary" id="pw-save">${d.hasPassword ? 'Passwort ändern' : 'Passwort festlegen'}</button>${d.hasPassword ? '<button class="btn danger" id="pw-del">Passwort entfernen</button>' : ''}</div>
        <p class="help">Ein geändertes Passwort meldet alle anderen Geräte ab. Vergessen? Mit dem QR-Code am Display hereinkommen und hier ein neues festlegen.</p>`,
      ) +
      card(
        'Anmeldung',
        `${sw('sec-login', 'Anmeldung verlangen', 'Der QR-Code am Display geht immer.', d.loginRequired)}
        ${d.loginRequired ? '' : note('Jeder im Heimnetz kann die Eltern-Seite ohne Anmeldung bedienen.', true)}`,
      ) +
      card(
        'Angemeldete Geräte',
        `<p class="help">Handys und PCs bleiben 180 Tage angemeldet.</p>
        <div class="rows">${d.devices
          .map(
            (x) => `<div class="entry"><span class="avatar">${icon(/iPhone|iPad|Android/.test(x.device) ? 'mobile' : 'display', 18)}</span><span class="lbl"><b>${esc(x.device || 'Unbekanntes Gerät')}</b><small>zuletzt ${esc(ago(x.last_used))}</small></span>${
              x.current ? '<span class="chip ok">dieses Gerät</span>' : `<button class="btn sm" data-out="${esc(x.id)}">Abmelden</button>`
            }</div>`,
          )
          .join('')}</div>
        <div class="btns"><button class="btn danger" id="others">Alle anderen abmelden</button></div>`,
      )
    $('#pw-save', main).onclick = async () => {
      const a = $('#pw1', main).value
      if (a.length < 6) return toast('Mindestens 6 Zeichen', 'info')
      if (a !== $('#pw2', main).value) return toast('Die beiden Passwörter sind verschieden.', 'info')
      const res = await api('/api/password', { method: 'POST', body: { password: a } })
      if (!res.ok) return toast(errText(res), 'info')
      toast('Passwort gespeichert')
      again()
    }
    $('#pw-del', main)?.addEventListener('click', () =>
      confirmSheet('Passwort entfernen', 'Danach geht die Anmeldung nur noch mit dem QR-Code am Display.', 'Entfernen', async () => {
        const res = await api('/api/password', { method: 'POST', body: { password: '' } })
        if (res.ok) toast('Passwort entfernt')
        again()
      }),
    )
    for (const b of $$('[data-out]', main))
      b.onclick = async () => {
        const res = await api('/api/sessions', { method: 'POST', body: { id: b.dataset.out } })
        toast(res.ok ? 'Abgemeldet' : errText(res), res.ok ? 'ok' : 'info')
        again()
      }
    $('#others', main).onclick = async () => {
      const res = await api('/api/logout-others', { method: 'POST' })
      if (res.ok) toast('Alle anderen Geräte sind abgemeldet')
      again()
    }
    const required = async (on) => {
      const res = await api('/api/login-required', { method: 'POST', body: { required: on, confirmed: !on } })
      if (!res.ok) toast(errText(res), 'info')
      else toast(on ? 'Anmeldung eingeschaltet' : 'Anmeldung ausgeschaltet')
      again()
    }
    $('#sec-login', main).onchange = (e) => {
      if (e.target.checked) return required(true)
      // (erst nach „Verstanden“; ohne Bestätigung bleibt der Schalter an)
      e.target.checked = true
      openSheet(
        `<h2>Anmeldung ausschalten?</h2>
        ${note('Ohne Anmeldung kann jeder im Heimnetz die Box einstellen – auch Gäste im WLAN und Geräte, die du nicht kennst: Inhalte löschen, die Spielzeit ändern, die Box ausschalten.', true)}
        ${sw('lo-ok', 'Verstanden', 'Ich möchte die Box trotzdem ohne Anmeldung betreiben.', false)}
        <div class="btns"><button class="btn" id="lo-no">Abbrechen</button><button class="btn danger" id="lo-yes" disabled>Ausschalten</button></div>`,
        (sheet, close) => {
          $('#lo-ok', sheet).onchange = (ev) => ($('#lo-yes', sheet).disabled = !ev.target.checked)
          $('#lo-no', sheet).onclick = close
          $('#lo-yes', sheet).onclick = () => {
            close()
            required(false)
          }
        },
      )
    }
  }

  /* ---------- Protokolle ---------- */

  const LOGS = [['box', 'ZePoBox'], ['update', 'Update'], ['wlan', 'WLAN'], ['bluetooth', 'Bluetooth'], ['system', 'System (Kernel)']]
  const logView = { dienst: 'box', suche: '', auto: false }

  async function pageLogs(main) {
    main.innerHTML = card(
      'Protokoll',
      `<div class="rule-times"><div class="field"><label for="lg-sel">Dienst</label><select class="input" id="lg-sel">${LOGS.map(([v, l]) => `<option value="${v}" ${v === logView.dienst ? 'selected' : ''}>${l}</option>`).join('')}</select></div>
        <div class="field"><label for="lg-grep">Suche</label><input class="input" id="lg-grep" type="search" maxlength="100" value="${esc(logView.suche)}" placeholder="z. B. Fehler" autocomplete="off"></div></div>
      <div class="btns"><button class="btn" id="lreload">${icon('sync', 18)}Neu laden</button><button class="btn" id="lg-auto">${logView.auto ? 'Anhalten' : 'Mitlaufen'}</button><button class="btn" id="lg-dl">${icon('download', 18)}Herunterladen</button></div>
      <pre class="input mono log-box" id="lg-view">Lade …</pre>
      ${sw('lg-debug', 'Ausführliches Protokoll', 'Schreibt mehr mit, auch jede Meldung des Spotify-Players. Bis zum nächsten Neustart; nach der Fehlersuche wieder aus.', false)}`,
    )
    let text = ''
    const load = async (end = false) => {
      const q = new URLSearchParams({ dienst: logView.dienst, suche: logView.suche })
      const res = await fetch(`/api/logs?${q}`, { credentials: 'same-origin' }).catch(() => null)
      const view = $('#lg-view', main)
      if (!view) return
      const atEnd = end || view.scrollTop + view.clientHeight >= view.scrollHeight - 20
      text = res?.ok ? await res.text() : 'Das Protokoll ließ sich nicht lesen.'
      view.textContent = text || '(nichts gefunden)'
      $('#lg-debug', main).checked = res?.headers.get('x-ausfuehrlich') === '1'
      if (atEnd) view.scrollTop = view.scrollHeight
    }
    $('#lg-sel', main).onchange = (e) => ((logView.dienst = e.target.value), load(true))
    let wait = 0
    $('#lg-grep', main).oninput = (e) => {
      logView.suche = e.target.value
      clearTimeout(wait)
      wait = setTimeout(() => load(true), 300)
    }
    $('#lreload', main).onclick = () => load(true)
    $('#lg-auto', main).onclick = (e) => {
      logView.auto = !logView.auto
      e.target.textContent = logView.auto ? 'Anhalten' : 'Mitlaufen'
    }
    $('#lg-dl', main).onclick = () => {
      const a = Object.assign(document.createElement('a'), { href: URL.createObjectURL(new Blob([text], { type: 'text/plain' })), download: `zepobox-${logView.dienst}.txt` })
      a.click()
      setTimeout(() => URL.revokeObjectURL(a.href), 1000)
    }
    $('#lg-debug', main).onchange = async (e) => {
      const res = await api('/api/logs', { method: 'POST', body: { an: e.target.checked } })
      toast(res.ok ? (e.target.checked ? 'Ausführliches Protokoll an' : 'Ausführliches Protokoll aus') : errText(res), res.ok ? 'ok' : 'info')
    }
    await load(true)
    every(5000, () => logView.auto && document.visibilityState === 'visible' && load())
  }

  /* ---------- Rechtliches ---------- */

  const SERVICES = [
    ['Spotify', 'Anmeldung, Wiedergabe, Suche, Smart-Sync, Cover', 'https://www.spotify.com/legal/end-user-agreement/'],
    ['ARD Audiothek', 'Suche und Folgen von ARD-Sendungen', 'https://www.ardaudiothek.de/'],
    ['Apple Podcasts', 'Podcast-Suche und Vorschläge', 'https://www.apple.com/legal/internet-services/itunes/'],
    ['radio-browser.info', 'Suche nach Radiosendern', 'https://www.radio-browser.info/'],
    ['Hugging Face', 'Stimmen von Piper (wenn du eine lädst)', 'https://huggingface.co/terms-of-service'],
    ['iTunes und Deezer', 'Cover-Suche', 'https://www.deezer.com/legal/cgu'],
    ['GitHub', 'Updates und das Programm Piper', 'https://docs.github.com/site-policy/github-terms/github-terms-of-service'],
  ]

  async function pageLegal(main) {
    const ext = (href, label) => `<a class="btn sm" href="${esc(href)}" target="_blank" rel="noopener noreferrer">${icon('ext', 16)}${esc(label)}</a>`
    main.innerHTML =
      card(
        'Lizenzen',
        `<p class="help">ZePoBox ist freie Software: eigener Code unter MIT, das Box-Programm mit der Oberfläche Slint unter GPLv3. Aufbau und Aussehen folgen der MuPiBox (MIT, Copyright MuPiBox.de). Schriften Fredoka und Nunito Sans: SIL Open Font License. Spotify-Wiedergabe mit Spotify Soloist (lädt die Box direkt von Spotify). Stimmen: Piper (MIT) und rhasspy/piper-voices.</p>
        <div class="btns">${ext('https://github.com/fetredlwl/ZePoBox', 'Quelltext auf GitHub')}${ext('https://mupibox.de', 'mupibox.de')}</div>`,
      ) +
      card(
        'Datenschutz',
        `<p class="help">Alles, was die Box über ihre Nutzung weiß, bleibt auf ihr: Bibliothek, Einstellungen, Hör-Verlauf und wo Folgen zuletzt gehört wurden. Keine Nutzungsstatistik, keine Werbung.</p>
        <p class="help">Nach außen geht nur, was ein Dienst für seine Aufgabe braucht:</p>
        <ul class="help steps"><li>Spotify: die Anmeldung und was abgespielt, gesucht oder abgeglichen wird.</li>
          <li>Podcasts und Radio: der Abruf der eingetragenen Feeds, Folgen, Cover und Sender.</li>
          <li>Suchen (Apple, ARD, radio-browser.info; Cover: Apple, Deezer und Spotify): der Suchbegriff.</li>
          <li>GitHub: die Frage nach Updates und die Updates selbst; beim ersten Laden einer Stimme das Programm Piper.</li>
          <li>Hugging Face: nur, wenn du eine Stimme lädst. Was die Box sagt, bleibt auf der Box.</li>
          <li>Anonyme Fehlerberichte: nur, wenn eingeschaltet (Einstellungen › Zustand & Fehlerberichte).</li></ul>`,
      ) +
      card('Externe Dienste', `<div class="rows">${SERVICES.map(([n, what, href]) => `<div class="entry"><span class="lbl"><b>${esc(n)}</b><small>${esc(what)}</small></span>${ext(href, 'Ansehen')}</div>`).join('')}</div>`) +
      card('Unabhängigkeit', '<p class="help">ZePoBox ist ein unabhängiges Projekt. Es ist nicht mit Spotify, der ARD, Apple oder anderen hier genannten Anbietern verbunden und wird von ihnen weder unterstützt noch autorisiert. Alle genannten Marken gehören ihren jeweiligen Inhabern.</p>')
  }

  /* ---------- Suche in den Einstellungen ---------- */

  // Was auf den Seiten steht (Wort für die Suche → Seite)
  const FIND = {
    aussehen: 'Theme|Farben|Hintergrund',
    ansicht: 'Cover-Flow|Bühne|Drei Cover nebeneinander|Scrollleiste|Kopfzeile|Player-Fläche',
    texte: 'Limit erreicht|Ruhezeit-Text|QR-Code für Eltern|Countdown',
    display: 'Helligkeit|Abends dunkler|Rubriken ausblenden|Weiterhören: Anzahl der Einträge|Haltezeit Titelliste|Haltezeit Einstellungen|Podcasts weiterhören|Neue Folgen markieren|Hörstand zeigen|Hängenden Titel neu laden',
    displaylive: 'Bild vom Display|Screenshot',
    suche: 'Lupe|Wünsche aus Spotify|Einzelne Songs|Playlists anlegen|Podcasts für Kinder|Radio für Kinder|Startseite sortieren',
    lautstaerke: 'Maximum (Hörschutz)|Beim Start auf festen Wert setzen|Lautstärke beim Einschalten',
    bluetooth: 'Kopfhörer koppeln|Automatisch verbinden',
    sprachausgabe: 'Stimme|Piper|Restzeit ansagen|Ruhezeit ansagen|Ende des Schlaftimers ansagen|Durchsagen und Vorlagen|Gong|Namen vorlesen',
    autoaus: 'Ausschalten nach|Display aus nach|Taster gedrückt halten',
    neustart: 'Neu starten|Ausschalten',
    wlan: 'Netz hinzufügen|Netzname (SSID)|WPS|Gespeicherte Netze|Eingebautes WLAN',
    homeassistant: 'Koppeln|Schlüssel',
    passwort: 'Passwort ändern|Anmeldung verlangen|Angemeldete Geräte|Alle anderen abmelden',
    zustand: 'Temperatur|Unterspannung|SD-Karte|Speicherplatz|Fehlerberichte|Problem melden|Diagnose-Datei',
    ueber: 'Name der Box|Version|IP-Adresse',
    updates: 'Neue Version',
    backup: 'Sichern|Einspielen|Zurücksetzen auf Werkseinstellungen|Bibliothek leeren',
    protokolle: 'Log|Fehlersuche|Ausführliches Protokoll',
    rechtliches: 'Lizenzen|Datenschutz',
    spielzeit: 'Tageslimit|Ruhezeiten|Bonus|Schlaftimer|Tageswechsel',
    verlauf: 'Hör-Verlauf|Meistgehört',
    spotify: 'Spotify-Konto|Client ID|Smart-Sync|Playlist-Präfix|Künstler-Abos|Schlüssel für den Player',
    bibliothek: 'Eigenes Cover|Cover suchen|Reihenfolge der Folgen',
    inhalte: 'Von einer MuPiBox übernehmen|data.json',
    wuensche: 'Wünsche freigeben',
    freigaben: 'Vorrat|Nur in der Suche',
  }
  const plain = (t) => t.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/ß/g, 'ss')

  /** Treffer zu einem Wort: [Seite, Zeile] */
  function find(q) {
    const words = plain(q).split(/\s+/).filter(Boolean)
    if (!words.length) return []
    const hit = (t) => words.every((w) => plain(t).includes(w))
    const out = []
    for (const [id, p] of Object.entries(pages())) {
      if (!p.title || id === 'einrichten') continue
      if (hit(p.title)) out.push([id, ''])
      for (const line of (FIND[id] || '').split('|')) if (line && hit(`${line} ${p.title}`) && hit(line)) out.push([id, line])
    }
    return out.slice(0, 12)
  }

  function wireFind(main) {
    const q = $('#set-q', main)
    const box = $('#set-hits', main)
    const rest = $('#set-all', main)
    q.oninput = () => {
      const hits = find(q.value)
      rest.hidden = !!q.value.trim()
      box.innerHTML = q.value.trim()
        ? card(
            '',
            hits.length
              ? `<div class="navlist">${hits.map(([id, line]) => `<button class="navrow" data-hit="${id}"><span class="tile">${icon(pages()[id].icon || 'gear', 18)}</span><span class="lbl"><b>${esc(line || pages()[id].title)}</b>${line ? `<small>${esc(pages()[id].title)}</small>` : ''}</span><span class="chev">${icon('chevron', 18)}</span></button>`).join('')}</div>`
              : '<p class="help">Nichts gefunden.</p>',
            hits.length ? 'nav-card' : '',
          )
        : ''
      for (const b of $$('[data-hit]', box)) b.onclick = () => go(b.dataset.hit)
    }
  }

  return { pageSpeech, pageView, pageTexts, pageLive, pageSecurity, pageLogs, pageLegal, wireFind, sw, seg, onSeg }
}
