// Einstellungen › Sichere Verbindung (HTTPS), Aufbau wie im Fork: Zertifikat der Box auf dem Gerät installieren,
// „Nur sichere Verbindung“, Name für Links, eigenes Zertifikat. app.js gibt seine Bausteine hinein.
import { icon } from './icons.js'

// So kommt das Zertifikat der Box auf das Gerät
const GUIDES = [
  ['android', 'Android', ['„Zertifikat laden“ antippen – die Datei landet in „Downloads“.', 'Einstellungen › Sicherheit › Weitere Einstellungen › Verschlüsselung & Anmeldedaten › Zertifikat installieren › CA-Zertifikat (heißt je nach Handy etwas anders), den Hinweis bestätigen und die Datei „ZePoBox.crt“ wählen.', 'Die Seite über https neu öffnen.']],
  ['ios', 'iPhone / iPad', ['In Safari „Zertifikat laden“ antippen und „Zulassen“.', 'Einstellungen › Allgemein › VPN und Geräteverwaltung › „ZePoBox Heimnetz“ › Installieren.', 'Einstellungen › Allgemein › Info › Zertifikatsvertrauenseinstellungen › „ZePoBox Heimnetz“ einschalten.', 'Die Seite über https in Safari neu öffnen.']],
  ['win', 'Windows', ['„Zertifikat laden“, die Datei öffnen › „Zertifikat installieren …“.', '„Alle Zertifikate in folgendem Speicher speichern“ › „Vertrauenswürdige Stammzertifizierungsstellen“ › Fertig stellen.', 'Den Browser neu starten. (Firefox: Einstellungen › Datenschutz & Sicherheit › Zertifikate anzeigen › Zertifizierungsstellen › Importieren.)']],
  ['mac', 'Mac', ['„Zertifikat laden“ und die Datei öffnen – die Schlüsselbundverwaltung geht auf.', '„ZePoBox Heimnetz“ doppelklicken › „Vertrauen“ › „Bei Verwendung dieses Zertifikats“: „Immer vertrauen“.', 'Den Browser neu laden.']],
]

function platform() {
  const ua = navigator.userAgent
  if (/iPhone|iPad|iPod/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)) return 'ios'
  return /Android/.test(ua) ? 'android' : /Macintosh/.test(ua) ? 'mac' : /Windows/.test(ua) ? 'win' : ''
}

// Kommt dieses Gerät ohne Warnung über https zur Box? (die Anfrage scheitert, wenn es dem Zertifikat nicht traut)
export async function trusts(url) {
  if (location.protocol === 'https:' && url === location.origin) return true
  try {
    await fetch(`${url}/manifest.webmanifest`, { mode: 'no-cors', cache: 'no-store', signal: AbortSignal.timeout(5000) })
    return true
  } catch {
    return false
  }
}

export function httpsPage({ $, $$, esc, api, errText, toast, card, note, confirmSheet, every, currentId }) {
  const day = (s) => new Date(s * 1000).toLocaleDateString('de-DE')
  const btnCa = (primary) => `<a class="btn${primary ? ' primary' : ''}" href="/api/tls/ca.crt" download="ZePoBox.crt">${icon('save', 18)}Zertifikat laden</a>`

  function nowCard(t, trust) {
    const onHttps = location.protocol === 'https:'
    const link = trust ? t.linkUrl || t.url : t.url
    if (!t.listening) return card('', note('HTTPS läuft auf der Box gerade nicht. Bitte die Box neu starten.', true))
    const text = trust && onHttps ? '<b>Dieses Gerät ist sicher verbunden</b> – verschlüsselt und ohne Warnung.' : trust ? '<b>Dieses Gerät vertraut der Box.</b> Die Seite ist gerade noch ohne Verschlüsselung offen.' : '<b>Dieses Gerät vertraut der Box noch nicht.</b> Einmal das Zertifikat installieren, dann warnt der Browser nicht mehr.'
    return card(
      '',
      `<div class="now-empty"><div class="mupi-circle">${icon(trust ? 'check' : 'lock', 40)}</div><small>${text}</small></div>
      ${trust && onHttps ? '' : `<div class="btns">${trust ? `<a class="btn primary" href="${esc(link)}/#/https">${icon('lock', 18)}Über https öffnen</a>` : btnCa(true)}</div>`}`,
    )
  }

  function certCard(t) {
    const own = t.own
    const kind = own ? 'eigenes' : 'der Box'
    const names = own ? own.names : t.boxNames.filter((n) => n !== '127.0.0.1')
    const until = own ? own.validTo : t.boxValidTo
    const help = own ? 'Die Startseite erinnert zwei Wochen vor dem Ablauf. Das neue Zertifikat dann unten wieder hochladen. Unter der IP-Adresse gilt weiter das Zertifikat der Box.' : 'Die Box erneuert es selbst. Auf den Geräten muss dafür nichts neu installiert werden.'
    return card(
      'Zertifikat',
      `${t.warning ? note(esc(t.warning), true) : ''}
      <div class="row"><span class="lbl"><b>In Benutzung</b><small>${esc(names.join(', '))}${until ? ` · gültig bis ${day(until)}` : ''}</small></span><span class="chip ok">${esc(kind)}</span></div>
      <p class="help">${esc(help)}</p>
      ${own ? '<div class="btns"><button class="btn" id="tls-box">Zurück zum Zertifikat der Box</button></div>' : ''}`,
    )
  }

  const guideCard = (trust) =>
    card(
      'Diesem Gerät die Box bekannt machen',
      `<p class="help">Einmal pro Handy oder Computer. Das Zertifikat gilt nur für Adressen im Heimnetz, nie für andere Internetseiten.</p>
      <div class="btns">${btnCa(false)}</div>
      ${GUIDES.map(([id, name, lines]) => `<details class="help"${id === platform() && !trust ? ' open' : ''}><summary>${esc(name)}${id === platform() ? ' (dieses Gerät)' : ''}</summary><ol class="steps">${lines.map((l) => `<li>${esc(l)}</li>`).join('')}</ol></details>`).join('')}`,
    )

  const onlyCard = (t, trust) =>
    card(
      'Nur sichere Verbindung',
      `<div class="row"><span class="lbl"><b>http auf https umleiten</b><small>Die Seite öffnet sich dann immer verschlüsselt, auch über den QR-Code am Display.</small></span><label class="switch"><input type="checkbox" id="tls-only" ${t.only ? 'checked' : ''} ${!t.only && !trust ? 'disabled' : ''} aria-label="http auf https umleiten"><span></span></label></div>
      ${!t.only && !trust ? '<p class="help">Erst dieses Gerät einrichten, sonst begrüßt dich jedes Mal eine Warnung.</p>' : ''}`,
    )

  const hostCard = (t) => {
    const names = [...new Set([...(t.own?.names || []), ...t.boxNames])].filter((n) => n !== '127.0.0.1' && !n.startsWith('*'))
    return card(
      'Adresse für Links',
      `<p class="help">Unter welchem Namen der QR-Code am Display die Box nennt. Leer: die IP-Adresse.</p>
      <div class="pills">${names.map((n) => `<button type="button" data-host="${esc(n)}">${esc(n)}</button>`).join('')}</div>
      <div class="field"><label for="tls-host">Name</label><input class="input mono" id="tls-host" value="${esc(t.linkHost)}" autocomplete="off" autocapitalize="none" spellcheck="false"></div>
      <div class="btns"><button class="btn" id="tls-host-save">Speichern</button></div>`,
    )
  }

  const uploadCard = () =>
    card(
      'Eigenes Zertifikat hochladen',
      `<details class="help"><summary>Für Fortgeschrittene</summary>
      <p>Ein Zertifikat für einen eigenen Namen (z. B. von Let’s Encrypt) samt Zwischenzertifikaten und der Schlüssel ohne Passwort, beides im PEM-Format. Der Schlüssel wird nie wieder angezeigt.</p>
      ${[['crt', 'Zertifikat', 'CERTIFICATE'], ['key', 'Schlüssel', 'PRIVATE KEY']].map(([id, name, pem]) => `<div class="field"><label for="tls-${id}">${name} (PEM)</label><input type="file" id="tls-${id}-file" accept=".pem,.crt,.cer,.key,.txt" aria-label="Datei: ${name}"><textarea class="input mono" id="tls-${id}" rows="3" spellcheck="false" autocomplete="off" placeholder="-----BEGIN ${pem}-----"></textarea></div>`).join('')}
      <div class="btns"><button class="btn" id="tls-upload">Hochladen</button></div></details>`,
    )

  return async function pageHttps(main) {
    let shown = ''
    const draw = async (force = true) => {
      const r = await api('/api/tls')
      if (!r.ok) {
        if (force) throw new Error(errText(r))
        return
      }
      if (currentId() !== 'https') return
      const t = r.body
      // (nur bei einer Änderung neu zeichnen: sonst wäre Getipptes weg)
      const key = JSON.stringify([t.own, t.warning, t.only, t.linkHost, t.listening])
      if (!force && key === shown) return
      shown = key
      const trust = t.listening && (await trusts(t.url))
      if (currentId() !== 'https') return
      main.innerHTML = nowCard(t, trust) + certCard(t) + (t.listening ? guideCard(trust) + onlyCard(t, trust) + hostCard(t) + uploadCard() : '')
      wire(t)
    }
    const post = async (body, okText) => {
      const r = await api('/api/tls', { method: 'POST', body })
      toast(r.ok ? okText : errText(r), r.ok ? 'ok' : 'info')
      if (r.ok) await draw()
      return r.ok
    }
    const wire = () => {
      $('#tls-box', main)?.addEventListener('click', () => confirmSheet('Zurück zum Zertifikat der Box', 'Das eigene Zertifikat wird von der Box entfernt.', 'Zurück', () => post({ action: 'box' }, 'Es gilt wieder das Zertifikat der Box')))
      const only = $('#tls-only', main)
      if (only)
        only.onchange = async () => {
          const on = only.checked
          only.checked = !on
          const set = () => post({ action: 'only', on }, on ? 'http leitet jetzt auf https um' : 'http und https gehen wieder beide')
          if (on) confirmSheet('Nur sichere Verbindung', 'Auf Geräten ohne das Zertifikat der Box warnt der Browser danach bei jedem Aufruf.', 'Einschalten', set, false)
          else set()
        }
      for (const b of $$('[data-host]', main)) b.onclick = () => ($('#tls-host', main).value = b.dataset.host)
      const save = $('#tls-host-save', main)
      if (save) save.onclick = () => post({ action: 'host', host: $('#tls-host', main).value }, 'Gespeichert')
      for (const id of ['crt', 'key']) {
        const f = $(`#tls-${id}-file`, main)
        if (f)
          f.onchange = async () => {
            const file = f.files?.[0]
            if (!file) return
            if (file.size > 65536) return toast('Die Datei ist zu groß.', 'info')
            $(`#tls-${id}`, main).value = await file.text()
          }
      }
      const up = $('#tls-upload', main)
      if (up) up.onclick = () => post({ action: 'upload', cert: $('#tls-crt', main).value, key: $('#tls-key', main).value }, 'Das Zertifikat ist eingesetzt')
    }
    await draw()
    every(3000, () => draw(false))
  }
}
