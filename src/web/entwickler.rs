//! Poweruser-Modus einschalten (tools/poweruser.ps1). Ohne eine Freigabe, die mit dem Schlüssel des Entwicklers
//! unterschrieben ist, passiert hier nichts; auf der Eltern-Seite gibt es dafür keinen Knopf.

use super::*;
use crate::entwickler::{self, Freigabe};

pub fn freigabe_datei(config: &Config) -> std::path::PathBuf {
    config.data_dir.join("poweruser-freigabe.json")
}

/// Hat die Box gerade Testdaten? Dann bringt das normale Update den Stand davor zurück
pub fn testmodus() -> bool {
    entwickler::eingeschaltet()
}

pub async fn stand(State(web): Ctx, headers: HeaderMap) -> Response {
    // (mit CSRF-Token: Die Zahl soll keine fremde Seite holen und damit eine offene ungültig machen)
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let kennung = entwickler::kennung();
    let moeglich = entwickler::moeglich() && kennung.is_some();
    let zahl = moeglich.then(entwickler::neue_zahl);
    Json(json!({ "moeglich": moeglich, "an": entwickler::eingeschaltet(), "kennung": if moeglich { kennung } else { None }, "zahl": zahl })).into_response()
}

pub async fn einschalten(State(web): Ctx, headers: HeaderMap, Json(f): Json<Freigabe>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    // (die Antwort verrät nicht, woran es lag; das steht im Protokoll der Box)
    if !entwickler::zahl_einloesen(&f.zahl) {
        log::warn!("Poweruser: Freigabe zu einer fremden oder alten Anfrage");
        return fail(StatusCode::FORBIDDEN, "Nicht freigegeben.");
    }
    if let Err(e) = f.pruefen(true) {
        log::warn!("Poweruser: Freigabe abgelehnt ({e:?})");
        return fail(StatusCode::FORBIDDEN, "Nicht freigegeben.");
    }
    if web.config.simulate {
        return ok();
    }
    if let Err(e) = state::write_private(&freigabe_datei(&web.config), &serde_json::to_vec(&f).unwrap_or_default()) {
        return internal(e);
    }
    match tokio::process::Command::new("systemctl").args(["start", "--no-block", "zepobox-poweruser.service"]).status().await {
        Ok(s) if s.success() => {
            let _ = web.remote.send(Remote::Updating);
            ok()
        }
        Ok(s) => internal(format!("systemctl start zepobox-poweruser: {s}")),
        Err(e) => internal(e),
    }
}
