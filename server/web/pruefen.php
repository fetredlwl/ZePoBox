<?php
/*
 * ZePoBox – Einmal-Prüfung des Webspace für den Diagnose-Empfang.
 * Aufrufen, Ergebnis ansehen, DANACH DIESE DATEI LÖSCHEN.
 * Zeigt nur ja/nein, keine Pfade und keine Konto-Daten.
 */
declare(strict_types=1);
header('Content-Type: text/plain; charset=utf-8');
header('Cache-Control: no-store');

$eingang = __DIR__ . '/../eingang';
$ok = fn(bool $b): string => $b ? 'ok  ' : 'NEIN';

echo "ZePoBox – Prüfung des Diagnose-Empfangs\n\n";
echo $ok(PHP_VERSION_ID >= 70400) . "  PHP 7.4 oder neuer (" . PHP_MAJOR_VERSION . '.' . PHP_MINOR_VERSION . ")\n";
echo $ok(function_exists('random_bytes') && function_exists('hash_hmac')) . "  Zufall und Hash verfügbar\n";
$https = (!empty($_SERVER['HTTPS']) && $_SERVER['HTTPS'] !== 'off') || (($_SERVER['HTTP_X_FORWARDED_PROTO'] ?? '') === 'https');
echo $ok($https) . "  Aufruf über HTTPS\n";

$da = is_dir($eingang) || @mkdir($eingang, 0700, true);
echo $ok($da) . "  Ordner eingang vorhanden oder anlegbar\n";
$test = $eingang . '/pruefung-' . bin2hex(random_bytes(4)) . '.tmp';
$schreiben = $da && @file_put_contents($test, 'test') === 4;
echo $ok($schreiben) . "  PHP darf in eingang schreiben\n";
if ($schreiben) {
    @unlink($test);
}

$web = realpath($_SERVER['DOCUMENT_ROOT'] ?? __DIR__) ?: __DIR__;
$ein = realpath($eingang) ?: $eingang;
$aussen = strpos($ein . '/', rtrim($web, '/') . '/') !== 0;
echo $ok($aussen) . "  eingang liegt außerhalb des Web-Ordners\n";
if (!$aussen) {
    echo "      → Dann muss eingang/.htaccess („Require all denied“) greifen: im Browser eingang/ aufrufen, es muss 403 kommen.\n";
}

echo "\nWenn alles „ok“ ist: diese Datei (pruefen.php) jetzt löschen.\n";
