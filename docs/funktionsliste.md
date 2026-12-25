# Funktionsliste: ZePoBox gegenüber dem MuPiBox-Fork

Stand: 23.12.2026. Grundlage: Handbuch des Forks (Inhaltsverzeichnis), die Seiten der Eltern-App (`schema.json`),
die Display-Seiten (`frontend-box`), die Display-Prüfung (`tools/display-check`, Regeln R1–R18) und die
Home-Assistant-Schnittstelle (`ha/ha-api.ts`). Maßstab: **wie bei der MuPiBox**; anders nur, wenn es einfacher,
leichter zu bedienen oder stabiler ist.

Was noch fehlt, steht gesammelt in [fehlt-gegenueber-mupibox.md](fehlt-gegenueber-mupibox.md).

**Geprüft durch** nennt zu jeder fertigen Funktion, was bei jedem Bau von selbst prüft: `Test` (Programmtest), `Selbsttest`
(die Box bedient sich selbst, [poweruser-konzept.md](poweruser-konzept.md)), `Browser` (Ablauf in der Eltern-App), `Seite` (öffnet sich
ohne Fehler), `Bild` (Display-Bild), `Datei` (Skript). `von Hand` sagt, was nur ein Mensch prüfen kann. Neue Funktion: Zeile
mit Test eintragen, sonst schlägt der Bau fehl (`node tests/uebersicht.mjs`, Regeln in [testkonzept.md](testkonzept.md)).

Zeichen: ✅ fertig · 🧩 aufwendig, eigene Stufe (noch offen) · ➖ entfällt (Entscheidung 20.12.2026)

Geprüft am PC: Display-Bilder (`zepobox --screenshots`) neben den Bildern aus dem Handbuch des Forks, Eltern-App im Browser
(Ersatz-Abspieler, erfundene Beispiele). Auf der Box selbst noch nicht geprüft: siehe [sd-karte.md](sd-karte.md).

## Display

| Funktion (Fork) | ZePoBox | Bemerkung | Geprüft durch |
|---|---|---|---|
| Startseite: Reiter Hörspiele/Musik/Sonstiges, Bühne, Name vorlesen, Leiste | ✅ | Bilder wie Handbuch | Selbsttest: reiter, kachel_oeffnen · Test: namen_vorlesen_nur_wenn_erlaubt · Bild: start, start-vorlesen, start-breite-leiste |
| „Weiterhören“ (Verlauf-Knopf) | ✅ | | Selbsttest: weiterhoeren · Test: weiterhoeren_antippen, b03_zurueck_merkt_die_stelle, b30_ausgehoertes_album_beginnt_von_vorn |
| Albumliste eines Künstlers, Folgen eines Podcasts mit Fortschritt | ✅ | auch für einen ganzen Spotify-Künstler als eine Kachel: seine Alben von A bis Z, gemerkt auf der Karte, höchstens alle 6 Stunden aufgefrischt (braucht die Spotify-Suche; ohne sie spielt die Kachel gleich los) | Test: artist_opens_albums_and_songs, episodes_marks_and_choice · Selbsttest: folgen · Bild: albumliste, folgen |
| Cover | ✅ | bis zu 2000 auf der SD-Karte wie im Fork, bleiben über Neustart und Update; Laden, Verkleinern und Auspacken laufen neben der Bedienung, zuerst die sichtbaren | Test: big_covers_get_small, pictures_survive_a_restart, visible_pictures_first, old_pictures_go_first, usable_while_pictures_load |
| Player: Cover, Zeit, leiser/Pause/lauter, Titel zurück/vor, spulen | ✅ | spulen ±30 s | Selbsttest: player_knoepfe, titel_wechsel, vorspulen · Test: spulen_und_zurueck_bei_spotify, spulen_bei_folge_und_radio, knoepfe_am_display · Bild: player |
| Zufall-Knopf im Player, Zurück im Player (weiterspielen oder beenden) | ✅ | wie im Fork | Test: zufall_am_display, titel_antippen_bei_zufall_bleibt_gemischt · Selbsttest: player_knoepfe |
| Podcast-Folgen auf der Box speichern | ✅ | die neuesten von selbst oder einzelne; ohne Netz zeigt der Ordner nur sie. Nur Podcasts und ARD-Folgen, die das Speichern erlauben | Test: newest_come_and_old_ones_go, only_what_may_be_kept, kaputte_liste_ueberlebt_neustart |
| Titelliste („3 / 8“) | ✅ | zum Durchwischen; bei Alben und Playlists gleich alle Titel (bei Spotify geholt und gemerkt), sonst aus Soloists Warteschlange ohne Gesamtzahl; Lieder eigener Playlists lassen sich an ihren Platz ziehen, auch bei Spotify (Schalter der Eltern), sonst ein kindgerechter Hinweis; auf der Box zu prüfen | Selbsttest: titel_liste, titel_reihenfolge · Test: titelliste_zeigt_gleich_alle, titelliste_waechst_nach_dem_start, titelliste_wischen, titelzeilen_bleiben_stehen, titelliste_bleibt_in_der_reihenfolge_des_albums, playlist_zeigt_gleich_alle_titel, eigene_playlist_sortieren_auch_bei_spotify, lieder_mit_dem_finger_sortieren, nur_eigene_playlists_sonst_ein_hinweis · Bild: titelliste, sortieren-titelliste |
| „Läuft gerade“ mit Stopp | ✅ | | Selbsttest: kachel_oeffnen, stopp · Bild: start-laeuft |
| Einstellungen (lange auf WLAN drücken): Netzwerk, Bluetooth, Neustart/Ausschalten, Eltern-WebApp | ✅ | Kacheln pixelgleich zum Handbuch-Bild | Selbsttest: einstellungen · Test: kacheln_der_einstellungen, knoepfe_am_display · Bild: einstellungen, ausschalten |
| WLAN: WLANs in der Nähe, verbinden mit Passwort (Bildschirmtastatur), gespeicherte löschen, Adresse der Box | ✅ | über NetworkManager (`nmcli`); feste IP/zwei Adapter/LAN entfallen (die neue Box hat nur WLAN) | Test: wlan_hinzufuegen_und_passwort_aendern, wlan_vergessen_und_eingebautes_aus, scan_list, connections_and_device, checks_names_and_passwords, connect_errors, b19_nachfrage_trifft_das_gemeinte_netz, b24_verbinden_liegt_ueber_der_tastatur · Bild: wlan, wlan-passwort, wlan-loeschen |
| WLAN per WPS-Taste am Router | ✅ | neu: Knopf „WPS“ auf der WLAN-Seite und im Einrichtungsassistenten, 2 Minuten warten; nur Push-Button (keine PIN); geht nicht mit reinem WPA3; auf der Box noch zu prüfen | Test: wps_verbinden_und_abbrechen, reads_credentials, never_prints_the_key · Bild: einrichtung-wps · von Hand: Router mit WPS-Taste |
| Bluetooth: an/aus, gekoppelte Geräte, suchen, koppeln, entfernen | ✅ | über BlueZ (`bluetoothctl`) | Test: bluetooth_koppeln_und_umschalten, fields, b22_gekoppelt_aber_nicht_verbunden, b23_fehler_bei_bluetooth_und_wlan_kommen_ans_display · Bild: bluetooth, bluetooth-suche · von Hand: echter Kopfhörer |
| „Hören mit“: Lautsprecher oder Kopfhörer | ✅ | Ein Tipp auf Zeichen oder Prozent im Player öffnet immer das Fenster mit einer Kachel je Gerät, Zustand und Akkustand (der Fork wechselt bei einem Kopfhörer sofort), abschaltbar; mit Kopfhörer gilt der Hörschutz (Maximum, auf Wunsch ein eigenes) alle 3 s | Test: u08_hoeren_mit_auswahl, u08_hoeren_mit_oeffnen_trennt_nicht, bluetooth_koppeln_und_umschalten, devices_from_output, headphones_connect_by_themselves · Bild: hoeren-mit-kopfhoerer, hoeren-mit-fenster · von Hand: Ton im Kopfhörer |
| Eltern-WebApp: Adresse und QR-Code am Display | ✅ | QR-Code öffnet die Eltern-App mit Einmal-Anmeldung (besser als Abtippen); für Handys ohne QR-Scanner Adresse und 6-stelliger Code (gilt einmal, 3 Minuten, Bremse wie beim Passwort) | Selbsttest: eltern_code · Test: kacheln_der_einstellungen, magic_link_once, code_once_and_braked · Bild: eltern-qr |
| Popups nur bei echtem Problem (R1), ein Zurück (R4) | ✅ | | Selbsttest: toben · Test: sortieren_beenden_und_hinweis_zu, b11_zurueck_waehrend_eine_aktion_laeuft, b28_leerer_podcast_ist_kein_wlan_problem · Bild: hinweis |
| Name der Box: einmal vergeben, überall genutzt (Spotify, Display bei Update/Neustart/Ausschalten, Eltern-App, Home Assistant) | ✅ | wie im Fork; änderbar unter Einstellungen › Name & Speicher; steht auch in den Startbildern | Test: name_der_box_aendern, names, long_and_odd_names_fit · Bild: einrichtung-name |
| Start- und Wartungsbilder | ✅ | 24 eigene Szenen im Stil der MuPiBox (gezeichnet von `tools/startbilder.py`), ab Werk jedes Mal eine andere; dazu Update, Neustart und Ausschalten; eigenes Foto möglich. Das Bild fürs nächste Hochfahren malt die Box vorher; auf der Box noch zu prüfen | Test: every_scene_reads_in_every_version, random_until_all_were_shown · Browser: Startbilder: eigenes Foto · von Hand: Bild beim Hochfahren |
| „Startet mit“: Reiter nach dem Einschalten | ✅ | wie im Fork | Test: starts_with_the_chosen_category · Browser: Startet mit: gespeichert |
| Spotify hängt: die Box startet es neu und spielt an derselben Stelle weiter | ✅ | höchstens alle 5 Minuten; auf der Box noch zu prüfen | Test: schweigt_soloist_startet_er_neu_und_spielt_weiter, ohne_antwort_erst_wiederholen_dann_neu_starten |
| WLAN-Wächter, Betriebssystem aktualisieren | ✅ | wie im Fork; auf der Box noch zu prüfen | Test: waechter_wartet_immer_laenger, reads_the_service_state · Browser: Betriebssystem: fertig, neu starten angeboten |
| Einrichtungsassistent einer neuen Box: Willkommen, WLAN, Name, Update, Handy (QR-Code), Fertig | ✅ | neu (gibt es im Fork nicht): keine Installationsdatei, kein SSH; Stand bleibt über Neustarts erhalten | Test: einrichtung_schritt_fuer_schritt, steps_for_display_and_web, new_or_used · Bild: einrichtung-willkommen, einrichtung-handy, einrichtung-fertig |
| Sortieren durch langes Drücken (R18) | ✅ | wie im Fork ein Schalter, ab Werk aus; Ziehen mit dem Finger oder Pfeile links/rechts | Test: sortieren_beenden_und_hinweis_zu, child_sorts_the_start_page, sort_by_dragging · Bild: sortieren |
| Spielzeit: Sperrbildschirm, Restzeit-Chip | ✅ | wie im Fork (km-Theme): schlafendes Maskottchen, Sanduhr bzw. „Zzz“, Uhrzeit links oben (mit „Uhrzeit nicht abgeglichen“), WLAN-Zeichen hält zu den Einstellungen; Restzeit oben rechts ab 10 min farbig | Test: counts_only_while_playing_and_blocks_radio_at_once, zero_minutes_locks_the_day · Selbsttest: ruhe_sofort · Bild: spielzeit-rest |
| Suche am Display (Spotify, Podcasts, ARD, Radio, Wünsche, Playlists) | ✅ | wie im Fork: ab Werk aus, die Eltern schalten jeden Teil einzeln ein; Wünsche aus Spotify erst nach Freigabe, „Vorrat“ sofort; eigene Playlists und einzelne Songs; ein Schild am Cover sagt, ob es Song, Album, Playlist oder Podcast ist (Single mit einem Titel: Song) | Selbsttest: suche_tippen, kuenstler_alben · Test: single_bleibt_ein_song, freigegebener_kuenstler_mit_singles, child_wishes_an_album_and_steps_back, podcasts_without_approval, new_playlist_and_a_song · Bild: suche, suche-treffer |
| Themes | ✅ | 19 Themes: Sonnenhof (ab Werk), die 17 Farb-Themes der MuPiBox im km-Aufbau (Blau, Schokolade, Kino, Signalgelb, Dunkel, Dunkelrot, Tiefblau, Grün, Hell, Mint, Orange, Rosa, Lila, Rot, Vintage, Holz, Weihnachten; ohne Hintergrundbild, mit Leiste oben und Fläche hinter den Player-Knöpfen wie im Fork) und die Weltkugel mit eigenem Hintergrundbild (das Foto im Fork darf nicht weitergegeben werden). Bild-Themes mit Figuren (Dinoland, Weltraum …) und Themes mit geschützten Figuren (Spider-Man, Pikachu …) bewusst nicht | Test: table_is_sound · Bild: design-dark-titelliste |
| Display aus, Ausschalten ohne Wiedergabe, Schlaftimer | ✅ | Schlaftimer wie im Fork aus Eltern-App/HA | Test: display_brightness_and_evening, b01_taster_bei_dunklem_display_schaltet_aus · Selbsttest: schlaftimer |
| Ansicht: Bühne oder drei gleich große Cover, Scrollleiste, Kopfband, Fläche im Player | ✅ | Band und Fläche nur bei Farb-Themes; „Vollbild per Wischgeste“ und „Namen anzeigen“ gehören im Fork zum Theme „coverflow“, das es hier nicht gibt | Browser: Ansicht: Bühne aus, breite Leiste · Bild: start-drei-cover, start-ohne-leiste |
| Einfache Ansicht für Kinder von 3 bis 7 (Startseite, Listen, Weiterhören, Player, Hinweis, Restzeit) | ✅ | neu (nicht im Fork): ein Schalter, ab Werk aus; aus ändert sich am Display nichts. Vorlesen nur auf Tipp, außer die Eltern haben „Namen vorlesen“ an | Test: einfach_knoepfe_gross_genug, einfach_vorlesen, einfach_langes_druecken, einfach_lautstaerke_balken, einfach_figur_im_sperrbild, sperrbild_vorlesen_nur_beim_tageslimit, einfache_ansicht_beim_hoeren_umschalten, zeichnungen_fest_je_eintrag, folgen_ohne_bild_haben_eigene_zeichnungen, einfache_ansicht_in_allen_farben_erkennbar · Browser: Einfache Ansicht: Wünsche lassen sich weiter freigeben · von Hand: ein Kind vor der echten Box |
| Eigene Texte (Limit erreicht, Ruhezeit, QR-Code für Eltern) | ✅ | | Browser: Texte: gespeichert, Ansicht unverändert |
| Podcasts: an der letzten Stelle weiter, neue Folgen markieren, Hörstand | ✅ | Fristen wie im Fork | Selbsttest: podcast_spielt, ard_spielt · Test: b33_fast_fertige_folge_beginnt_von_vorn, episodes_marks_and_choice |
| Ansagen: Restzeit, Ruhezeit, Ende des Schlaftimers; Musik dabei leiser, angehalten oder unverändert | ✅ | Stimme von Google; jede Ansage wird einmal geholt und bleibt auf der Box | Test: music_waits_for_announcements, spoken_once_needs_no_internet_again · Selbsttest: durchsage |
| Akku-Anzeige | ➖ | neue Box hat keinen Akku | – |

## Eltern-App (Aussehen wie die MuPiBox-App)

| Seite (Fork) | ZePoBox | Bemerkung | Geprüft durch |
|---|---|---|---|
| Einstellungen › Farben (Theme wählen) | ✅ | Kacheln mit Vorschau; ein Tipp stellt das Display sofort um | Seite: aussehen · Test: table_is_sound |
| Anmeldung mit Passwort | ✅ | einfacher: QR-Code vom Display meldet an (kein Standard-Passwort); Passwort freiwillig für den PC | Browser: ohne Anmeldung: Anmeldeseite · Test: password_and_brake, login_then_change_with_csrf_only |
| Start (Läuft gerade, Sofort-Aktionen) | ✅ | Pause, Stopp, Titel, Lautstärke, Schlaftimer, Status-Kacheln | Browser: Startseite mit Sofort-Aktionen · Selbsttest: pause_weiter, stopp, lautstaerke |
| Hören › Hör-Verlauf | ✅ | wie im Fork: Heute, letzte 7 Tage, meistgehört, Top-Titel; zählt nur echte Wiedergabe, 30 Tage, bleibt auf der Box | Seite: verlauf · Test: counts_and_reports, keeps_thirty_days |
| Bibliothek: Inhalte verwalten (Liste, ändern, löschen, abspielen) | ✅ | wie im Fork: eine Zeile je Künstler, Suche, Filter nach Kategorie und Quelle, Abo-Bereich direkt beim Künstler, „Alle entfernen“ | Browser: Bibliothek: Eintrag umbenannt und gespeichert · Selbsttest: bibliothek_aendern, bibliothek_konflikt |
| Bibliothek: Link einfügen (Spotify-Album/-Playlist, Podcast-Feed, ARD-Sendung, Radio) | ✅ | erkennt die Art am Link, holt Name und Cover | Seite: link · Test: links, probe_before_adding |
| Bibliothek: Podcasts suchen, ARD-Sendungen suchen, Radiosender suchen | ✅ | eigene Seiten unter „Hinzufügen“, mit Vorschlägen für Kinder; Podcasts und ARD in einer Suche; Quellen wie im Fork: Apple-Verzeichnis (DE), ARD-Audiothek-Suche, radio-browser.info nur mit geprüften Sendern, die die Box spielt | Selbsttest: suche_podcast, suche_ard, suche_radio · Test: vorschlaege_fuer_kinder, podcasts_from_apple, shows_from_ard, stations_from_radio_browser |
| Bibliothek: Auf Spotify suchen | ✅ | wie im Fork: Alle, Künstler, Alben, Titel, Playlists; ein Künstler öffnet seine Alben (je 10, filtern, sortieren) oder wird ganz abonniert; „Meine Playlists“; Playlist als eigene Kachel oder in einem Ordner; zeigt, was schon da ist; Spotify-Podcasts wie im Fork nur über den Link; eigene „App“ bei Spotify mit Schritt-für-Schritt-Einrichtung und Kopier-Knöpfen | Browser: Spotify-Suche: Künstler, Alben, Titel und Playlists getrennt · Selbsttest: suche_spotify · Test: lists_from_search |
| Bibliothek: Ordner anlegen, füllen, umbenennen, auflösen | ✅ | ein Ordner ist der gemeinsame Künstler seiner Einträge; einen leeren gibt es nicht. Was der Spotify-Abgleich verwaltet, bleibt bei seinem Künstler | Browser: Ordner: angelegt, zwei Einträge liegen darin |
| Bibliothek: Eintrag bearbeiten | ✅ | Cover suchen (iTunes, Deezer, Spotify) oder eigenes vom Handy, Bild des Künstlers, Reihenfolge, Zufall (Spotify), welche Folgen bzw. Alben das Display zeigt; bei einem ganzen Künstler die Liste seiner Alben | Browser: Eintrag: eigenes Cover, Reihenfolge und Auswahl gespeichert · Test: order_and_choice_of_the_parents |
| Wünsche des Kindes, Freigaben | ✅ | freigeben, ablehnen, widerrufen | Browser: Wunsch freigegeben: steht auf der Startseite, Freigabe widerrufen: wieder von der Startseite · Selbsttest: kuenstler_alben · Test: wishes_need_approval |
| Spotify: Konto verbinden, Smart-Sync | ✅ | wie im Fork: Playlists, die mit dem Namen der Box beginnen (oder mit eigenen Wörtern), landen als Kacheln auf der Box, je Album bzw. Podcast; Rubrik aus dem Namen der Playlist oder `[zepobox:category=…]`; Abstand 6 h–7 Tage (ab Werk 24 h, gilt über das Ausschalten hinweg), „Jetzt abgleichen“; von den Eltern gelöschte Einträge kommen nicht wieder (zurückholbar). Rücksprung von Spotify wie im Fork direkt zur Box über https; ohne installiertes Zertifikat warnt der Browser dabei einmal | Test: woerter_am_anfang_sind_der_name_der_box, nach_dem_einschalten_nicht_gleich_neu, umbenennen_nimmt_nichts_weg, spotify_konto_sync_and_abos, playlist_items_become_albums_and_shows, apply_adds_removes_and_remembers_deletions · von Hand: Anmeldung beim echten Spotify |
| Spotify: Künstler-Abos („Abos & Alben“) | ✅ | wie im Fork: alle Alben eines Künstlers, wahlweise mit Singles und EPs, Folge von–bis, einzelne Alben ausschließen, neue kommen von selbst (nachgesehen höchstens alle 6 Stunden je Künstler); geht ohne verbundenes Konto | Browser: Abo für Musik: die Single ist dabei, Abo: nur Folge 1 bis 5 (Folge 2 ist von Hand) · Test: abo_mit_singles, artist_range_oldest_first, zweiter_abgleich_fragt_fast_nichts |
| Spotify einrichten (Assistent, Bauplan 3.1a) | ✅ | Schlüssel einfügen, Soloist startet neu, Seite wird grün, sobald gekoppelt | Browser: Spotify: Einrichtung sichtbar · Test: keys_look_right, not_logged_in_reports_not_paired · von Hand: Kopplung mit echtem Schlüssel |
| Einrichtung fortsetzen (nach dem QR-Code einer neuen Box) | ✅ | neu: Liste Spotify, Inhalte, Passwort; „Einrichtung abschließen“ schaltet das Display auf die Startseite | Browser: neue Box: Einrichtung nach dem Anmelden · Test: steps_for_display_and_web |
| Bibliothek › Ideen: Inhalte auf die Box bringen | ✅ | neu: Anleitung je Quelle (Spotify, ARD Audiothek, Podcast, Radio) mit Sprung zur passenden Suche; Kacheln einer MuPiBox übernehmen (`data.json` hochladen) | Seite: inhalte · Test: kacheln_einer_mupibox_uebernehmen, converts_invented_mupibox_entries |
| Spielzeit: Schlaftimer, Sofort-Aktionen | ✅ | | Selbsttest: schlaftimer · Test: b02_schlaftimer_wartet_auf_update |
| Spielzeit: Tageslimits, Ruhezeiten | ✅ | wie im Fork: Minuten je Wochentag (0 = gesperrt), Tageswechsel-Stunde, Nachlauf (sofort / Titel / Album, höchstens 5 min–3 h; Podcasts dürfen die Folge beenden, Radio stoppt sofort), Ausblenden über 20 s; Zeitfenster mit Bezeichnung, auch über Mitternacht; ein Wert für mehrere Tage auf einmal; für eine gewählte Dauer „länger hören“, „ohne Sperre“ oder „Pause“; Zähler übersteht einen Neustart | Browser: Tageslimit eingeschaltet · Browser: U-11 Spielzeit: erst die Dauer, dann sagt jeder Knopf, was er tut · Browser: F-01 Tageslimit für mehrere Tage: die anderen Tage bleiben · Test: windows_over_midnight, a_song_may_finish_but_not_forever, rules_are_checked, playtime_rules_and_actions |
| Einstellungen › Lautstärke (Start, Höchst) | ✅ | Hörschutz, eigenes Maximum für Kopfhörer; neu verbundene Kopfhörer und Lautsprecher starten mit der Lautstärke beim Einschalten; beim Start fester Wert oder wie zuletzt; Lautstärke angleichen für Podcasts und Radio | Browser: Lautstärke wie zuletzt, Bluetooth nicht von selbst (ab Werk an) · Browser: Lautstärke: sagt, womit Kopfhörer starten · Selbsttest: lautstaerke · Test: parent_settings_are_clamped, kopfhoerer_startet_mit_der_lautstaerke_beim_einschalten |
| Einstellungen › Von selbst ausschalten | ✅ | von selbst aus, Display aus, Haltezeit des Tasters, Lampe im Taster (GPIO, zwei Helligkeiten); die Lampe auf der Box noch zu prüfen | Browser: Lampe im Schalter: gespeichert · Test: b01_gegenprobe_taster_bei_hellem_display, dims_softly · von Hand: Lampe und Taster |
| Einstellungen › Helligkeit & Bedienung | ✅ | Helligkeit (ab Werk 100 %), „Abends dunkler“ (von–bis, eigene Helligkeit), Rubriken am Display ausblenden, Anzahl „Weiterhören“, Haltezeiten unter „Mehr“, Podcasts, hängenden Titel neu laden; Drehung und Auflösung entfallen (ein Display-Modell) | Browser: Display: Helligkeit 50 % gespeichert, Podcasts: Hörstand aus, Stelle unbegrenzt · Selbsttest: einstellungen_speichern |
| Start: Sofort-Aktionen (+15 min, Ruhe sofort, Durchsage) | ✅ | wie im Fork, „Ruhe sofort“ für 30 Minuten, 1 Stunde oder bis 7 Uhr früh; Durchsage spricht die Box laut, mit Vorlagen | Test: ruhe_bis_sieben_uhr_frueh · Browser: Start: +15 min, Start: Durchsage · Selbsttest: ruhe_sofort, durchsage |
| Einstellungen › Kopfhörer & Bluetooth, WLAN | ✅ | dieselben Funktionen wie am Display; Bluetooth verbindet auf Wunsch von selbst; WLAN: verstecktes Netz, Passwort ändern, neu starten | Browser: WLAN: mit verstecktem Netz verbunden, WLAN neu starten · Test: conflicts_hidden_wifi_and_restart · Seite: bluetooth |
| Handbuch | ✅ | eigenes, `web/handbuch.js`; mit Suche, auch ohne Anmeldung | Browser: Handbuch ohne Anmeldung, Handbuch: Suche führt zum Kapitel |
| Einstellungen › Ansagen | ✅ | Probe, Ansagen mit eigenem Text, Durchsagen, vorgelesene Namen | Browser: Sprachausgabe: Probe, Sprachausgabe: Restzeit und Vorlage gespeichert · Test: long_texts_are_cut_between_words |
| Einstellungen › Suche | ✅ | findet die Seite zu einem Stichwort | Browser: Einstellungen: Suche führt zur Seite |
| Einstellungen › Home Assistant (Kopplung) | ✅ | wie im Fork: Schalter, Schlüssel kopieren, „Koppeln erlauben (60 s)“, Gekoppelt-Liste mit „Entfernen“ | Browser: Home Assistant: eingeschaltet, Schlüssel zum Koppeln da, Home Assistant: wieder aus · Test: koppeln_mit_home_assistant_abbrechen, pairing_needs_the_window_and_the_code |
| Einstellungen › Anmeldung & Passwort | ✅ | angemeldete Geräte einzeln oder alle abmelden; „Anmeldung verlangen“ abschaltbar (nach Bestätigung) | Browser: Anmeldung: Geräteliste, Anmeldung ausschalten: erst nach „Verstanden“ · Test: devices_and_open_door, passwort_aendern_und_wegnehmen |
| Einstellungen › Backup & Zurücksetzen (herunterladen, einspielen, zurücksetzen) | ✅ | Medienliste, eigene Cover, Einstellungen, Weiterhören, Spielzeit, Smart-Sync und Künstler-Abos (ohne Passwort, Schlüssel und Spotify-Zugang) | Selbsttest: backup · Test: halbes_backup_laedt_trotzdem_neu, covers_in_backup, speech_covers_devices_and_reset |
| Umzug von der MuPiBox und zurück | ✅ | neu: das Backup der einen Box lässt sich in der anderen einspielen (`src/mupibox.rs`); Unbekanntes bleibt für den Rückweg erhalten. Mit erfundenen Daten geprüft, mit einer echten MuPiBox noch nicht | Browser: Backup der MuPiBox: Einträge wieder da · Test: there_and_back_again, takes_over_a_mupibox · von Hand: mit einer echten MuPiBox |
| Folge vor dem Hinzufügen anhören | ✅ | Podcasts und ARD, spielt am Handy; Verlauf und Spielzeit der Box merken davon nichts | Browser: Reinhören: die Folge spielt am Handy |
| Einstellungen › Updates | ✅ | drei Kanäle (Stabil, Entwicklung, Fester Entwicklungsstand) unter „Andere Versionen“, abschaltbar beim Bau der SD-Karte ([Updates](updates.md)); neben jeder Version ihr Datum; eigener Dienst `zepobox-update` (root); die Box darf nur ihn starten; läuft die neue Version nicht, kommt die vorige von selbst zurück | Browser: Updates: gewählter Kanal geht an die Box, Box aktualisiert: die offene Seite lädt sich einmal neu · Test: neueste_je_kanal, update_channels · Datei: tests/kanal.sh |
| Adresse der Box im Heimnetz ändern (unabhängig vom Namen) | ✅ | Einstellungen › Name & Speicher; prüft, ob es die Adresse im Netz schon gibt; danach startet das Programm neu, das Zertifikat gilt für die neue Adresse | Test: adresse_der_box_aendern, adressen_sind_streng · Datei: tests/adresse.sh · von Hand: Umstellen auf der echten Box |
| Einstellungen › Neu starten, Über die Box, Rechtliches | ✅ | Über die Box zeigt auch den Speicherplatz der SD-Karte | Browser: Über die Box: Speicherplatz · Seite: neustart, rechtliches |
| Einstellungen › Protokolle | ✅ | je Dienst, Suche, Mitlaufen, Herunterladen, ausführlich; „Ton“ zeigt die Meldungen von PipeWire und den Zustand des Ausgangs; Geräte- und IP-Adressen sind geschwärzt | Browser: Protokolle: Ton mit Zustand des Ausgangs · Test: log_lines, protokoll_ohne_adressen |
| Einstellungen › Problem melden (Diagnose) | ✅ | neu (nicht im Fork): Ampel je Bereich, Befunde der letzten 7 Tage mit Tipp, Diagnose-Datei herunterladen; anonyme, verschlüsselte Fehlerberichte (Vorgabe an, bei der Einrichtung einmal gefragt, abschaltbar); „Problem jetzt melden“ sendet einmal sofort, auch wenn das automatische Senden aus ist. Konzept: `docs/diagnose-konzept.md` | Browser: Diagnose-Datei: Fehler der Seite mit Datei und Zeile, Diagnose-Datei: kein Text aus der Meldung · Test: namen_und_adressen_verschwinden, lockvoegel_kommen_nie_in_die_datei, befunde_werden_zusammengefasst · Test: leistung_hoechst_und_tiefstwerte, leistung_im_bericht |
| Einstellungen › Farben, Ansicht, Displaytexte | ✅ | | Browser: Ansicht: Bühne aus, breite Leiste, Texte: Vorschau · Selbsttest: einstellungen_speichern |
| Einstellungen › Startbild | ✅ | 24 Szenen oder eigenes Foto, zufällig oder fest, mit Vorschau; auf der Box noch zu prüfen | Browser: Startbilder: viele zur Auswahl, Startbilder: gespeichert |
| Einstellungen › Sichere Verbindung (HTTPS) | ✅ | wie im Fork: Zertifikat der Box (gilt nur im Heimnetz) mit Anleitung je Gerät, eigenes Zertifikat hochladen, „http auf https umleiten“, Adresse für Links | Browser: HTTPS: die Seite antwortet verschlüsselt, HTTPS: unbrauchbares Zertifikat abgewiesen · Test: own_certificate_is_checked_and_used |
| Soundkarte, Drehregler, MuPiHAT, Lüfter, LAN, Freigaben, Chromium, Experten, Sprache | ➖ | gibt es auf der neuen Box nicht oder nicht nötig | – |
| Telegram, MQTT, WLED, TIDAL, NAS, Upload eigener Dateien | ➖ | entschieden 20.12.2026 | – |

## Home Assistant (`/api/ha/v1`, Integration „MuPiBox“ über HACS)

Dieselbe Schnittstelle wie im Fork (Vertrag 1.1.1), damit die Integration unverändert passt: HTTPS auf Port 8443,
Bekanntgabe im Heimnetz als `_mupibox._tcp`, Kopplung mit Schlüssel und Code am Display.

| Funktion (Fork) | ZePoBox | Bemerkung | Geprüft durch |
|---|---|---|---|
| Kopplung: Schlüssel (SPKI-Fingerabdruck), CA der Box, Code am Display, Rechte wählen | ✅ | Display-Fenster wie im Fork, auf Deutsch; Token nur als Hash gespeichert | Test: pairing_over_real_tls, pairing_needs_the_window_and_the_code, five_wrong_codes_end_the_pairing, extra_rights_only_after_allow_all · Bild: ha-warten |
| Zustand: Wiedergabe, Lautstärke, Gerät (WLAN, Adresse, Laufzeit), CPU/Temperatur/RAM/Speicher | ✅ | Cover auch von Podcasts, Radio und eigenen Bildern (`/media/cover/current`) | Test: answers_for_the_integration |
| Steuern: Play, Pause, Stopp, Titel vor/zurück, Lautstärke, stumm, Spulen | ✅ | Hörschutz gilt auch für Home Assistant; geht etwas nicht, sagt die Box warum | Test: read_and_control_only_what_was_granted |
| Medien durchsuchen und abspielen (Kategorien › Künstler › Alben) | ✅ | Podcasts und ARD: angefangene Folge, sonst die neueste | Test: media_ids_are_stable_and_opaque, answers_for_the_integration |
| Hören mit (Lautsprecher/Kopfhörer) | ✅ | | Test: switches_between_speaker_and_headphones · von Hand: Ton im Kopfhörer |
| Schlaftimer (0–720 min) | ✅ | | Test: read_and_control_only_what_was_granted |
| Nachricht am Display, Ansage | ✅ | nur mit Recht „Nachrichten“; Ansagen nacheinander | Test: notify_and_power_after_allow_all · Bild: ha-nachricht |
| Neu starten, Ausschalten | ✅ | nur mit Recht „Ausschalten“ | Test: notify_and_power_after_allow_all |
| Bild vom Display (Kamera) | ✅ | nie, solange Code, Eltern-QR-Code oder WLAN-Passwort zu sehen sind | Test: answers_for_the_integration |
| Update verfügbar? | ✅ | installiert wird nur in der Eltern-App | Test: answers_for_the_integration |
| Was das Kind sucht, holt und sich wünscht | ✅ | | Test: events_of_the_display_search |
| Favoriten, Spielzeit/Profile, Wartung | ➖ | bietet auch der Fork nicht an | – |

Geprüft am PC: Kopplung über echtes TLS (Rust-Test und Python mit strenger Zertifikatsprüfung wie in Home Assistant),
alle Antworten mit den Prüffunktionen der Integration (`classic_contract`, `media_contract`, `pairing_contract`,
`sleep_timer_contract`). Mit einem echten Home Assistant noch nicht: siehe [sd-karte.md](sd-karte.md).

## Sicherheit (besser als im Fork, wo es einfach geht)

| Punkt | ZePoBox |
|---|---|
| Passwort | gespeichert nur als salziger Hash (Argon2), nie im Klartext, nie im Protokoll |
| Sitzung | zufälliges Token im Cookie `HttpOnly; SameSite=Strict`, läuft ab; jede Änderung braucht zusätzlich ein CSRF-Token |
| Anmelden raten | nach 5 Fehlversuchen Wartezeit, die wächst |
| Eingaben | Größenbegrenzung für Anfragen, Links nur `https`/`http`/`spotify:`, keine Pfade aus Eingaben |
| Systembefehle | nur feste Programme mit getrennten Argumenten (kein Shell-Aufruf), WLAN-Namen und Passwörter als einzelne Argumente |
| Rechte | Programm läuft als eigener Benutzer ohne root; Ausschalten, Neustart, WLAN und das Update über polkit-Regeln nur für genau diese Aktionen; WPS: D-Bus-Regel nur für den WPS-Teil von `wpa_supplicant` |
| Backup für eine MuPiBox | enthält wie dort die Zugangsdaten von Spotify (die Seite sagt es); nur für Angemeldete. Beim Einspielen werden nur bekannte Dateinamen gelesen, mit Grenzen für Anzahl und Größe auch nach dem Auspacken; geschrieben wird nie an einen Ort, den die Datei nennt |
| Gespeicherte Folgen | nur von http(s)-Adressen, mit Grenzen für Größe und freien Platz |
| Soloist-Schlüssel | Datei nur für den Box-Benutzer lesbar (0600), in der App nie wieder angezeigt |
| Erreichbarkeit | Eltern-App antwortet nur Geräten aus dem Heimnetz (private Adressen) und nur unter der Adresse der Box (gegen DNS-Rebinding) |
| Browser | strenge Content-Security-Policy (nur eigene Skripte, keine fremden Rahmen), `nosniff`, kein Referrer |
| Dienst | `NoNewPrivileges`, System nur lesbar (`ProtectSystem=strict`), schreiben nur in die eigenen Ordner; Port 80 ohne root |
| Home Assistant | aus, bis die Eltern es einschalten; nur Heimnetz, nur HTTPS (TLS 1.2/1.3, eigene CA der Box); Koppeln nur 60 s nach „Koppeln erlauben“ und mit dem Code vom Display, nach 5 falschen Codes Schluss; Rechte „Nachrichten“ und „Ausschalten“ nur nach „Alles erlauben“ am Display; Token zufällig, gespeichert nur als SHA-256 (0600); unbekannte Rechte werden nicht vergeben |
| Ansagen | der Text geht nur an Google (https), nie ins Protokoll; die fertige Ansage liegt unter einer Prüfsumme als Name im Zwischenspeicher (höchstens 40 MB) |
| Eltern-App über https | eigene CA der Box, die nur für Heimnetz-Adressen und `.local` gilt; der Schlüssel verlässt die Box nie; „http auf https umleiten“ auf Wunsch |
| Spielzeit | gesperrt nimmt die Box nichts Neues an – auch nicht über die Eltern-App oder Home Assistant (Antwort 409); Pause, Stopp und Lautstärke gehen immer; Regeln werden auf der Box geprüft (Uhrzeiten, Grenzen, Bezeichnung ohne Steuerzeichen, höchstens 80 Zeichen) |
| Spotify-Konto | dauerhafter Zugang nur für die Box lesbar (0600), nie angezeigt, nie im Backup; Verbinden nur mit einmaligem `state` (15 min) und Rücksprung nur zu Heimnetz-Adressen; neue Client ID trennt das Konto |
| Fremde Inhalte | Antworten fremder Server (Feeds, Cover, Suche) nur bis zu einer festen Größe; Bilder mit riesigen Abmessungen werden nicht ausgepackt; Folgen nur mit http(s)-Adresse |
| Gleichzeitiges Speichern | Medienliste mit Stand: Speichern auf altem Stand wird abgewiesen (der Spotify-Abgleich überschreibt nichts) |
| Tests | siehe [testkonzept.md](testkonzept.md): `cargo test` (u. a. die ganze Eltern-App von außen), Browser-Test jeder Seite bei jedem Build, RustSec-Prüfung der Bibliotheken |
| Selbsttest (Poweruser-Modus) | nur mit einer Freigabe, die der Entwickler unterschreibt, nur für eine Box und höchstens 30 Tage; das normale Paket enthält das Testprogramm nicht ([poweruser-konzept.md](poweruser-konzept.md)) |
| Bekannt | WLAN-Passwort und Soloist-Schlüssel stehen beim Start von `nmcli`/Soloist kurz in der Prozessliste (nur für Benutzer der Box sichtbar) |

## Noch offen

Alles, was noch fehlt, steht in [fehlt-gegenueber-mupibox.md](fehlt-gegenueber-mupibox.md).

Nicht nötig: „Kontingente trennen“ (Spotify). Die Wiedergabe läuft über Soloist und bleibt bei einer Sperre der Suche
ohnehin unberührt.
