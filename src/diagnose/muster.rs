//! Meldungen von Soloist und mpv: freier Text, in dem oft die Ursache steht, aber auch Gerätename, Adressen
//! oder Titel. Daraus wird auf der Box entweder eine **Muster-Nummer** (bekannte Meldung) oder ein **Abdruck**:
//! nur Wörter aus der festen `WORTLISTE` bleiben stehen, Zahlen werden „#“, alles andere „‹›“.
//!
//! Die Wortliste ändert sich nur mit Eintrag in docs/diagnose-konzept.md.

use super::ereignis::Muster;

/// Technische Wörter, die in einem Abdruck stehen dürfen (klein geschrieben)
pub const WORTLISTE: &[&str] = &[
    "abort", "aborted", "access", "address", "addr", "alsa", "already", "api", "app", "audio", "auth", "authenticate",
    "authenticated", "authentication", "authorization", "available", "backend", "bad", "bind", "bluetooth", "broken",
    "buffer", "buffering", "busy", "cache", "can", "cannot", "certificate", "channel", "client", "close", "closed",
    "code", "codec", "command", "config", "connect", "connected", "connection", "context", "could", "credentials",
    "data", "decode", "decoder", "demuxer", "denied", "device", "disconnected", "dns", "download", "drop", "dropped",
    "empty", "end", "eof", "err", "error", "event", "exceeded", "expired", "fail", "failed", "failure", "fatal",
    "file", "format", "found", "frame", "from", "handshake", "header", "host", "http", "https", "init",
    "initialization", "initialize", "input", "internal", "invalid", "io", "json", "key", "killed", "limit", "load",
    "loading", "lock", "lookup", "lost", "memory", "missing", "network", "no", "node", "not", "ok", "open", "out",
    "output", "panic", "parse", "pause", "permission", "pipe", "pipewire", "play", "playback", "player", "played",
    "port", "premium", "protocol", "pulse", "pulseaudio", "queue", "rate", "read", "ready", "reason", "received",
    "recognized", "refused", "remote", "request", "reset", "resolve", "resource", "response", "retry", "retrying",
    "running", "sample", "server", "session", "sink", "socket", "spotify", "start", "started", "starting", "state",
    "status", "stop", "stopped", "stream", "subscription", "system", "target", "temporarily", "temporary", "the",
    "thread", "timed", "timeout", "tls", "to", "token", "too", "track", "unable", "unauthorized", "underrun",
    "unexpected", "unknown", "unreachable", "unrecognized", "unsupported", "user", "valid", "video", "warn",
    "warning", "websocket", "while", "with", "write", "wrong", "ws",
];

/// Höchstens so viele Wörter hat ein Abdruck
const MAX_WOERTER: usize = 20;

/// Bekannte Meldung erkennen
pub fn erkennen(text: &str) -> Muster {
    let t = text.to_lowercase();
    let hat = |w: &[&str]| w.iter().any(|x| t.contains(x));
    if hat(&["premium"]) {
        Muster::KeinPremium
    } else if hat(&["api key", "api_key", "apikey", "invalid key"]) {
        Muster::Schluessel
    } else if hat(&["expired"]) {
        Muster::Abgelaufen
    } else if hat(&["authentic", "unauthorized", "credentials"]) {
        Muster::Anmeldung
    } else if hat(&["rate limit", "too many requests", " 429"]) {
        Muster::RateLimit
    } else if hat(&["dns", "resolve", "lookup"]) {
        Muster::Dns
    } else if hat(&["timed out", "timeout"]) {
        Muster::Zeitueberschreitung
    } else if hat(&["connection refused", "connection reset", "network", "unreachable", "disconnected"]) {
        Muster::Netz
    } else if hat(&["unrecognized file format", "unsupported", "codec"]) {
        Muster::Format
    } else if hat(&["no audio or video data", "no data"]) {
        Muster::KeineDaten
    } else if hat(&["loading failed", "failed to open", "http error"]) {
        Muster::LadenFehlgeschlagen
    } else if hat(&["pipewire", "pulse", "alsa", "audio output", "sink", "underrun"]) {
        Muster::Audio
    } else if hat(&["no such file", "not found"]) {
        Muster::DateiFehlt
    } else {
        Muster::Unbekannt
    }
}

/// Lohnt es sich, diese Zeile von Soloist zu speichern? (nur Warnungen und Fehler)
pub fn wichtig(text: &str) -> bool {
    let t = text.to_lowercase();
    ["error", "warn", "fail", "fatal", "panic", "expired", "unable", "cannot", "denied", "refused", "timeout", "timed out"]
        .iter()
        .any(|w| t.contains(w))
}

/// Abdruck einer Meldung: nur Wörter aus der Wortliste, Zahlen als „#“, alles andere „‹›“
pub fn abdruck(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for roh in text.split_whitespace() {
        // Adressen, Pfade und Kennungen ganz weg
        let wort_ist_adresse = roh.contains("://") || roh.starts_with('/') || roh.contains('@') || roh.contains('\\');
        let teile: Vec<String> = if wort_ist_adresse {
            vec![String::new()]
        } else {
            roh.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect()
        };
        for teil in teile {
            if teil.is_empty() && !wort_ist_adresse {
                continue;
            }
            let neu = if !teil.is_empty() && teil.chars().all(|c| c.is_ascii_digit()) {
                "#"
            } else if let Some(w) = WORTLISTE.iter().find(|w| **w == teil) {
                w
            } else {
                "‹›"
            };
            if out.last() == Some(&neu) && (neu == "‹›" || neu == "#") {
                continue;
            }
            out.push(neu);
            if out.len() >= MAX_WOERTER {
                return out.join(" ");
            }
        }
    }
    out.join(" ")
}

/// Ist das ein gültiger Abdruck? (für die Prüfung der Datei)
pub fn abdruck_ok(text: &str) -> bool {
    let woerter: Vec<&str> = text.split(' ').collect();
    woerter.len() <= MAX_WOERTER && woerter.iter().all(|w| *w == "#" || *w == "‹›" || WORTLISTE.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen_und_adressen_verschwinden() {
        // erfundene Beispiele
        let a = abdruck("ERROR audio: pipewire stream error: no target node 'Kinderzimmer Box von Lea'");
        assert_eq!(a, "error audio pipewire stream error no target node ‹›");
        assert!(abdruck_ok(&a));
        let a = abdruck("failed to connect to https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC after 3 retries");
        assert!(!a.contains("open") || a.contains("‹›"));
        assert!(!a.contains("4ulu"));
        assert!(abdruck_ok(&a));
        let a = abdruck("Gerät „Hörbox für Mia“ (192.168.178.23) meldet: 12345");
        assert!(!a.to_lowercase().contains("mia"));
        assert!(!a.contains("192"));
        assert!(abdruck_ok(&a));
    }

    #[test]
    fn bekannte_meldungen() {
        assert_eq!(erkennen("Failed to authenticate: bad credentials"), Muster::Anmeldung);
        assert_eq!(erkennen("loading failed"), Muster::LadenFehlgeschlagen);
        assert_eq!(erkennen("unrecognized file format"), Muster::Format);
        assert_eq!(erkennen("dns lookup failed"), Muster::Dns);
        assert_eq!(erkennen("irgendwas"), Muster::Unbekannt);
        assert!(wichtig("WARN something"));
        assert!(!wichtig("INFO started session"));
    }

    #[test]
    fn wortliste_ohne_doppelte_und_klein() {
        for (i, w) in WORTLISTE.iter().enumerate() {
            assert_eq!(*w, w.to_lowercase());
            assert!(!WORTLISTE[..i].contains(w), "doppelt: {w}");
        }
    }
}
