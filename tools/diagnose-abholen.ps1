<#
  ZePoBox – Diagnose-Berichte vom Webspace abholen und auswerten.

  Einmal einrichten (fragt FTP-Server, FTP-Zugang und das Passwort des privaten Schlüssels):
    powershell -ExecutionPolicy Bypass -File tools\diagnose-abholen.ps1 -Einrichten
  Danach jederzeit, auch als tägliche Aufgabe (fragt nie nach, bricht sonst mit einer Meldung ab):
    powershell -ExecutionPolicy Bypass -File tools\diagnose-abholen.ps1 -Automatisch
  Ohne Schalter wie bisher: fragt, was fehlt.

  - Holt alle *.age aus dem FTP-Ordner „eingang“ (nur FTPS, verschlüsselt) und löscht sie danach dort.
  - FTP-Zugang und Passwort liegen nur für dieses Windows-Konto verschlüsselt (DPAPI) unter
    $HOME\.zepobox-diagnose. Sie stehen nie im Repository und erscheinen in keiner Ausgabe.
  - „zepobox --diagnose-auswerten“ prüft und zählt; der Bericht enthält nur Fehlernummern, Zahlen und feste Wörter.
    Mit -Automatisch liegt er in dev-data\diagnose-berichte (nicht im Repository), sonst in $HOME\.zepobox-diagnose.
  - Ausgewertete Berichte wandern nach $HOME\.zepobox-diagnose\archiv und werden dort nach 90 Tagen gelöscht.

  Optional: -Schluessel <Pfad zur diagnose-schluessel.age>  -NurAuswerten (das Archiv noch einmal)  -ZugangNeu
  Ende: 0 = fertig, 3 = noch nicht eingerichtet, 1 = Fehler
#>
param(
  [string]$Server = '',
  [string]$Schluessel = "$HOME\.zepobox-diagnose\diagnose-schluessel.age",
  [switch]$Einrichten,
  [switch]$Automatisch,
  [switch]$NurAuswerten,
  [switch]$ZugangNeu
)
$ErrorActionPreference = 'Stop'
# (Umlaute in Zugangsdaten: PowerShell gäbe sie sonst als „?“ an curl und zepobox weiter)
$OutputEncoding = New-Object System.Text.UTF8Encoding $false
# (Läuft das Terminal auf UTF-8, schickt PowerShell 5.1 sonst ein unsichtbares Zeichen (BOM) voraus:
#  curl kennt dann die Zeile „user“ nicht, und das Passwort des Schlüssels wäre falsch)
if ([Console]::InputEncoding.GetPreamble().Length) { [Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false }

$basis = Join-Path $HOME '.zepobox-diagnose'
$ablage = Join-Path $basis 'berichte'
$archiv = Join-Path $basis 'archiv'
$zugangDatei = Join-Path $basis 'ftp.xml'
$passwortDatei = Join-Path $basis 'passwort.xml'
$serverDatei = Join-Path $basis 'server.txt'
$projekt = Split-Path -Parent $PSScriptRoot
New-Item -ItemType Directory -Force $ablage, $archiv | Out-Null

if ($Automatisch) {
  $fehlt = @()
  if (-not (Test-Path $serverDatei)) { $fehlt += 'FTP-Server' }
  if (-not (Test-Path $zugangDatei)) { $fehlt += 'FTP-Zugang' }
  if (-not (Test-Path $passwortDatei)) { $fehlt += 'Passwort des Schlüssels' }
  if (-not (Test-Path $Schluessel)) { $fehlt += 'privater Schlüssel' }
  if ($fehlt.Count) {
    Write-Host "NICHT EINGERICHTET: $($fehlt -join ', ') fehlt. Bitte einmal mit -Einrichten starten."
    exit 3
  }
}

if ($Server) { Set-Content -Encoding utf8 $serverDatei $Server }
elseif (Test-Path $serverDatei) { $Server = (Get-Content -Encoding utf8 $serverDatei -Raw).Trim() }

if ($Einrichten) {
  $neu = Read-Host "FTP-Server$(if ($Server) { ' (Eingabe: wie bisher)' } else { ' (z. B. ftp.beispiel.de)' })"
  if ($neu) { $Server = $neu.Trim(); Set-Content -Encoding utf8 $serverDatei $Server }
  if ($ZugangNeu -or -not (Test-Path $zugangDatei)) {
    Get-Credential -Message 'FTP-Zugang NUR für den Ordner „eingang“' | Export-Clixml $zugangDatei
  }
  Read-Host 'Passwort des privaten Schlüssels' -AsSecureString | Export-Clixml $passwortDatei
  Write-Host 'Gespeichert (nur für dieses Windows-Konto lesbar). Probelauf:'
}

function Start-Auswertung([string]$Ordner, [string]$Bericht) {
  if (-not (Test-Path $Schluessel)) { throw "Privater Schlüssel nicht gefunden: $Schluessel" }
  $argumente = @('run', '--profile', 'werkzeug', '--quiet', '--', '--diagnose-auswerten', $Ordner, '--schluessel', $Schluessel, '--ausgabe', $Bericht)
  # (für „Kommen noch Berichte?“: die schon ausgewerteten dazu)
  if ($Ordner -ne $archiv) { $argumente += @('--archiv', $archiv) }
  Push-Location $projekt
  try {
    if (Test-Path $passwortDatei) {
      # (über stdin: nicht auf der Kommandozeile, nicht in einer Datei)
      $geheim = New-Object System.Management.Automation.PSCredential 'x', (Import-Clixml $passwortDatei)
      $geheim.GetNetworkCredential().Password | & cargo @argumente --passwort-stdin
    } else {
      & cargo @argumente
    }
    if ($LASTEXITCODE -ne 0) { throw 'Auswerten hat nicht geklappt (Passwort falsch? Dann -Einrichten noch einmal starten).' }
  } finally { Pop-Location }
  Write-Host "Bericht: $Bericht"
}

if (-not $NurAuswerten) {
  if (-not $Server) { throw 'Bitte einmal -Einrichten starten oder -Server <FTP-Server> angeben.' }
  if ($ZugangNeu -and -not $Einrichten -or -not (Test-Path $zugangDatei)) {
    Get-Credential -Message 'FTP-Zugang NUR für den Ordner „eingang“' | Export-Clixml $zugangDatei
  }
  $zugang = Import-Clixml $zugangDatei
  $name = $zugang.UserName
  $pass = $zugang.GetNetworkCredential().Password

  # Zugangsdaten über stdin an curl (nicht auf der Kommandozeile, nicht in einer Datei)
  function Invoke-Ftp([string[]]$Argumente) {
    $sicher = { param($t) $t -replace '\\', '\\' -replace '"', '\"' }
    $konfig = "user = `"$(& $sicher $name):$(& $sicher $pass)`""
    $konfig | & curl.exe --silent --show-error --ssl-reqd --connect-timeout 20 --config - @Argumente
    if ($LASTEXITCODE -ne 0) { throw "FTP-Fehler (curl $LASTEXITCODE)" }
  }

  $basisUrl = "ftp://$Server/"
  $unter = ''
  $alle = @(Invoke-Ftp @('--list-only', $basisUrl) | Where-Object { $_ -and $_ -notin '.', '..' })
  # (Sieht der Zugang den Ordner darüber, liegen die Berichte eine Ebene tiefer)
  if ('eingang' -in $alle) {
    Write-Host 'Der FTP-Zugang sieht mehr als den Ordner „eingang“: Berichte werden aus „eingang“ geholt.'
    $unter = 'eingang/'
    $basisUrl += $unter
    $alle = @(Invoke-Ftp @('--list-only', $basisUrl) | Where-Object { $_ -and $_ -notin '.', '..' })
  }
  $liste = @($alle | Where-Object { $_ -match '^[0-9]{8}-[0-9a-f]{24}\.age$' })
  # (nur die Anzahl, keine Namen: So fällt auf, wenn der Zugang in einem anderen Ordner landet)
  $rest = @($alle | Where-Object { $_ -notin $liste -and $_ -notin '.htaccess', '.grenzen' })
  if ($rest.Count) {
    Write-Host "Übergangen: $($rest.Count) Einträge, die keine Berichte sind"
  }
  Write-Host "$($liste.Count) neue Berichte"
  foreach ($datei in $liste) {
    $ziel = Join-Path $ablage $datei
    Invoke-Ftp @('--output', $ziel, "$basisUrl$datei")
    if ((Get-Item $ziel).Length -gt 0) {
      Invoke-Ftp @('--quote', "DELE $unter$datei", "ftp://$Server/") | Out-Null
    }
  }
}

# Kommt gar nichts mehr, soll es auffallen (nur das Datum aus dem Dateinamen, sonst nichts)
$tage = @(Get-ChildItem $ablage, $archiv -Filter *.age | Where-Object { $_.Name -match '^[0-9]{8}-' } | ForEach-Object { $_.Name.Substring(0, 8) } | Sort-Object)
if ($tage.Count) {
  $letzter = [datetime]::ParseExact($tage[-1], 'yyyyMMdd', [Globalization.CultureInfo]::InvariantCulture)
  $seit = [Math]::Max(0, ((Get-Date).Date - $letzter).Days)
  Write-Host "Letzter Bericht: $($letzter.ToString('yyyy-MM-dd')), seit $seit Tagen kein neuer"
  if ($seit -ge 2) { Write-Host 'ACHTUNG: Keine Box meldet sich. In der Eltern-App jeder Box nachsehen, wann zuletzt gesendet wurde.' }
} else {
  Write-Host 'ACHTUNG: Es ist noch nie ein Bericht angekommen (oder das Archiv ist leer).'
}

$ordner = if ($NurAuswerten) { $archiv } else { $ablage }
if (-not (Get-ChildItem $ordner -Filter *.age)) {
  Write-Host 'Nichts auszuwerten.'
  exit 0
}
if ($Automatisch) {
  $berichte = Join-Path $projekt 'dev-data\diagnose-berichte'
  New-Item -ItemType Directory -Force $berichte | Out-Null
  $bericht = Join-Path $berichte "bericht-$(Get-Date -Format 'yyyy-MM-dd-HHmm').md"
} else {
  $bericht = Join-Path $basis 'bericht.md'
}
Start-Auswertung $ordner $bericht
if (-not $NurAuswerten) {
  Get-ChildItem $ablage -Filter *.age | Move-Item -Destination $archiv -Force
  Get-ChildItem $archiv -Filter *.age | Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-90) } | Remove-Item
}
