<#
  ZePoBox – Diagnose-Berichte vom Webspace abholen und auswerten.

  - Holt alle *.age aus dem FTP-Ordner „eingang“ (nur FTPS, verschlüsselt) und löscht sie danach dort.
  - Der FTP-Zugang wird beim ersten Mal abgefragt und nur für dieses Windows-Konto verschlüsselt
    gespeichert (DPAPI) unter $HOME\.zepobox-diagnose\ftp.xml. Er steht nie im Repository.
  - Danach wertet „zepobox --diagnose-auswerten“ die Berichte aus (fragt nach der Passphrase
    des privaten Schlüssels) und schreibt bericht.md.

  Aufruf (im Ordner des Repositorys):
    powershell -ExecutionPolicy Bypass -File tools\diagnose-abholen.ps1 -Server ftp.beispiel.de
  Optional: -Schluessel <Pfad zur diagnose-schluessel.age>  -NurAuswerten  -ZugangNeu
#>
param(
  [string]$Server = '',
  [string]$Schluessel = "$HOME\.zepobox-diagnose\diagnose-schluessel.age",
  [switch]$NurAuswerten,
  [switch]$ZugangNeu
)
$ErrorActionPreference = 'Stop'

$basis = Join-Path $HOME '.zepobox-diagnose'
$ablage = Join-Path $basis 'berichte'
$zugangDatei = Join-Path $basis 'ftp.xml'
$serverDatei = Join-Path $basis 'server.txt'
New-Item -ItemType Directory -Force $ablage | Out-Null

if (-not $NurAuswerten) {
  if ($Server) { Set-Content -Encoding utf8 $serverDatei $Server }
  elseif (Test-Path $serverDatei) { $Server = (Get-Content $serverDatei -Raw).Trim() }
  if (-not $Server) { throw 'Bitte einmal -Server <FTP-Server> angeben (z. B. der Server aus dem KAS).' }

  if ($ZugangNeu -or -not (Test-Path $zugangDatei)) {
    Get-Credential -Message 'FTP-Zugang NUR für den Ordner „eingang“' | Export-Clixml $zugangDatei
  }
  $zugang = Import-Clixml $zugangDatei
  $name = $zugang.UserName
  $pass = $zugang.GetNetworkCredential().Password

  # Zugangsdaten über stdin an curl (nicht auf der Kommandozeile, nicht in einer Datei)
  function Invoke-Ftp([string[]]$Argumente) {
    $konfig = "user = `"$($name -replace '"', '\"'):$($pass -replace '"', '\"')`""
    $konfig | & curl.exe --silent --show-error --ssl-reqd --config - @Argumente
    if ($LASTEXITCODE -ne 0) { throw "FTP-Fehler (curl $LASTEXITCODE)" }
  }

  $basisUrl = "ftp://$Server/"
  $liste = Invoke-Ftp @('--list-only', $basisUrl) | Where-Object { $_ -match '^[0-9]{8}-[0-9a-f]{24}\.age$' }
  Write-Host "$(@($liste).Count) neue Berichte"
  foreach ($datei in $liste) {
    $ziel = Join-Path $ablage $datei
    Invoke-Ftp @('--output', $ziel, "$basisUrl$datei")
    if ((Get-Item $ziel).Length -gt 0) {
      Invoke-Ftp @('--quote', "DELE $datei", $basisUrl) | Out-Null
    }
  }
}

if (-not (Test-Path $Schluessel)) { throw "Privater Schlüssel nicht gefunden: $Schluessel" }
$bericht = Join-Path $basis 'bericht.md'
& cargo run --release --quiet -- --diagnose-auswerten $ablage --schluessel $Schluessel --ausgabe $bericht
if ($LASTEXITCODE -eq 0) { Write-Host "Bericht: $bericht" }
