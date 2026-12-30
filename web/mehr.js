// Weitere Seiten der Eltern-App, Aufbau und Texte wie im Fork: Sprachausgabe, Ansicht, Texte auf dem Display,
// Passwort & Anmeldung, Protokolle, Rechtliches und die Suche in den Einstellungen.
// app.js gibt seine Bausteine hinein.
import { icon } from './icons.js'

export function mehrPages({ $, $$, esc, api, errText, toast, card, note, confirmSheet, stehen, openSheet, go, every, loadSettings, saveSettings, currentId, pages, navRow, app, anmelden }) {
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
    const TEXTE = ['text_rest', 'text_bedtime', 'text_sleep', 'text_hint']
    // (neu zeichnen, ohne getippte, noch nicht gespeicherte Sätze zu verlieren)
    const again = async () => {
      if (currentId() !== 'sprachausgabe') return
      const getippt = TEXTE.map((k) => [k, $(`#${k}`, main).value]).filter(([k, v]) => v !== s[k])
      await pageSpeech(main)
      for (const [k, v] of getippt) if ($(`#${k}`, main)) $(`#${k}`, main).value = v
    }
    const save = async (change) => {
      const saved = await saveSettings({ speech: change })
      if (saved) Object.assign(s, saved.speech)
      return saved
    }
    const text = (id, value, standard, hint) =>
      `<div class="field"><label for="${id}">Text</label><input class="input" id="${id}" maxlength="300" value="${esc(value)}" placeholder="${esc(standard)}"><div class="btns"><button type="button" class="btn" data-try="${id}">${icon('vol', 16)}Probe</button><button type="button" class="btn" data-satz="${id}">Speichern</button></div><small>${esc(hint)}Leer lassen: Die Box nimmt ihren eigenen Text.</small></div>`
    main.innerHTML =
      card(
        'Stimme',
        sw('sp-on', 'Die Box spricht', 'Ansagen, Durchsagen und vorgelesene Namen. Aus: Die Box bleibt stumm.', s.on) +
          `<p class="help">Die Box spricht mit der Stimme von <b>Google</b>. Der Text geht dafür einmal an Google; die fertige Ansage bleibt auf der Box. Ohne Internet sagt sie nur, was sie schon einmal gesagt hat.</p>
          <div class="field"><label for="sp-try">Probe auf der Box</label><textarea class="input say" id="sp-try" rows="2" maxlength="300">Hallo! Ich bin deine Musikbox.</textarea></div>
          <div class="btns"><button class="btn primary" id="sp-try-go">${icon('vol', 16)}Anhören</button></div>`,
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
        ${sw('sp-hint', 'Bei einem Hinweis am Display etwas sagen', 'Für Kinder, die noch nicht lesen: Die Box sagt dazu diesen Satz.', s.hint)}
        <div class="dep" data-dep="sp-hint" ${s.hint ? '' : 'hidden'}>${text('text_hint', s.text_hint, info.standard.hint, '')}</div>
        <div class="field"><label>Lautstärke der Ansagen</label>${seg('sp-level', [[40, 'Leise'], [70, 'Mittel'], [100, 'Wie die Musik']], s.level)}<small>Nie lauter, als die Box gerade ist (Hörschutz).</small></div>`,
      ) +
      card(
        'Eltern-Durchsagen',
        `<p class="help">Vom Handy etwas auf der Box sagen lassen: über „Durchsage“ auf der Startseite.</p>
        ${sw('sp-parents', 'Durchsagen erlauben', '', s.parents)}
        <div class="rows">${s.templates.map((t, i) => `<div class="entry"><span class="lbl"><b>${esc(t)}</b></span><button class="btn primary sm" data-say="${i}">Jetzt sagen</button><button class="btn sm" data-tpl-rm="${i}">Entfernen</button></div>`).join('')}</div>
        <div class="field-pick"><input class="input" id="sp-tpl" maxlength="300" placeholder="Neue Vorlage, z. B. „Oma ist da!“" aria-label="Neue Vorlage"><button class="btn" id="sp-tpl-add">${icon('plus', 16)}Hinzufügen</button></div>
        ${sw('sp-gong', 'Gong vorher', 'Ein kurzer Ton, damit das Kind aufhorcht.', s.gong)}
        ${sw('sp-pause', 'Wiedergabe anhalten und danach weiter', 'Sonst wird die Musik während der Durchsage nur leiser.', s.announce_pause)}`,
      ) +
      card(
        'Vorgelesene Namen',
        `${sw('sp-auto', 'Namen vorlesen, wenn das Cover stehen bleibt', st.display.stage ? 'Beim Wischen, sobald ein Cover in der Mitte stehen bleibt.' : 'Nur mit der Bühne – die ist gerade aus (Einstellungen › Startseite & Player).', st.display.auto_read)}
        <div class="field"><label>Musik währenddessen</label>${seg('sp-names', [['duck', 'Leiser'], ['pause', 'Anhalten'], ['over', 'Unverändert']], s.names_music)}<small id="sp-names-help">${esc(MUSIC_HELP[s.names_music])}</small></div>`,
      )
    const speak = async (words) => {
      const res = await api('/api/speech', { method: 'POST', body: { text: words } })
      toast(res.ok ? 'Die Box spricht …' : errText(res), res.ok ? 'ok' : 'info')
    }
    $('#sp-on', main).onchange = async (e) => (await save({ on: e.target.checked }), again())
    for (const [id, key] of [['sp-rest', 'rest'], ['sp-bed', 'bedtime'], ['sp-sleep', 'sleep_end'], ['sp-hint', 'hint'], ['sp-parents', 'parents'], ['sp-gong', 'gong'], ['sp-pause', 'announce_pause']])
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
    $('#sp-auto', main).onchange = (e) => saveSettings({ display: { auto_read: e.target.checked } })
    for (const b of $$('[data-satz]', main)) b.onclick = () => save({ [b.dataset.satz]: $(`#${b.dataset.satz}`, main).value })
    for (const b of $$('[data-try]', main))
      b.onclick = () => {
        const el = $(`#${b.dataset.try}`, main)
        speak((el.value || el.placeholder).replace('{min}', '5').replace('{name}', 'Schlafenszeit'))
      }
    $('#sp-try-go', main).onclick = () => speak($('#sp-try', main).value)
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
  }

  /* ---------- Ansicht ---------- */

  async function pageView(main) {
    const [st, snap] = await Promise.all([loadSettings(), api('/api/state')])
    const d = st.display
    const save = async (change) => {
      const saved = await saveSettings({ display: change })
      if (saved) Object.assign(d, saved.display)
    }
    const einfach = d.simple_view
    const ohne = (snap.ok && snap.body.without_cover) || 0
    main.innerHTML =
      card(
        '',
        sw('vw-simple', 'Einfache Ansicht', 'Für Kinder, die noch nicht lesen (3–7 Jahre): große Bilder und Knöpfe, kaum Text.', einfach) +
          (einfach ? '<p class="help">Cover im Bogen und Scrollleiste sind solange ausgeblendet.</p>' : '') +
          (einfach && ohne
            ? `<div id="vw-ohne">${note(`${ohne === 1 ? '1 Eintrag hat' : `${ohne} Einträge haben`} kein eigenes Cover. Mit Bild findet dein Kind ${ohne === 1 ? 'ihn' : 'sie'} leichter.`)}<div class="btns"><button class="btn" data-go="bibliothek">Zur Bibliothek</button></div></div>`
            : ''),
      ) +
      // (hier sucht man es auch; sortieren geht in jeder Ansicht)
      card('', `<div class="navlist">${navRow('reihenfolge')}</div>`, 'nav-card') +
      // (beides wirkt in der Einfachen Ansicht nicht)
      (einfach
        ? ''
        : card(
            'Startseite',
            sw('vw-stage', 'Cover im Bogen (Bühne)', 'Ein großes Cover in der Mitte. Aus: drei gleich große nebeneinander.', d.stage) +
              `<div class="field"><label>Scrollleiste unter den Covern</label>${seg('vw-bar', [['standard', 'Standard'], ['full', 'Breit'], ['hide', 'Keine']], d.scrollbar)}<small>Breit: über die ganze Seite und dicker, leichter zu treffen.</small></div>`,
          )) +
      card(
        'Einfarbige Farben',
        `<p class="help">Gilt für Farben ohne Bild (Blau, Schokolade, Mint …), nicht für die mit Bild.</p>
        ${sw('vw-band', 'Band hinter der Kopfzeile', 'Aus: Die Zeichen oben stehen direkt auf dem Hintergrund.', d.header_band)}
        ${sw('vw-panel', 'Fläche hinter den Knöpfen im Player', '', d.player_panel)}`,
      ) +
      card('', `<div class="btns"><button class="btn" data-go="aussehen">${icon('pal', 18)}Farben wählen</button><button class="btn" data-go="sprachausgabe">${icon('vol', 18)}Namen vorlesen</button></div>`)
    links(main)
    for (const [id, key] of [...(einfach ? [] : [['vw-stage', 'stage']]), ['vw-band', 'header_band'], ['vw-panel', 'player_panel']]) $(`#${id}`, main).onchange = (e) => save({ [key]: e.target.checked })
    if (!einfach) onSeg(main, 'vw-bar', (v) => save({ scrollbar: v }))
    const schalten = async (an) => {
      await save({ simple_view: an })
      if (currentId() === 'ansicht') await pageView(main)
    }
    $('#vw-simple', main).onchange = (e) => {
      const an = e.target.checked
      if (!an) return schalten(false)
      // (erst nach „Einschalten“ gilt es; Abbrechen ändert nichts)
      e.target.checked = false
      confirmSheet('Einfache Ansicht einschalten?', [
        'Auf der Box: große Bilder und Knöpfe, kaum Text. Suchen und Sortieren sind ausgeblendet.',
        'In der Eltern-App: Einstellungen, die dann nicht wirken, sind ausgeblendet.',
        'Alles bleibt gespeichert und kommt beim Ausschalten zurück.',
      ], 'Einschalten', () => schalten(true), false)
    }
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
        `<p class="help">Was das Kind sieht, wenn die Spielzeit aufgebraucht ist oder eine Ruhezeit läuft, dazu der QR-Code für Eltern. Leer lassen: Die Box nimmt ihren eigenen Text.</p>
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
      $('#dt-save', main).onclick = () => saveSettings({ display: { texts: own } })
    }
    draw()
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
    // (die Seite zeigt danach den echten Stand; was nicht gespeichert ist, bleibt darüber stehen)
    const fertig = async (res, text) => {
      if (res.status < 500) toast(res.ok ? text : errText(res), res.ok ? 'ok' : 'info')
      await again()
      if (res.status >= 500) stehen(main, errText(res))
    }
    main.innerHTML =
      (app.guest
        ? card('Passwort', `<p class="help">Dafür musst du dich anmelden. So kann niemand sonst im Heimnetz das Passwort ändern.</p><div class="btns"><button class="btn primary" id="gast-an">Anmelden</button></div>`)
        : card(
        'Passwort',
        `<p class="help">Ohne Passwort meldest du dich mit dem QR-Code am Display an (lange auf das WLAN-Zeichen drücken › „Eltern-App“). Mit Passwort geht es auch am PC ohne Kamera.</p>
        <div class="field"><label for="pw1">${d.hasPassword ? 'Neues Passwort (mindestens 6 Zeichen)' : 'Passwort (mindestens 6 Zeichen)'}</label><input class="input" id="pw1" type="password" autocomplete="new-password" maxlength="200"></div>
        <div class="field"><label for="pw2">Noch einmal</label><input class="input" id="pw2" type="password" autocomplete="new-password" maxlength="200"></div>
        <div class="btns"><button class="btn primary" id="pw-save">${d.hasPassword ? 'Passwort ändern' : 'Passwort festlegen'}</button>${d.hasPassword ? '<button class="btn danger" id="pw-del">Passwort entfernen</button>' : ''}</div>
        <p class="help">Ein geändertes Passwort meldet alle anderen Geräte ab. Vergessen? Mit dem QR-Code am Display hereinkommen und hier ein neues festlegen.</p>`,
      )) +
      card(
        'Anmeldung',
        `${sw('sec-login', 'Anmeldung verlangen', 'Der QR-Code am Display geht immer.', d.loginRequired)}
        ${d.loginRequired ? '' : note('Jeder im Heimnetz kann die Eltern-App ohne Anmeldung bedienen. Nur Wichtiges wie Updates und Zurücksetzen braucht trotzdem eine Anmeldung.', true)}`,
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
    if (app.guest) $('#gast-an', main).onclick = () => anmelden()
    else $('#pw-save', main).onclick = async () => {
      const a = $('#pw1', main).value
      if (a.length < 6) return toast('Mindestens 6 Zeichen', 'info')
      if (a !== $('#pw2', main).value) return toast('Die beiden Passwörter sind verschieden.', 'info')
      const res = await api('/api/password', { method: 'POST', body: { password: a } })
      if (!res.ok) return res.status >= 500 ? stehen(main, errText(res)) : toast(errText(res), 'info')
      toast('Passwort gespeichert')
      again()
    }
    $('#pw-del', main)?.addEventListener('click', () =>
      confirmSheet('Passwort entfernen', 'Danach geht die Anmeldung nur noch mit dem QR-Code am Display.', 'Entfernen', async () => {
        const res = await api('/api/password', { method: 'POST', body: { password: '' } })
        await fertig(res, 'Passwort entfernt')
      }),
    )
    for (const b of $$('[data-out]', main))
      b.onclick = async () => {
        const res = await api('/api/sessions', { method: 'POST', body: { id: b.dataset.out } })
        await fertig(res, 'Abgemeldet')
      }
    $('#others', main).onclick = () =>
      confirmSheet('Alle anderen Geräte abmelden?', 'Sie müssen sich danach neu anmelden. Dieses Gerät bleibt angemeldet.', 'Abmelden', async () => {
        const res = await api('/api/logout-others', { method: 'POST' })
        await fertig(res, 'Alle anderen Geräte sind abgemeldet')
      })
    const required = async (on) => {
      const res = await api('/api/login-required', { method: 'POST', body: { required: on, confirmed: !on } })
      await fertig(res, on ? 'Anmeldung eingeschaltet' : 'Anmeldung ausgeschaltet')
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

  const LOGS = [['box', 'ZePoBox'], ['update', 'Update'], ['wlan', 'WLAN'], ['bluetooth', 'Bluetooth'], ['ton', 'Ton'], ['system', 'System (Kernel)']]
  const logView = { dienst: 'box', suche: '', auto: false }

  async function pageLogs(main) {
    main.innerHTML = card(
      'Protokoll',
      `<div class="rule-times"><div class="field"><label for="lg-sel">Dienst</label><select class="input" id="lg-sel">${LOGS.map(([v, l]) => `<option value="${v}" ${v === logView.dienst ? 'selected' : ''}>${l}</option>`).join('')}</select></div>
        <div class="field"><label for="lg-grep">Suche</label><input class="input" id="lg-grep" type="search" maxlength="100" value="${esc(logView.suche)}" placeholder="z. B. Fehler" autocomplete="off"></div></div>
      <div class="btns"><button class="btn" id="lreload">${icon('sync', 18)}Neu laden</button><button class="btn" id="lg-auto">${logView.auto ? 'Anhalten' : 'Mitlaufen'}</button><button class="btn" id="lg-dl">${icon('download', 18)}Herunterladen</button></div>
      <p class="help">Geräte- und IP-Adressen sind durch „x“ ersetzt. Namen (WLAN, Kopfhörer, Gehörtes) können noch darin stehen: vor dem Weitergeben ansehen.</p>
      <pre class="input mono log-box" id="lg-view">Lade …</pre>
      ${sw('lg-debug', 'Ausführliches Protokoll', 'Schreibt mehr mit, bis zum nächsten Neustart. Nur für die Fehlersuche.', false)}`,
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
    ['Spotify', 'Anmeldung, Wiedergabe, Suche, automatisch holen, Cover', 'https://www.spotify.com/legal/end-user-agreement/'],
    ['ARD Sounds', 'Suche und Folgen von ARD-Sendungen', 'https://www.ardsounds.de/'],
    ['Apple Podcasts', 'Podcast-Suche und Vorschläge', 'https://www.apple.com/legal/internet-services/itunes/'],
    ['radio-browser.info', 'Suche nach Radiosendern', 'https://www.radio-browser.info/'],
    ['Google', 'Gesprochene Ansagen', 'https://policies.google.com/terms'],
    ['iTunes und Deezer', 'Cover-Suche', 'https://www.deezer.com/legal/cgu'],
    ['GitHub', 'Updates', 'https://docs.github.com/site-policy/github-terms/github-terms-of-service'],
  ]

  async function pageLegal(main) {
    const ext = (href, label) => `<a class="btn sm" href="${esc(href)}" target="_blank" rel="noopener noreferrer">${icon('ext', 16)}${esc(label)}</a>`
    main.innerHTML =
      card(
        'Lizenzen',
        `<p class="help">ZePoBox ist freie Software: eigener Code unter MIT, das Box-Programm mit der Oberfläche Slint unter GPLv3. Aufbau und Aussehen folgen der MuPiBox (MIT, Copyright MuPiBox.de). Schriften Fredoka und Nunito Sans: SIL Open Font License. Spotify-Wiedergabe mit Spotify Soloist (lädt die Box direkt von Spotify).</p>
        <div class="btns">${ext('https://github.com/fetredlwl/ZePoBox', 'Quelltext auf GitHub')}${ext('https://mupibox.de', 'mupibox.de')}</div>`,
      ) +
      card(
        'Datenschutz',
        `<p class="help">Alles, was die Box über ihre Nutzung weiß, bleibt auf ihr: Bibliothek, Einstellungen, Hör-Verlauf und wo Folgen zuletzt gehört wurden. Keine Nutzungsstatistik, keine Werbung.</p>
        <p class="help">Nach außen geht nur, was ein Dienst für seine Aufgabe braucht:</p>
        <ul class="help steps"><li>Spotify: die Anmeldung und was abgespielt, gesucht oder automatisch geholt wird.</li>
          <li>Podcasts und Radio: der Abruf der eingetragenen Feeds, Folgen, Cover und Sender.</li>
          <li>Suchen (Apple, ARD, radio-browser.info; Cover: Apple, Deezer und Spotify): der Suchbegriff.</li>
          <li>GitHub: die Frage nach Updates und die Updates selbst.</li>
          <li>Google: der Text einer gesprochenen Ansage, einmal; auch die Namen, wenn die Box sie vorliest. Die Ansage bleibt danach auf der Box.</li>
          <li>Anonyme Fehlerberichte: nur, wenn eingeschaltet (Einstellungen › Problem melden).</li></ul>`,
      ) +
      card('Externe Dienste', `<div class="rows">${SERVICES.map(([n, what, href]) => `<div class="entry"><span class="lbl"><b>${esc(n)}</b><small>${esc(what)}</small></span>${ext(href, 'Ansehen')}</div>`).join('')}</div>`) +
      card('Unabhängigkeit', '<p class="help">ZePoBox ist ein unabhängiges Projekt. Es ist nicht mit Spotify, der ARD, Apple oder anderen hier genannten Anbietern verbunden und wird von ihnen weder unterstützt noch autorisiert. Alle genannten Marken gehören ihren jeweiligen Inhabern.</p>')
  }

  /* ---------- Start- und Wartungsbilder ---------- */

  const ANLASS = [['start', 'Start'], ['update', 'Update'], ['neustart', 'Neustart'], ['aus', 'Aus']]
  // Foto im Browser verkleinern: weniger zu übertragen, und die Drehung aus dem Handy stimmt
  async function shrinkPhoto(file) {
    try {
      const img = await createImageBitmap(file)
      const f = Math.min(1, 1600 / Math.max(img.width, img.height))
      const c = document.createElement('canvas')
      c.width = Math.round(img.width * f)
      c.height = Math.round(img.height * f)
      c.getContext('2d').drawImage(img, 0, 0, c.width, c.height)
      return (await new Promise((done) => c.toBlob(done, 'image/jpeg', 0.9))) || file
    } catch {
      return file
    }
  }
  async function pageBoot(main) {
    const [st, r] = [await loadSettings(), await api('/api/bilder')]
    if (!r.ok) throw new Error(errText(r))
    const scenes = r.body.szenen
    const d = { start_picture: 'zufall', maintenance_picture: 'gleich', ...st.display }
    let photo = r.body.foto
    let stamp = Date.now()
    let kind = 'start'
    const src = (id) => (id === 'eigenes' ? `/api/bilder/eigenes.jpg?t=${stamp}` : `/api/bilder/${id}.svg`)
    const save = async (change) => {
      const saved = await saveSettings({ display: change })
      if (saved) Object.assign(d, saved.display)
      draw()
    }
    // Was die Vorschau zeigt: bei „zufällig“ irgendeine Szene
    let sample = scenes[Math.floor(Math.random() * scenes.length)].id
    const shownScene = () => {
      const m = d.maintenance_picture
      if (kind !== 'start' && m !== 'gleich' && (m !== 'eigenes' || photo)) return m
      if (d.start_picture === 'zufall' || (d.start_picture === 'eigenes' && !photo)) return sample
      return d.start_picture
    }
    const tile = (id, name, inner) => `<button class="theme-tile" data-pic="${id}" aria-pressed="${d.start_picture === id}"><span class="tp">${inner}</span><span class="tl"><b>${esc(name)}</b></span>${d.start_picture === id ? `<span class="tick">${icon('check', 16)}</span>` : ''}</button>`
    function draw() {
      main.innerHTML =
        card(
          'Vorschau',
          `<img class="boot-preview" id="boot-img" src="/api/bilder-vorschau?bild=${shownScene()}&anlass=${kind}&t=${stamp}" alt="So sieht es am Display aus">
          ${seg('boot-kind', ANLASS, kind)}
          <small class="help">Der Name der Box steht mit im Bild. Ändern: Einstellungen › Name & Speicher.</small>`,
        ) +
        card(
          'Startbild',
          `<p class="help">Zu sehen, während die Box hochfährt. „Zufällig“ zeigt jedes Mal ein anderes, bis alle dran waren.</p>
          <div class="themes">${tile('zufall', 'Zufällig', `<span class="boot-mix">${scenes.slice(0, 4).map((s) => `<img src="${src(s.id)}" alt="" loading="lazy">`).join('')}</span>`)}
          ${photo ? tile('eigenes', 'Eigenes Foto', `<img src="${src('eigenes')}" alt="" loading="lazy">`) : ''}
          ${scenes.map((s) => tile(s.id, s.name, `<img src="${src(s.id)}" alt="" loading="lazy">`)).join('')}</div>
          <div class="btns"><label class="btn">${icon('image', 18)}${photo ? 'Anderes Foto' : 'Eigenes Foto'}<input type="file" accept="image/*" id="boot-file" hidden></label>${photo ? `<button class="btn danger" id="boot-del">Foto löschen</button>` : ''}</div>`,
        ) +
        card(
          'Wartungsbild',
          `<p class="help">Bei Update, Neustart und beim Ausschalten.</p>
          <div class="field"><label for="boot-maint">Bild</label><select class="input" id="boot-maint">${[['gleich', 'Wie das Startbild'], ...(photo ? [['eigenes', 'Eigenes Foto']] : []), ...scenes.map((s) => [s.id, s.name])].map(([v, l]) => `<option value="${v}" ${v === d.maintenance_picture ? 'selected' : ''}>${esc(l)}</option>`).join('')}</select></div>`,
        )
      onSeg(main, 'boot-kind', (v) => {
        kind = v
        draw()
      })
      for (const el of $$('[data-pic]', main))
        el.onclick = () => {
          if (el.dataset.pic === 'zufall') sample = scenes[Math.floor(Math.random() * scenes.length)].id
          kind = 'start'
          save({ start_picture: el.dataset.pic })
        }
      $('#boot-maint', main).onchange = (e) => {
        if (kind === 'start') kind = 'update'
        save({ maintenance_picture: e.target.value })
      }
      $('#boot-file', main).onchange = async (e) => {
        const file = e.target.files?.[0]
        if (!file) return
        toast('Foto wird übertragen …', 'stand')
        const res = await fetch('/api/bilder-foto', { method: 'POST', credentials: 'same-origin', headers: { 'X-CSRF': app.csrf }, body: await shrinkPhoto(file) }).catch(() => null)
        if (!res?.ok) return toast((await res?.json().catch(() => null))?.error || 'Das hat nicht geklappt.', 'info')
        photo = true
        stamp = Date.now()
        kind = 'start'
        save({ start_picture: 'eigenes' })
      }
      $('#boot-del', main)?.addEventListener('click', async () => {
        const res = await api('/api/bilder-foto', { method: 'DELETE' })
        if (!res.ok) return toast(errText(res), 'info')
        photo = false
        const change = {}
        if (d.start_picture === 'eigenes') change.start_picture = 'zufall'
        if (d.maintenance_picture === 'eigenes') change.maintenance_picture = 'gleich'
        save(change)
      })
    }
    draw()
  }

  /* ---------- Suche in den Einstellungen ---------- */

  // Was auf den Seiten steht (Wort für die Suche → Seite)
  const FIND = {
    aussehen: 'Aussehen|Hintergrund',
    ansicht: 'Einfache Ansicht|Lesen|Kleinkind|Kindergarten|Vorschule|Klein|Einfach|Große Knöpfe|Große Bilder|Cover im Bogen|Cover-Flow|Bühne|Drei Cover nebeneinander|Scrollleiste|Kopfzeile|Player-Fläche',
    startbilder: 'Bootscreen|Wartungsbild|Bild beim Ausschalten|Eigenes Foto|Zufälliges Bild',
    texte: 'Limit erreicht|Ruhezeit-Text|QR-Code für Eltern|Countdown',
    display: 'Abends dunkler|Rubriken ausblenden|Startet mit|Weiterhören: Anzahl der Einträge|Haltezeit Titelliste|Haltezeit Einstellungen|Podcasts weiterhören|Neue Folgen markieren|Hörstand zeigen|Zurück im Player: Minimieren oder Beenden',
    suche: 'Suche am Display|Lupe|Wünsche aus Spotify|Einzelne Songs|Playlists anlegen|Podcasts für Kinder|Radio für Kinder|Startseite sortieren',
    lautstaerke: 'Maximum (Hörschutz)|Eigene Grenze für Kopfhörer|Lautstärke angleichen|Beim Start auf festen Wert setzen|Lautstärke beim Einschalten',
    bluetooth: 'Kopfhörer koppeln|Automatisch verbinden|Box oder Kopfhörer am Display wählen',
    sprachausgabe: 'Stimme|Google|Restzeit ansagen|Ruhezeit ansagen|Ende des Schlaftimers ansagen|Durchsagen und Vorlagen|Gong|Namen vorlesen',
    autoaus: 'Ausschalten nach|Automatisch ausschalten|Display aus nach|Knopf an der Box gedrückt halten|Lampe im Knopf (LED-Pin)|Helligkeit der Lampe',
    neustart: 'Neu starten|Ausschalten|Spotify neu starten|Display neu starten',
    wlan: 'WLAN hinzufügen|Anderes WLAN|Verstecktes WLAN|WPS|Name des WLANs|WLAN-Passwort ändern|WLAN löschen|WLAN neu starten|Gespeicherte WLANs|Eingebautes WLAN',
    homeassistant: 'Koppeln|Schlüssel',
    https: 'Verschlüsselung|Zertifikat|SSL|Nur sichere Verbindung|Adresse für Links',
    passwort: 'Passwort ändern|Anmeldung verlangen|Angemeldete Geräte|Alle anderen abmelden',
    zustand: 'Zustand der Box|Temperatur|Unterspannung|SD-Karte|Fehlerberichte|Problem melden|Diagnose-Datei',
    ueber: 'Über die Box|Name der Box|Version|Adresse der Box|Adresse ändern|Mehrere Boxen im selben WLAN|Speicherplatz',
    updates: 'Neue Version|Update-Kanal|Stabile Version|Entwicklungsversion|Fester Entwicklungsstand',
    backup: 'Sichern|Einspielen|Backup von einer MuPiBox|Backup für eine MuPiBox|Zurücksetzen auf Werkseinstellungen|Bibliothek leeren',
    protokolle: 'Log|Fehlersuche|Ausführliches Protokoll',
    rechtliches: 'Lizenzen|Datenschutz',
    handbuch: 'Hilfe|Anleitung|Kein Ton|Spotify spielt nicht',
    spielzeit: 'Tageslimit|Mehrere Tage auf einmal|Ruhezeiten|Länger hören|Ohne Sperre|Bonus|Sperren aufheben|Schlaftimer|Neuer Tag beginnt um',
    verlauf: 'Hör-Verlauf|Meistgehört',
    spotify: 'Spotify-Konto|Client ID|Automatisch von Spotify holen|Doppelt vorhanden|Spotify-Anmeldung erneuern|Wörter am Anfang|Künstler-Abos|Schlüssel für den Player|Hängenden Titel neu laden|Sekunden zwischen Spotify-Anfragen',
    bibliothek: 'Eigenes Cover|Cover suchen|Folge anhören vor dem Hinzufügen|Reihenfolge der Folgen',
    inhalte: 'Von einer MuPiBox übernehmen|data.json',
    wuensche: 'Wünsche freigeben',
    freigaben: 'Nur in der Suche',
  }
  // Wörter, mit denen Eltern suchen, und frühere Namen: Der Treffer zeigt nur die Seite
  const ALLTAG = {
    reihenfolge: 'Reihenfolge der Cover|verschieben|ordnen|alphabetisch',
    lautstaerke: 'leiser|lauter|Ton|zu laut|Gehör',
    bluetooth: 'Akku|Batterie|Lautsprecher',
    display: 'dunkel|dunkler|hell|Bildschirm|Nacht|Ansicht',
    sprachausgabe: 'Sprache|Stimme|sprechen|vorlesen|Sprachausgabe',
    spielzeit: 'schlafen|gute Nacht|Schlafenszeit|sperren|Zeit begrenzen|Pause|Zeitfenster|Tageswechsel',
    wlan: 'Internet|Router|Netz|offline|Signal',
    backup: 'Sicherung|löschen|Werkseinstellungen|neu anfangen',
    bibliothek: 'neues Lied|Hörspiel|hinzufügen|löschen|Eintrag|Kachel|Inhalte',
    zustand: 'geht nicht|kaputt|Fehler|hängt|Hilfe|hakt',
    spotify: 'Musik|Konto|Premium|Sync|Smart-Sync|Abgleich|abgleichen|Konflikte',
    passwort: 'Code|Anmelden',
    autoaus: 'Taster|Schalter|Ausschalter|Lampe im Schalter',
    aussehen: 'Theme|Themes|Aussehen',
    verwaltet: 'Verwaltete Inhalte|Künstler-Abos',
    freigaben: 'Vorrat|Für die Suche freigegeben',
    updates: 'Letzter Tag|Aktualisieren',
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
      const named = hit(p.title)
      if (named || (ALLTAG[id] || '').split('|').some(hit)) out.push([id, '', named ? 0 : 1])
      for (const line of (FIND[id] || '').split('|')) if (line && hit(`${line} ${p.title}`) && hit(line)) out.push([id, line, 2])
    }
    // (zuerst die Seiten selbst, dann einzelne Einstellungen darauf)
    return out.sort((a, b) => a[2] - b[2]).slice(0, 12)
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

  return { pageSpeech, pageView, pageBoot, pageTexts, pageSecurity, pageLogs, pageLegal, wireFind, sw, seg, onSeg }
}
