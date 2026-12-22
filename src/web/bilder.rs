//! Eltern-Seite › Start- und Wartungsbilder: Auswahl, Vorschau, eigenes Foto. Gewählt wird in `/api/settings`.

use super::*;
use crate::bilder::{self, Anlass};

pub async fn liste(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let szenen: Vec<Value> = bilder::liste().iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
    Json(json!({ "szenen": szenen, "foto": bilder::foto_lesen(&web.config.bilder_dir()).is_some() })).into_response()
}

/// Eine Szene (`burg.svg`) oder das eigene Foto (`eigenes.jpg`), ohne Namen: für die Auswahl
pub async fn datei(State(web): Ctx, headers: HeaderMap, Path(name): Path<String>) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    if name == "eigenes.jpg" {
        return match bilder::foto_lesen(&web.config.bilder_dir()) {
            Some(jpeg) => ([(header::CONTENT_TYPE, "image/jpeg")], jpeg).into_response(),
            None => fail(StatusCode::NOT_FOUND, "Kein Bild"),
        };
    }
    match name.strip_suffix(".svg").and_then(bilder::szene_svg) {
        Some(svg) => ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "private, max-age=86400")], svg).into_response(),
        None => fail(StatusCode::NOT_FOUND, "Kein Bild"),
    }
}

#[derive(Deserialize)]
pub struct Vorschau {
    bild: String,
    anlass: String,
}

/// So sieht es am Display aus, mit dem Namen der Box
pub async fn vorschau(State(web): Ctx, headers: HeaderMap, axum::extract::Query(v): axum::extract::Query<Vorschau>) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let Some(anlass) = Anlass::aus(&v.anlass) else { return bad("Unbekannte Vorschau") };
    let foto = (v.bild == bilder::EIGENES).then(|| bilder::foto_lesen(&web.config.bilder_dir())).flatten();
    if foto.is_none() && !bilder::gibt_es(&v.bild) {
        return fail(StatusCode::NOT_FOUND, "Kein Bild");
    }
    let name = web.shared.read().map(|s| s.box_name.clone()).unwrap_or_default();
    let png = tokio::task::spawn_blocking(move || bilder::malen(&v.bild, foto.as_deref(), &name, anlass, 800, 480).and_then(|b| b.png().ok())).await;
    match png {
        Ok(Some(png)) => ([(header::CONTENT_TYPE, "image/png")], png).into_response(),
        _ => fail(StatusCode::INTERNAL_SERVER_ERROR, "Das hat nicht geklappt."),
    }
}

/// Eigenes Foto (JPG, PNG oder WebP)
pub async fn foto_neu(State(web): Ctx, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let dir = web.config.bilder_dir();
    match tokio::task::spawn_blocking(move || bilder::foto_speichern(&dir, &body)).await {
        Ok(Ok(())) => {
            let _ = web.remote.send(Remote::StartPicture);
            ok()
        }
        Ok(Err(e)) => {
            log::info!("Eigenes Startbild: {e:#}");
            bad("Das Bild lässt sich nicht lesen (JPG, PNG oder WebP, höchstens 8000 Pixel breit).")
        }
        Err(e) => internal(e),
    }
}

pub async fn foto_weg(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    bilder::foto_loeschen(&web.config.bilder_dir());
    let _ = web.remote.send(Remote::StartPicture);
    ok()
}
