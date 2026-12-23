//! Die Rolle der Eltern: eine echte Anmeldung an der Eltern-Seite dieser Box und dieselben Aufrufe wie vom Handy.
//! Fragt nur 127.0.0.1.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use crate::auth::{Auth, csrf_of};

pub struct Eltern {
    http: reqwest::Client,
    basis: String,
    auth: Auth,
    sitzung: Mutex<String>,
}

impl Eltern {
    pub fn new(port: u16, auth: Auth) -> Eltern {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(45)).no_proxy().user_agent("ZePoBox-Selbsttest").build().unwrap_or_default();
        Eltern { http, basis: format!("http://127.0.0.1:{port}"), auth, sitzung: Mutex::new(String::new()) }
    }

    fn sitzung(&self) -> String {
        self.sitzung.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub async fn anmelden(&self) -> bool {
        if self.sitzung().is_empty() {
            let Some(s) = self.auth.redeem(&self.auth.magic_link()) else { return false };
            *self.sitzung.lock().unwrap_or_else(|e| e.into_inner()) = s;
        }
        self.hole("/api/state").await.0 == 200
    }

    pub async fn abmelden(&self) {
        let s = std::mem::take(&mut *self.sitzung.lock().unwrap_or_else(|e| e.into_inner()));
        if !s.is_empty() {
            self.auth.logout(&s);
        }
    }

    /// Ein Aufruf. Ergebnis: Status (0: keine Antwort) und Inhalt (Null: kein JSON)
    pub async fn ruf(&self, art: &str, pfad: &str, cookie: bool, csrf: bool, inhalt: Option<&Value>) -> (u16, Value) {
        let art = reqwest::Method::from_bytes(art.as_bytes()).unwrap_or(reqwest::Method::GET);
        let sitzung = self.sitzung();
        let mut r = self.http.request(art, format!("{}{pfad}", self.basis));
        if cookie {
            r = r.header("cookie", format!("zepobox={sitzung}"));
        }
        if csrf {
            r = r.header("x-csrf", csrf_of(&sitzung));
        }
        if let Some(i) = inhalt {
            r = r.json(i);
        }
        match r.send().await {
            Ok(a) => {
                let status = a.status().as_u16();
                let bytes = a.bytes().await.unwrap_or_default();
                (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
            }
            Err(_) => (0, Value::Null),
        }
    }

    pub async fn hole(&self, pfad: &str) -> (u16, Value) {
        self.ruf("GET", pfad, true, false, None).await
    }

    pub async fn schicke(&self, pfad: &str, inhalt: &Value) -> (u16, Value) {
        self.ruf("POST", pfad, true, true, Some(inhalt)).await
    }

    pub async fn lege(&self, pfad: &str, inhalt: &Value) -> (u16, Value) {
        self.ruf("PUT", pfad, true, true, Some(inhalt)).await
    }

    pub async fn steuern(&self, was: &str, wert: Option<i64>, id: Option<&str>) -> bool {
        self.schicke("/api/control", &json!({ "action": was, "value": wert, "id": id })).await.0 == 200
    }
}
