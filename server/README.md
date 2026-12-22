# Empfang der Diagnose-Berichte (eigener Webspace, all-inkl)

Die Box sendet einmal am Tag die Diagnose-Datei des Vortags, **verschlüsselt** mit dem öffentlichen
Schlüssel der Entwickler (age, post-quanten-sicher). Der Webspace ist nur ein Briefkasten mit Einwurfschlitz:
Er kann die Berichte nicht lesen, und über das Web kann niemand etwas abrufen.

```
Box ──HTTPS POST──▶ empfang.php ──▶ eingang/2026…-zufall.age ◀──FTPS── tools/diagnose-abholen.ps1 (nur dein PC)
```

Auf dem Webspace liegen **keine Passwörter**. In der Box steht nur die Adresse von `empfang.php` und der
öffentliche Schlüssel. Wer die Box oder das Programm zerlegt, findet nichts, womit er an das Konto oder an
fremde Berichte käme.

## 1. Schlüssel erzeugen (einmal, auf deinem PC)

```powershell
cargo run --release -- --diagnose-schluessel "$HOME\.zepobox-diagnose\diagnose-schluessel.age"
```

- Fragt zweimal nach einer Passphrase (mindestens 12 Zeichen). Der private Schlüssel wird damit verschlüsselt gespeichert.
- Gibt den **öffentlichen Schlüssel** aus (`age1pq1…`, sehr lang). Der kommt in die Box.
- Den privaten Schlüssel **nie** ins Repository, auf den Webspace oder auf eine Box legen. Sicherung z. B. auf einem USB-Stick.

## 2. Subdomain anlegen (KAS → Domain → Subdomain)

1. Neue Subdomain, z. B. `diagnose.deine-domain.de`.
2. Ziel-Ordner: `/zepobox-diagnose/web/`.
3. SSL: Let's-Encrypt-Zertifikat einschalten, „HTTPS erzwingen“ an.

## 3. Dateien hochladen (FTP mit deinem Haupt-Zugang)

```
/zepobox-diagnose/web/empfang.php
/zepobox-diagnose/web/pruefen.php     (nur für die Prüfung, danach löschen)
/zepobox-diagnose/web/.htaccess
/zepobox-diagnose/eingang/.htaccess
```

Der Ordner `eingang` liegt **neben** `web`, also außerhalb des Web-Ordners. Falls die Subdomain doch auf
`/zepobox-diagnose/` zeigt, sperrt `eingang/.htaccess` den Ordner trotzdem.

## 4. Prüfen

1. `https://diagnose.deine-domain.de/pruefen.php` aufrufen: Alle Zeilen müssen „ok“ zeigen.
2. `https://diagnose.deine-domain.de/empfang.php` im Browser: Es muss **405** kommen (nur POST erlaubt).
3. `https://diagnose.deine-domain.de/eingang/` und `…/web/`: **403** oder **404**.
4. **`pruefen.php` löschen.**

## 5. Protokolle des Webservers (Datenschutz)

KAS → Tools → Logfiles (bzw. Einstellungen der Domain/Subdomain):

- Für die Subdomain **„keine Logs“** wählen, oder die IP-Adresse kürzen bzw. anonymisieren lassen, falls angeboten.
- Beim Support nachfragen: „Werden für diese Subdomain IP-Adressen gespeichert, und wie lange?“
  `empfang.php` selbst speichert keine IP: nur für die Begrenzung (5 Berichte je Absender und Tag) einen
  Hash mit einem täglich neuen Zufallswert, der am nächsten Tag gelöscht wird.

## 6. Eigener FTP-Zugang nur für den Briefkasten (KAS → FTP → neuer FTP-Benutzer)

- Ordner: `/zepobox-diagnose/eingang/`. Damit sieht dieser Zugang nichts anderes vom Konto.
- Nur FTPS (verschlüsselt) verwenden. Den FTP-Server zeigt das KAS an.
- Dieser Zugang steht nur auf deinem PC (verschlüsselt für dein Windows-Konto), nie in der Box.

## 7. Abholen und auswerten (auf deinem PC)

```powershell
powershell -ExecutionPolicy Bypass -File tools\diagnose-abholen.ps1 -Einrichten
```

Das fragt einmal nach dem FTP-Server aus dem KAS, dem FTP-Zugang aus Schritt 6 und der Passphrase aus Schritt 1
und merkt sich alles verschlüsselt für dein Windows-Konto. Danach geht es ohne Nachfrage, auch als tägliche Aufgabe:

```powershell
powershell -ExecutionPolicy Bypass -File tools\diagnose-abholen.ps1 -Automatisch
```

Es holt alle Berichte, löscht sie danach auf dem
Webspace, entschlüsselt sie und schreibt den Bericht (mit `-Automatisch` nach `dev-data\diagnose-berichte`, sonst
`$HOME\.zepobox-diagnose\bericht.md`).
Jede Zeile wird dabei streng geprüft: Was nicht genau dem Format entspricht, wird verworfen.

Der Bericht kann für die automatische Verbesserung der Software weitergegeben werden. Sie enthält
nur Fehler-Nummern, Abläufe und Häufigkeiten.

## Was `empfang.php` tut

| | |
|---|---|
| Methode | nur POST, sonst 405 |
| Größe | höchstens 256 KB, sonst 413 |
| Inhalt | muss mit `age-encryption.org/v1` beginnen, sonst 400 |
| Absender | höchstens 5 Berichte je Tag (IP nur als Hash mit Tages-Zufall, am nächsten Tag weg), sonst 429 |
| Platz | höchstens 200 MB im Eingang, sonst 507 |
| Aufheben | Berichte älter als 90 Tage werden beim nächsten Empfang gelöscht |
| Antwort | 204 ohne Inhalt; die Box bekommt nichts zurück, was sie ausführen könnte |
| Dateiname | Empfangsdatum + Zufall, z. B. `20261221-3f9a….age` (ohne Bezug zur Box) |
