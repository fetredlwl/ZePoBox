<#
  ZePoBox – Poweruser-Modus: Die eigene Box testet sich selbst (nur für den Entwickler, docs/poweruser-konzept.md).

  Einmal am PC (erzeugt den Entwickler-Schlüssel, fragt ein neues Passwort dafür):
    powershell -ExecutionPolicy Bypass -File tools\poweruser.ps1 -Einrichten
  Einmal je Box (Code am Display: WLAN-Zeichen halten › Eltern-App):
    powershell -ExecutionPolicy Bypass -File tools\poweruser.ps1 -Anmelden -Box <Adresse der Box>
  Einschalten (fragt das Passwort des Schlüssels) und zurück zum Stand davor:
    powershell -ExecutionPolicy Bypass -File tools\poweruser.ps1 -Ein [-Tage 14]
    powershell -ExecutionPolicy Bypass -File tools\poweruser.ps1 -Zurueck

  Solange der Modus an ist (fragt nie nach, auch für die Automatik):
    -Status                          Ergebnisse je Test und was das Display zeigt
    -Befehl runde                    jetzt eine Testrunde
    -Befehl 'test radio_spielt'      nur dieser Test
    -Befehl 'test titel_lang'        lange Playlists (bis 15 Minuten; das Display dabei nicht anfassen)
    -Befehl 'test titel_lang ADRESSE'   … mit dieser Spotify-Playlist (Adresse oder Link; sie landet in keinem Bericht)
    -Befehl stopp                    nach dem laufenden Test aufhören
    (nach einem einzelnen Test beginnt keine Runde von selbst, erst wieder nach -Befehl runde oder stunden)
    -Befehl 'stunden 9 18'           nur in dieser Zeit von selbst testen (es ist zu hören)
    -Befehl 'tippe 400 230'          am Display tippen, 'halte x y ms', 'wische x1 y1 x2 y2'
    -Befehl senden                   Diagnose jetzt senden
    -Befehl neu                      neuestes Testpaket holen
    -Browser                         alle Seiten der Eltern-App im Browser durchgehen (tests/e2e/box.mjs)

  - Der private Schlüssel liegt mit Passwort verschlüsselt unter $HOME\.zepobox-entwickler, nie im Repository.
  - Die Anmeldung an der Box liegt dort nur für dieses Windows-Konto verschlüsselt (DPAPI).
  - Ausgaben sind feste Wörter und Zahlen: keine Adressen, keine Namen, keine Titel.
  Ende: 0 = fertig, 3 = noch nicht eingerichtet, 1 = Fehler
#>
param(
  [switch]$Einrichten,
  [switch]$Anmelden,
  [string]$Box = '',
  [switch]$Ein,
  [ValidateRange(1, 30)][int]$Tage = 14,
  [switch]$Zurueck,
  [switch]$Status,
  [string]$Befehl = '',
  [switch]$Browser
)
$ErrorActionPreference = 'Stop'
$projekt = Split-Path -Parent $PSScriptRoot
$basis = Join-Path $HOME '.zepobox-entwickler'
$schluessel = Join-Path $basis 'entwickler-schluessel.age'
$sitzungDatei = Join-Path $basis 'sitzung.xml'
$boxDatei = Join-Path $basis 'box.txt'
$oeffentlich = Join-Path $projekt 'src\entwickler-schluessel.txt'
New-Item -ItemType Directory -Force $basis | Out-Null

function Start-Zepobox([string[]]$Argumente) {
  Push-Location $projekt
  try {
    # (cargo schreibt Meldungen auf die Fehlerausgabe; nur das Ergebnis kommt zurück)
    Write-Host 'Ich baue das Programm. Das dauert beim ersten Mal einige Minuten, bitte das Fenster offen lassen ...' -ForegroundColor Cyan
    $aus = & cargo run --profile werkzeug -- @Argumente
    if ($LASTEXITCODE -ne 0) { throw 'Das hat nicht geklappt (siehe Meldung darüber).' }
    return $aus
  } finally { Pop-Location }
}

function Get-Basis {
  if (-not (Test-Path $boxDatei)) { Write-Host 'NICHT EINGERICHTET: bitte einmal mit -Anmelden -Box <Adresse> starten.'; exit 3 }
  return 'http://' + (Get-Content -Encoding utf8 $boxDatei -Raw).Trim()
}

# Ein Aufruf an die Box. Fehler: nur die Nummer, nie die Adresse
function Invoke-Box([string]$Art, [string]$Pfad, $Inhalt = $null) {
  $url = Get-Basis
  if (-not (Test-Path $sitzungDatei)) { Write-Host 'NICHT EINGERICHTET: bitte einmal mit -Anmelden starten.'; exit 3 }
  $marke = (New-Object System.Management.Automation.PSCredential 'x', (Import-Clixml $sitzungDatei)).GetNetworkCredential().Password
  $web = New-Object Microsoft.PowerShell.Commands.WebRequestSession
  $web.Cookies.Add((New-Object System.Net.Cookie 'zepobox', $marke, '/', ([Uri]$url).Host))
  try {
    $kopf = @{}
    if ($Art -ne 'GET') {
      $s = Invoke-RestMethod -Uri "$url/api/session" -WebSession $web -TimeoutSec 30
      if (-not $s.loggedIn) { throw 'Anmeldung abgelaufen: bitte noch einmal -Anmelden.' }
      $kopf['x-csrf'] = $s.csrf
    }
    $a = @{ Uri = "$url$Pfad"; Method = $Art; WebSession = $web; Headers = $kopf; TimeoutSec = 60 }
    if ($null -ne $Inhalt) {
      $a.Body = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json $Inhalt -Compress -Depth 5))
      $a.ContentType = 'application/json'
    }
    return Invoke-RestMethod @a
  } catch [System.Net.WebException] {
    $nr = if ($_.Exception.Response) { [int]$_.Exception.Response.StatusCode } else { 0 }
    if ($nr -eq 404) { throw 'Die Box ist nicht im Poweruser-Modus.' }
    if ($nr -eq 401) { throw 'Anmeldung abgelaufen: bitte noch einmal -Anmelden.' }
    throw "Die Box antwortet nicht wie erwartet (Status $nr)."
  }
}

if ($Einrichten) {
  if (Test-Path $schluessel) { throw "Den Schlüssel gibt es schon: $schluessel" }
  $zeile = Start-Zepobox @('--entwickler-schluessel', $schluessel) | Where-Object { $_ -match '^[0-9a-f]{64}$' } | Select-Object -First 1
  if (-not $zeile) { throw 'Es kam kein öffentlicher Schlüssel zurück.' }
  $text = @(Get-Content -Encoding utf8 $oeffentlich | Where-Object { $_ -notmatch '^[0-9a-f]{64}$' }) + $zeile
  [IO.File]::WriteAllText($oeffentlich, ($text -join "`n") + "`n", (New-Object Text.UTF8Encoding $false))
  Write-Host 'Fertig. Der öffentliche Teil steht jetzt in src\entwickler-schluessel.txt (den darf jeder sehen).'
  Write-Host 'Bitte den Ordner .zepobox-entwickler auf einem USB-Stick sichern. Danach muss ein neues Update gebaut werden.'
}

if ($Anmelden) {
  if (-not $Box) { $Box = Read-Host 'Adresse der Box (z. B. zepobox)' }
  $Box = ($Box -replace '^https?://', '').TrimEnd('/')
  if ($Box -notmatch '^[A-Za-z0-9.:-]+$') { throw 'Das ist keine Adresse.' }
  $code = Read-Host 'Code vom Display (6 Ziffern)'
  $antwort = Invoke-WebRequest -UseBasicParsing -Uri "http://$Box/api/login/code" -Method Post -ContentType 'application/json' -Body (ConvertTo-Json @{ code = "$code" }) -SessionVariable web
  $cookie = $web.Cookies.GetCookies("http://$Box/") | Where-Object { $_.Name -eq 'zepobox' } | Select-Object -First 1
  if (-not $cookie) { throw 'Keine Anmeldung bekommen. Ist „Nur sichere Verbindung“ an? Dann bitte solange ausschalten.' }
  ConvertTo-SecureString $cookie.Value -AsPlainText -Force | Export-Clixml $sitzungDatei
  Set-Content -Encoding utf8 $boxDatei $Box
  Write-Host 'Angemeldet.'
}

if ($Ein) {
  if (-not (Test-Path $schluessel)) { Write-Host 'NICHT EINGERICHTET: bitte zuerst -Einrichten.'; exit 3 }
  $a = Invoke-Box POST '/api/entwickler/anfrage' @{}
  if (-not $a.moeglich) { throw 'Diese Version der Box kennt deinen Schlüssel noch nicht: erst aktualisieren.' }
  if ($a.an) { throw 'Der Poweruser-Modus ist schon an.' }
  $freigabe = Start-Zepobox @('--entwickler-freigabe', $schluessel, $a.kennung, $a.zahl, "$Tage") | Select-Object -Last 1
  Invoke-Box POST '/api/entwickler/freigabe' ($freigabe | ConvertFrom-Json) | Out-Null
  Write-Host "Freigegeben für $Tage Tage. Die Box schließt jetzt ihre Daten weg, holt das Testpaket und startet neu (etwa 5 Minuten)."
}

if ($Zurueck) {
  # (ohne Testmodus wäre derselbe Aufruf ein normales Update auf die neueste Version)
  $a = Invoke-Box POST '/api/entwickler/anfrage' @{}
  if (-not $a.an) { throw 'Der Poweruser-Modus ist nicht an: Es wurde nichts geschickt und nichts installiert.' }
  Invoke-Box POST '/api/update' @{ channel = 'dev'; name = '' } | Out-Null
  Write-Host 'Die Box geht zurück zu dem Stand, den sie davor hatte (einige Minuten).'
}

if ($Befehl) {
  $t = @($Befehl.Trim() -split '\s+')
  $z = @($t | Select-Object -Skip 1 | Where-Object { $_ -match '^\d+$' } | ForEach-Object { [int]$_ })
  $inhalt = switch ($t[0]) {
    'test' {
      if ($t.Count -eq 3 -and $t[1] -eq 'titel_lang') {
        if ($t[2] -notmatch '^(spotify:playlist:|https://open\.spotify\.com/(intl-[a-z]+/)?playlist/)[A-Za-z0-9]+(\?\S*)?$') { throw 'Das ist keine Spotify-Playlist.' }
        @{ lang = $t[2] }
      } elseif ($t.Count -eq 2) { @{ test = $t[1] } } else { throw 'test <Name>' }
    }
    'stunden' { @{ stunden = $z } }
    'tippe' { @{ tippe = $z } }
    'halte' { @{ halte = $z } }
    'wische' { @{ wische = $z } }
    default { if ($t[0] -notin 'runde', 'stopp', 'senden', 'neu') { throw "Unbekannt: $($t[0])" }; $t[0] }
  }
  Invoke-Box POST '/api/poweruser' $inhalt | Out-Null
  Write-Host 'Angenommen.'
}

if ($Status) {
  $s = Invoke-Box GET '/api/poweruser'
  Write-Host "Version $($s.version) · Runde $($s.runde) · läuft: $(if ($s.laeuft) { $s.laeuft } else { 'nichts' }) · Mensch an der Box: $($s.mensch) · von selbst $($s.von)–$($s.bis) Uhr"
  $s.ergebnisse | Sort-Object ergebnis, test | Format-Table test, ergebnis, zeile, ms -AutoSize | Out-String | Write-Host
  Write-Host "Display:    $(ConvertTo-Json $s.display -Compress)"
  Write-Host "Wiedergabe: $(ConvertTo-Json $s.wiedergabe -Compress)"
}

if ($Browser) {
  $env:BASE = Get-Basis
  $env:SITZUNG = (New-Object System.Management.Automation.PSCredential 'x', (Import-Clixml $sitzungDatei)).GetNetworkCredential().Password
  if (-not $env:BROWSER) { $env:BROWSER = 'msedge' }
  try {
    & node (Join-Path $projekt 'tests\e2e\box.mjs')
    if ($LASTEXITCODE -ne 0) { exit 1 }
  } finally { Remove-Item Env:SITZUNG, Env:BASE -ErrorAction SilentlyContinue }
}
