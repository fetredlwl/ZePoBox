//! Steuerung des Selbsttests vom PC des Entwicklers (tools/poweruser.ps1). Gibt es nur im Testpaket; Anmeldung und
//! Schutz wie bei allen anderen Aufrufen. Antworten sind feste Wörter und Zahlen, nie Namen oder Titel.

use super::*;
use crate::diagnose::ereignis::{Bereich, Test};
use crate::poweruser::{Auftrag, steuer};

pub async fn stand(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let Some(s) = steuer() else { return fail(StatusCode::NOT_FOUND, "Aus") };
    let mut v = s.uebersicht();
    let snap = web.shared.read().map(|s| s.clone()).unwrap_or_default();
    v["display"] = serde_json::to_value(s.finger.lage().await).unwrap_or_default();
    v["wiedergabe"] = json!({ "zustand": snap.state, "quelle": snap.source, "spotify": snap.spotify, "stelle_s": snap.position_ms / 1000, "lautstaerke": snap.volume });
    v["version"] = json!(crate::diagnose::ereignis::kopf_version(&installed_version()));
    Json(v).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Befehl {
    /// Jetzt eine ganze Runde
    Runde,
    /// Nur dieser Test
    Test(Test),
    /// Der Test `titel_lang` mit dieser Playlist
    Lang(String),
    /// Nach dem laufenden Test aufhören
    Stopp,
    /// Von Stunde bis Stunde von selbst testen
    Stunden(u32, u32),
    Tippe(f32, f32),
    Halte(f32, f32, u64),
    Wische(f32, f32, f32, f32),
    /// Diagnose jetzt senden
    Senden,
    /// Neuestes Testpaket holen
    Neu,
}

pub async fn befehl(State(web): Ctx, headers: HeaderMap, Json(b): Json<Befehl>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let Some(s) = steuer() else { return fail(StatusCode::NOT_FOUND, "Aus") };
    let da = match b {
        Befehl::Runde => {
            s.beauftragen(Auftrag::Runde);
            true
        }
        Befehl::Test(t) => {
            s.beauftragen(Auftrag::Test(t));
            true
        }
        Befehl::Lang(a) => {
            // (die Adresse steht nie in einer Antwort, im Protokoll oder im Bericht)
            let Some(uri) = spotify_uri_from(a.trim()).filter(|u| crate::titel::playlist_id(u).is_some()) else { return fail(StatusCode::BAD_REQUEST, "Keine Playlist") };
            crate::poweruser::messung::adresse_setzen(Some(uri));
            s.beauftragen(Auftrag::Test(Test::TitelLang));
            true
        }
        Befehl::Stopp => {
            s.anhalten();
            true
        }
        Befehl::Stunden(von, bis) => {
            s.stunden(von, bis);
            true
        }
        Befehl::Tippe(x, y) => s.finger.tippe(x, y).await,
        Befehl::Halte(x, y, ms) => s.finger.halte(x, y, ms.min(10_000)).await,
        Befehl::Wische(a, b, c, d) => s.finger.wische((a, b), (c, d)).await,
        Befehl::Senden => {
            if web.config.simulate {
                return fail(StatusCode::SERVICE_UNAVAILABLE, "Simulation");
            }
            match crate::diagnose::problem_melden(Bereich::Sonstiges).await {
                Ok(()) => true,
                Err(e) => return fail(StatusCode::SERVICE_UNAVAILABLE, e),
            }
        }
        Befehl::Neu => web.config.simulate || tokio::process::Command::new("systemctl").args(["start", "--no-block", "zepobox-poweruser.service"]).status().await.is_ok_and(|s| s.success()),
    };
    if da { ok() } else { fail(StatusCode::SERVICE_UNAVAILABLE, "Keine Antwort") }
}
