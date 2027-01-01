//! Eltern-App: Einstellungen › Sichere Verbindung (HTTPS) und der Rückweg von der Spotify-Anmeldung

use super::*;

pub(super) async fn get_tls(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let h = &web.https;
    let s = h.settings();
    let own = h.own();
    let box_names = h.identity().map(|i| i.names()).unwrap_or_default();
    Json(json!({
        "listening": h.listening(), "own": own, "boxNames": box_names, "boxValidTo": h.identity().map(|i| i.valid_to()),
        "only": s.only, "linkHost": s.link_host, "url": h.https_url(&host_name(&headers)),
        "linkUrl": (!s.link_host.is_empty()).then(|| h.https_url(&s.link_host)),
        "warning": h.warning(),
    }))
    .into_response()
}

/// Das Zertifikat der Box zum Installieren auf Handy und Computer. Ohne Anmeldung: Es ist öffentlich, und ein neues
/// Gerät soll es laden können, bevor es sich anmeldet
pub(super) async fn ca(State(web): Ctx) -> Response {
    let Some(id) = web.https.identity() else {
        return fail(StatusCode::NOT_FOUND, "HTTPS läuft auf der Box gerade nicht.");
    };
    (
        [(header::CONTENT_TYPE, "application/x-x509-ca-cert"), (header::CONTENT_DISPOSITION, "attachment; filename=\"ZePoBox.crt\"")],
        id.ca_pem().to_string(),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub(super) enum TlsBody {
    /// http auf https umleiten
    Only { on: bool },
    /// Name in QR-Code und Links
    Host { host: String },
    /// Eigenes Zertifikat (PEM)
    Upload { cert: String, key: String },
    /// Zurück zum Zertifikat der Box
    Box,
}

pub(super) async fn set_tls(State(web): Ctx, headers: HeaderMap, Json(b): Json<TlsBody>) -> Response {
    let token = match guard_eltern(&web, &headers) {
        Ok(token) => token,
        Err(r) => return r,
    };
    let h = &web.https;
    let saved = |r: std::io::Result<()>| r.map_or_else(internal, |()| ok());
    match b {
        TlsBody::Only { on: true } if !h.listening() => fail(StatusCode::CONFLICT, "HTTPS läuft auf der Box gerade nicht."),
        TlsBody::Only { on } => {
            let mut res = saved(h.set_only(on));
            // (gleich hier: Der nächste Aufruf kommt vielleicht schon über http)
            if !h.only() && sicheres_cookie(&headers) {
                cookie_tauschen(&mut res, &token, false);
            }
            res
        }
        TlsBody::Host { host } => match h.set_link_host(&host) {
            Ok(()) => ok(),
            Err(None) => bad("Das ist kein gültiger Name."),
            Err(Some(e)) => internal(e),
        },
        TlsBody::Upload { cert, key } => match h.install(&cert, &key) {
            Ok(info) => Json(json!({ "ok": true, "names": info.names })).into_response(),
            Err(e) => bad(&e),
        },
        TlsBody::Box => saved(h.back_to_box()),
    }
}

/// Rückkehr von Spotify (`https://<Box>/spotify-callback?code=…&state=…`). Der Browser schickt das Sitzungs-Cookie
/// bei einem Sprung von einer fremden Seite nicht mit; darum geht es in der Eltern-App weiter, die sich normal
/// anmeldet und den Code einlöst. Hinter dem „#“ kommt er in kein Protokoll.
pub(super) async fn spotify_callback(req: Request) -> Response {
    let query = req.uri().query().unwrap_or_default();
    let target = if query.is_empty() || query.len() > 4000 { "/#/spotify".to_string() } else { format!("/#spotify-back?{query}") };
    match HeaderValue::from_str(&target) {
        Ok(v) => (StatusCode::SEE_OTHER, [(header::LOCATION, v)]).into_response(),
        Err(_) => bad("Ungültige Adresse"),
    }
}

/// Der Name aus dem Host-Kopf ohne Port (in `protect` geprüft)
pub(super) fn host_name(headers: &HeaderMap) -> String {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default().trim().to_ascii_lowercase();
    match host.rsplit_once(':') {
        Some((name, port)) if !name.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name.to_string(),
        _ => host,
    }
}

/// Rücksprung-Adresse für Spotify. Sie muss Zeichen für Zeichen in der Spotify-App der Eltern stehen, darum bleibt es
/// bei der Adresse vom Einrichten, solange die Box noch so heißt. true: Sie hat sich seitdem geändert
pub(super) fn redirect(web: &Web, headers: &HeaderMap) -> (String, bool) {
    let stored = crate::spotify_search::load(&web.config.spotify.search_file).map(|k| k.redirect_host).unwrap_or_default();
    let ours = |h: &str| web.https.knows(h) || web.https.identity().is_some_and(|i| i.names().iter().any(|n| n == h));
    if !stored.is_empty() && ours(&stored) {
        return (format!("{}/spotify-callback", web.https.https_url(&stored)), false);
    }
    (format!("{}/spotify-callback", web.https.https_url(&redirect_host(web, headers))), !stored.is_empty())
}

/// Am besten der Name mit gültigem eigenem Zertifikat (dann warnt der Browser nicht), sonst die gerade offene Adresse
pub(super) fn redirect_host(web: &Web, headers: &HeaderMap) -> String {
    let link = web.https.settings().link_host;
    if !link.is_empty() && web.https.own().is_some_and(|o| o.valid_now() && o.covers(&link)) { link } else { host_name(headers) }
}
