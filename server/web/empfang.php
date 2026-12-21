<?php
/*
 * ZePoBox – Empfang der Diagnose-Berichte (Briefkasten mit Einwurfschlitz)
 *
 * - Nimmt nur POST mit einem age-verschlüsselten Bericht an und antwortet leer (204).
 * - Speichert außerhalb des Web-Ordners (../eingang). Über das Web gibt es keinen Lese-Weg.
 * - Enthält keine Passwörter oder Zugangsdaten. Abholen nur per FTP mit einem eigenen Zugang.
 * - IP-Adressen werden nicht gespeichert: nur für die Begrenzung je Absender als Hash mit einem täglich
 *   neuen Zufallswert, am nächsten Tag gelöscht.
 *
 * Anleitung: server/README.md im Repository der ZePoBox.
 */
declare(strict_types=1);

const EINGANG = __DIR__ . '/../eingang';
const MAX_GROESSE = 262144;               // 256 KB je Bericht
const MAX_EINGANG = 200 * 1024 * 1024;    // 200 MB insgesamt
const MAX_JE_TAG = 5;                     // Berichte je Absender und Tag
const AUFHEBEN_TAGE = 90;
const AGE_KENNUNG = "age-encryption.org/v1\n";

header('Cache-Control: no-store');
header('X-Content-Type-Options: nosniff');
header('Content-Type: text/plain; charset=utf-8');

function ende(int $code): void
{
    http_response_code($code);
    exit;
}

if (($_SERVER['REQUEST_METHOD'] ?? '') !== 'POST') {
    header('Allow: POST');
    ende(405);
}
$laenge = (int)($_SERVER['CONTENT_LENGTH'] ?? 0);
if ($laenge <= 0 || $laenge > MAX_GROESSE) {
    ende(413);
}
$daten = file_get_contents('php://input', false, null, 0, MAX_GROESSE + 1);
if (!is_string($daten) || strlen($daten) > MAX_GROESSE || strncmp($daten, AGE_KENNUNG, strlen(AGE_KENNUNG)) !== 0) {
    ende(400);
}
if (!is_dir(EINGANG) && !@mkdir(EINGANG, 0700, true)) {
    ende(500);
}

// Begrenzung je Absender
$grenzen = EINGANG . '/.grenzen';
if (!is_dir($grenzen) && !@mkdir($grenzen, 0700)) {
    ende(500);
}
$heute = gmdate('Ymd');
$salzdatei = $grenzen . '/salz-' . $heute;
if (!is_file($salzdatei)) {
    // neuer Tag: Zähler und Zufallswert von gestern weg
    foreach (glob($grenzen . '/*') ?: [] as $alt) {
        @unlink($alt);
    }
    file_put_contents($salzdatei, bin2hex(random_bytes(32)), LOCK_EX);
}
$salz = (string)@file_get_contents($salzdatei);
$zaehler = $grenzen . '/' . hash_hmac('sha256', (string)($_SERVER['REMOTE_ADDR'] ?? ''), $salz);
$n = is_file($zaehler) ? (int)@file_get_contents($zaehler) : 0;
if ($n >= MAX_JE_TAG) {
    ende(429);
}
file_put_contents($zaehler, (string)($n + 1), LOCK_EX);

// Alte Berichte löschen, Platz prüfen
$gesamt = 0;
$grenze = time() - AUFHEBEN_TAGE * 86400;
foreach (glob(EINGANG . '/*.age') ?: [] as $f) {
    $m = @filemtime($f);
    if ($m !== false && $m < $grenze) {
        @unlink($f);
        continue;
    }
    $gesamt += (int)@filesize($f);
}
if ($gesamt + strlen($daten) > MAX_EINGANG) {
    ende(507);
}

// Speichern: Empfangsdatum + Zufall als Name
$name = $heute . '-' . bin2hex(random_bytes(12)) . '.age';
if (file_put_contents(EINGANG . '/' . $name, $daten, LOCK_EX) === false) {
    ende(500);
}
@chmod(EINGANG . '/' . $name, 0600);
ende(204);
