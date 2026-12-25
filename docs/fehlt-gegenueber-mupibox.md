# Was die MuPiBox (Fork) kann und die ZePoBox noch nicht

Stand: 23.12.2026, verglichen mit dem Fork vom 20.12.2026 (Seiten und Schalter der Eltern-App, Player am Display, Handbuch).
Diese Liste wird bei **jedem Update** mitgepflegt: Was dazukommt, wandert nach unten in „Erledigt“.
Was die ZePoBox schon kann, steht in der [Funktionsliste](funktionsliste.md).

## 1. Fehlt noch

| Funktion im Fork | Was in der ZePoBox stattdessen gilt | Aufwand |
|---|---|---|
| **Eigenes Theme** mit eigenem Hintergrundbild (abdunkeln, Schrift hell/dunkel, Akzentfarbe, Schriftart, Schriftgröße) | 19 feste Themes | mittel |
| **67 Themes**, darunter die Kinderwelten (Weltraum, Unterwasser, Feuerwehr, Pferdehof …) | 19 Themes: Sonnenhof, Weltkugel und die Farb-Themes. Bilder des Forks nur, soweit sie weitergegeben werden dürfen | groß |
| Theme **coverflow** (schräge Cover, Vollbild per Wischgeste, Namen ein/aus) | Bühne oder drei gleich große Cover | mittel |
| **Backup vor jedem Update** von selbst (die drei neuesten bleiben) | das vorige Programm kommt von selbst zurück, wenn das neue nicht läuft; Einstellungen sichert man von Hand | klein |
| **Neuigkeiten**: was eine Version bringt | nur Kennung und Datum der Version | klein |
| **Support-Infos** zum Kopieren (ohne Passwörter und Konten) | Diagnose-Datei und Protokolle zum Herunterladen | klein |
| **Stromsparen des USB-WLAN-Sticks** aus/an, Treiber wählen | Vorgabe des Systems | klein |

**Ton und Kopfhörer**

| Funktion im Fork | Was in der ZePoBox stattdessen gilt | Aufwand |
|---|---|---|
| **Ton beim Einschalten und beim Ausschalten** | kein Ton | klein |
| **Bluetooth-Chip ganz abschalten** | nur Bluetooth an/aus | klein |
| **Kopfhörerbuchse oder HDMI** als zusätzlicher Ausgang | Lautsprecher und Bluetooth | mittel |

**Eltern-App**

| Funktion im Fork | Was in der ZePoBox stattdessen gilt | Aufwand |
|---|---|---|
| **Spotify-Hörbuch über den Link** hinzufügen | Album, Playlist, Künstler, Podcast, Folge und Titel | klein |
| **Abends dunkler**: sanft über 15, 30 oder 60 Minuten, auch während der Ruhezeiten | schaltet zur eingestellten Uhrzeit um | klein |
| **Über die Box**: Laufzeit, Dauer des Starts, Auslastung und ein Verlauf der Werte über 24 Stunden | Name, Version, Adresse, Speicherplatz; dazu die Ampel unter „Zustand“ | mittel |

## 2. Entfällt (entschieden am 20.12.2026)

Diese Teile sind bewusst nicht dabei. Soll doch etwas davon hinein, genügt ein Wort.

| Bereich | Funktionen im Fork |
|---|---|
| Eigene Dateien | Upload vom Gerät, lokale Medien, NAS, Cover im Albumordner ablegen, Voll-Backup mit Medien |
| Weitere Dienste | TIDAL |
| Meldungen und Smart Home | Telegram-Bot mit Wochenrückblick, MQTT, WLED (Home Assistant geht) |
| Hardware | Akku-Anzeige und Akku-Profile, Lüfter, Drehregler, Taster an GPIO 10, Auswahl der Soundkarte, LAN, feste IP-Adresse, eingebautes WLAN von Hand |
| Display | Drehung, Auflösung, HDMI (es gibt ein Display-Modell) |
| Fernzugriff | Windows-Freigabe (Samba), FTP, VNC |
| System | Browser-Optionen (Chromium), Turbo, CPU-Regelung, Swap, SD-Karte übertakten, JSON-Editor, DietPi-Dashboard, altes Admin-Interface |
| Sprachen | alles außer Deutsch (Eltern-App, Display, Stimme) |

## 3. Anders gelöst

| Thema | Fork | ZePoBox |
|---|---|---|
| Stimme | Google oder Piper, mit Ausweich-Stimme | ausschließlich Google; jede Ansage wird einmal geholt und bleibt dann auf der Box |
| Zertifikat für https | eigenes der Box oder hochgeladenes | genauso (Let’s Encrypt erneuert auch der Fork nicht selbst) |
| Ganzer Künstler | Abo | Abo über die Suche; zusätzlich eine einzige Kachel mit allen Alben (über den Link des Künstlers) |
| Erste Anmeldung | Standard-Passwort | QR-Code oder 6-stelliger Code am Display |
| Einrichtung | Image, Datei auf der Karte | Assistent am Display, danach am Handy |

## 4. Kann nur die ZePoBox

Einrichtungsassistent am Display, WLAN per WPS-Taste, Diagnose mit anonymen Fehlerberichten („Zustand“),
Rückkehr zur vorigen Version nach einem missglückten Update, Selbsttest auf der Box des Entwicklers.

## Erledigt

| Datum | Neu in der ZePoBox | Geprüft durch |
|---|---|---|
| 25.12.2026 | **Fehler behoben: Neue Folgen blieben aus**, wenn die Box nie 6 Stunden am Stück an war. Sie merkt sich jetzt auf der Karte, wann sie bei jedem Künstler nachgesehen hat; nach dem Update sieht sie einmal bei allen nach | Test: kept_checked_and_asked_again |
| 25.12.2026 | **Karte voll oder defekt**: Passwort, „Anmeldung verlangen“ und Abmelden melden nur noch Erfolg, wenn es wirklich gespeichert ist; sonst sagt die Seite, was nun gilt, und das bleibt stehen (ein abgemeldetes Gerät ist sofort draußen) | Browser: Passwort nicht gespeichert: Meldung bleibt stehen · Test: nicht_gespeichert_heisst_nicht_geaendert, anmeldung_nicht_gespeichert_wird_gemeldet |
| 25.12.2026 | **Backup ganz oder gar nicht**: Geht beim Einspielen etwas schief, ist die Box danach wieder wie vorher, und die Seite sagt es | Test: backup_ganz_oder_gar_nicht, backup_ohne_spielzeit_bleibt_ganz_weg, backup_from_and_for_a_mupibox |
| 25.12.2026 | **Beschädigte Dateien**: Lassen sich Spielzeit-Regeln, Einstellungen oder Hörstände nicht lesen, legt die Box die alte Datei zur Seite und sagt es auf „Start“ (vorher galt still keine Begrenzung) | Browser: Beschädigte Spielzeit-Regeln: Hinweis führt zur Spielzeit · Test: beschaedigte_dateien_kommen_zur_seite, gute_dateien_bleiben, schaden_steht_da_bis_er_gesehen_ist |
| 25.12.2026 | **Folgen speichern**: Ein Server, der zwei Minuten nichts schickt, hält die nächsten Folgen nicht mehr bis zu einer Stunde auf | Test: stiller_server_haelt_die_naechsten_nicht_auf |
| 25.12.2026 | **Fremde Podcasts** können die Box nicht mehr auf Geräte im Heimnetz schicken (Adressen und Umleitungen); eigene Podcasts im Heimnetz gehen weiter | Test: adressen_im_heimnetz, fremder_podcast_zeigt_nicht_ins_heimnetz, keine_umleitung_ins_heimnetz |
| 25.12.2026 | **Eltern-App mit Tastatur und Vorlesehilfe**: Fenster haben einen Namen, nach dem Schließen geht es an derselben Stelle weiter; Querformat und großer Zoom geprüft | Browser: Tastatur: Fenster mit Namen, danach zurück an dieselbe Stelle, Querformat und großer Zoom: nichts ragt heraus, der Hauptknopf ist erreichbar |
| 25.12.2026 | **Angefangenes Lesen geht weiter**: Geht die Box aus, während sie alle Alben eines Künstlers liest, oder bremst Spotify, macht sie danach dort weiter. Vorher begann sie jedes Mal bei der ersten Seite; das kostete bei großen Künstlern Dutzende Anfragen | Test: unterbrochenes_lesen_geht_weiter, zwei_leser_verlieren_kein_album, uhr_ging_vor_endet_trotzdem |
| 25.12.2026 | **Wofür die Box bei Spotify fragt**: Die Spotify-Seite zeigt die Anfragen der letzten 24 Stunden und was einer Pause vorausging (Art, Anlass, Anzahl, nie wonach). Es bleibt über das Ausschalten hinaus gemerkt und steht auch in der Diagnose | Test: pause_merkt_sich_was_vorausging, anlass_und_art_der_anfragen, geraet_und_stoerungen_im_bericht · Browser: Spotify bremst: wofür die Box gefragt hat |
| 25.12.2026 | **Weniger Spotify-Anfragen**: Wem das Konto gehört, fragt die Box einmal je Einschalten statt vor jeder Playlist-Liste; ob es die Playlists des Kindes noch gibt, einmal am Tag statt jede Stunde (eine bei Spotify gelöschte steht darum bis zu einen Tag länger da) | Test: konto_nummer_wird_gemerkt, playlists_des_kindes_einmal_am_tag_pruefen |
| 25.12.2026 | **Spotify-Suche Schritt für Schritt einrichten**: fünf Ansichten mit je einer Skizze, wo man tippt; der Schritt bleibt, wenn man zur Spotify-Seite wechselt; Fehler stehen am Feld und die Eingaben bleiben. Leere Felder schalten eine eingerichtete Suche nicht mehr aus | Browser: U-09 Spotify-Suche: ein Schritt je Ansicht, der Schritt übersteht das Neuladen, nie das Client Secret · von Hand: Wörter auf der echten Spotify-Seite |
| 25.12.2026 | **Spielzeit klarer**: erst die Dauer wählen, dann nennt jeder Knopf seine Wirkung („30 min länger hören“, „30 min ohne Sperre“, „30 min Pause“); Tageslimit für mehrere Tage auf einmal; „Ruhe sofort“ für 30 Minuten, 1 Stunde oder bis 7 Uhr früh | Test: ruhe_bis_sieben_uhr_frueh · Browser: U-11 Spielzeit: erst die Dauer, dann sagt jeder Knopf, was er tut · Browser: F-01 Tageslimit für mehrere Tage: die anderen Tage bleiben · Browser: F-02 „Ruhe sofort“ fragt nach der Dauer; „bis 7 Uhr“ nach der Uhr der Box |
| 25.12.2026 | **Eltern-App: Speichern überall gleich**: Schalter und Auswahl wirken sofort, Textfelder haben „Speichern“ und behalten Getipptes; „Alle anderen abmelden“ fragt vorher; Home Assistant erklärt den Namen „MuPiBox“ | Browser: U-17 Abgleich: Schalter wirkt sofort, Getipptes bleibt stehen und wird nicht heimlich gespeichert · Browser: U-17 Ansagen: Sätze gelten erst mit „Speichern“ und gehen beim Umschalten nicht verloren · Browser: U-16 „Alle anderen abmelden“ fragt vorher · Browser: U-24 Home Assistant: sagt, warum die Box dort „MuPiBox“ heißt |
| 25.12.2026 | **Display**: ß auf der Tastatur für Name und WLAN, größeres Listen-Zeichen im Player | Test: tastatur_hat_umlaute_und_eszett |
| 25.12.2026 | **Fehlerberichte von Boxen, die nachts aus sind**: Beim Einschalten ging der Bericht des letzten Tages oft verloren, jetzt wird er dann zum Senden vorgemerkt | Test: lockvoegel_kommen_nie_in_die_datei |
| 25.12.2026 | **Box länger ohne Internet**: Wartende Fehlerberichte bleiben 7 statt 3 Tage zum Senden liegen, der älteste geht zuerst | Test: eine_woche_ohne_internet_geht_nichts_verloren |
| 25.12.2026 | Diagnose: Hängt die Anzeige, steht dabei, wo (Meldung, Zeichnen, Ausgabe ans Display), ob die Box rechnete oder wartete und ob das ganze System stand. Titel der Eltern-App auf dem Handy werden in keinem Browser mehr abgeschnitten | Test: haenger_sagt_wo_und_warum, haenger_nach_stelle, stelle_der_oberflaeche |
| 25.12.2026 | **Einfache Ansicht** für Kinder, die noch nicht lesen (gibt es im Fork nicht): große Bilder und Knöpfe, Pfeile zum Blättern, Restzeit als Scheibe, Lautstärke als fünf Balken, Hinweise als Bild; Einträge ohne Cover bekommen eine eigene Zeichnung. Ein Schalter in der Eltern-App (Startseite & Player), ab Werk aus; alle anderen Einstellungen bleiben gespeichert, Suche und Sortieren ruhen, und die Eltern-App blendet solange aus, was nicht wirkt | Test: einfach_knoepfe_gross_genug, einfach_blaettern, einfach_dreimal_tippen_startet_einmal, einfach_an_und_aus_ist_wie_vorher, einfache_ansicht_laesst_einstellungen_stehen, einfache_ansicht_ohne_suche_und_sortieren · Browser: Einfache Ansicht: fragt immer nach |
| 24.12.2026 | **Eigene Playlists sortieren**: In der Titelliste ein Lied lange drücken und an seinen Platz ziehen; die Reihenfolge gilt auch bei Spotify, das laufende Lied spielt zu Ende. Bei Podcasts, Alben, fremden Playlists und bei „Zufall“ sagt die Box kindgerecht, warum es nicht geht. Ab Werk aus (Eltern-App › Suche & Wünsche); braucht einmal eine neue Anmeldung bei Spotify | Test: eigene_playlist_sortieren_auch_bei_spotify, nach_dem_sortieren_weiter_zurueck_und_antippen, ende_zaehlt_in_der_neuen_reihenfolge, sortieren_misslingt_und_geht_zurueck, nur_eigene_playlists_sonst_ein_hinweis, lieder_mit_dem_finger_sortieren, langes_druecken_auf_eine_folge, lied_verschieben_trifft_dieselbe_stelle_bei_spotify, laufender_titel_geht_beim_sortieren_mit, playlist_titel_und_umsortieren, sortieren_braucht_eigenes_recht · Bild: sortieren-titelliste |
| 24.12.2026 | **Playlists zeigen gleich die richtige Anzahl**: Beim Antippen einer Playlist standen zuerst nur 4 Titel da. Jetzt holt die Box wie bei Alben die ganze Liste, merkt sie sich und sieht nebenbei nach, ob sie noch stimmt. Ist sie nicht zu bekommen, steht keine Gesamtzahl da statt einer falschen | Test: playlist_zeigt_gleich_alle_titel, ohne_ganze_liste_keine_gesamtzahl, playlist_titel_und_umsortieren |
| 25.12.2026 | **Suche: Song oder Album auf einen Blick**: ein Schild auf jedem Cover. Eine Single mit einem Titel führt Spotify als Album; die Box zeigt sie als Song, nur einmal, und legt sie ohne Umweg in eine Playlist. Die MuPiBox nennt sie „Album“ | Test: single_bleibt_ein_song, freigegebenes_album_wird_gezaehlt · Bild: suche-treffer |
| 25.12.2026 | **Lesbar in allen Farben**: Sperrbild und Titelliste (laufender Titel und „Zu“ mit Rand, wo die Farbe dem Grund gleicht) | Test: sperrbild_in_allen_farben_lesbar, titelliste_hebt_sich_ab |
| 25.12.2026 | **Eltern-App aufgeräumt**: Hinweise mit Knopf zum Einrichten, „Mehr Einstellungen“ geht sichtbar auf, „Helligkeit & Bedienung“ kürzer, Schlaftimer in einer Reihe, einfachere Wörter | Browser: N-03, N-04 Wünsche und Suche: ein Hinweis mit Knopf, der dorthin führt · Browser: N-05 „Mehr Einstellungen“ geht sichtbar auf · Browser: N-06 Helligkeit & Bedienung: „Abends dunkler“ öffnet seine Felder, Haltezeiten unter „Mehr“ · Browser: N-07 Schlaftimer: fünf Knöpfe in einer Reihe, bei 320 px höchstens zwei · Browser: N-08 Wörter: Kopfhörer entfernen, Durchsage „Jetzt sagen“, Akku ohne Umbruch |
| 24.12.2026 | **Eltern-App** heißt jetzt überall so; Startseite sagt, wenn die Box nicht erreichbar ist, und zeigt unter „Für dich“, was auf die Eltern wartet; Einstellungen in Gruppen, jeder Weg im Handbuch stimmt | Test: e05_wege_zu_den_einstellungen_stimmen, u04_einheitliche_woerter · Browser: E-02 Wünsche: Der Name ist bei 320, 390 und 430 px ganz zu lesen |
| 24.12.2026 | **Einstellungen finden mit Alltagswörtern** („leiser“, „gute nacht“, „geht nicht“) | Browser: E-07 Suche in den Einstellungen: Alltagswörter führen zur passenden Seite |
| 24.12.2026 | **Spielzeit und Bibliothek neu geordnet**: das Häufigste zuerst, Seltenes unter „Mehr“ | Browser: E-08 Spielzeit: Reihenfolge, aus = ein Satz, Tage in Stunden, Seltenes unter „Mehr“ · Browser: E-09 Bibliothek: die Liste beginnt oben, „Verwalten“ steht darunter |
| 24.12.2026 | **Ein Name je Sache** (Rubrik, Eintrag, Ordner, Freigaben, Abos & Alben, Farben, Knopf an der Box); kurze Texte, Einzelheiten im Handbuch | Browser: E-10 Alte Namen stehen auf keiner Seite mehr · Browser: E-12 Suche & Wünsche: je Schalter höchstens zwei Zeilen; Einzelheiten im Handbuch |
| 24.12.2026 | **Hinzufügen und Bearbeiten** mit gleicher Reihenfolge, „Speichern“ bleibt am unteren Rand | Browser: E-13 Hinzufügen und Bearbeiten: gleiche Reihenfolge, Hauptknopf immer zu sehen |
| 24.12.2026 | **Updates**: oben die Antwort und ein Knopf, die Kanäle unter „Andere Versionen“; Fehlerberichte: „Ja“ und „Nein“ gleich gestaltet | Browser: E-14 Updates: oben die Antwort, Kanäle und Prüfsummen zugeklappt · Browser: E-15 Fehlerberichte: „Ja“ und „Nein“ gleich gestaltet |
| 24.12.2026 | Player-Zeichen, Anmeldung in drei Schritten, zwei Spalten am PC, mehr Kontrast im hellen Design | Browser: E-17 Anmeldung: erst die drei Schritte, dann das Feld · Browser: E-18 PC: zwei Spalten; hell: Hauptknopf mit Kontrast ab 4,5 : 1 |
| 24.12.2026 | **Spotify macht Pause: bis wann**, wie im Fork: Statt „in 530 Minuten“ stehen Tag und Uhrzeit da („bis heute, 23:40 Uhr“), und dass Spotify diese Zeit vorgibt. Auf der Startseite, der Spotify-Seite, bei der Suche und beim Hinzufügen. Die Spotify-Seite zeigt außerdem den letzten und den nächsten Abgleich mit Uhrzeit | Test: sperre_nennt_das_ende · Browser: Spotify bremst: Ende mit Tag und Uhrzeit, Abgleich: letzter und nächster mit Uhrzeit |
| 24.12.2026 | **Seltener abgleichen**: einmal am Tag statt alle 15 Minuten (wählbar 6 Stunden bis 7 Tage; im Fork 5 Minuten bis 1 Stunde). Die Box merkt sich den letzten Abgleich, bisher fragte sie nach jedem Einschalten neu. Kürzere Abstände von früher werden zu 24 Stunden | Test: nach_dem_einschalten_nicht_gleich_neu, settings_are_clamped · Browser: Abgleich: einmal am Tag, höchstens alle sechs Stunden |
| 24.12.2026 | **Playlists mit dem Namen der Box** kommen von selbst auf die Box, wie im Fork, nicht mehr fest „ZePoBox“ oder „MuPiBox“. Playlists mit dem alten Wort gehen weiter. Heißt die Box neu und passt keine Playlist mehr, wird nichts entfernt | Test: woerter_am_anfang_sind_der_name_der_box, umbenennen_nimmt_nichts_weg · Browser: Abgleich: Wörter am Anfang sind der Name der Box |
| 24.12.2026 | **Adresse im Netz getrennt vom Namen**: Zwei Boxen dürfen gleich heißen, die Adresse (z. B. `leos-box.local`) lässt sich unter „Über die Box“ ändern. Ist sie schon vergeben, sagt es die Seite | Test: adresse_der_box_aendern, adressen_sind_streng, dienst_ist_eingerichtet · Datei: tests/adresse.sh · Browser: Adresse der Box: geändert, der Name bleibt |
| 24.12.2026 | Spotify steht auch unter Einstellungen › Verbindung (wie im Fork), nicht nur in der Bibliothek | Browser: Einstellungen: Spotify steht unter „Verbindung“ |
| 24.12.2026 | Zufall: Die Titelliste bleibt vollständig, ein angetippter Titel ist auch der, der läuft (vorher zählte die Box in der falschen Reihenfolge); „Zurück“ führt immer aus dem Player | Test: b31_zufall_liste_und_zurueck, titel_aus_dem_rest_bei_zufall |
| 24.12.2026 | Titel 50 einer Playlist gewählt: Oben steht gleich dieser Titel, die anderen rauschen nicht mehr durch | Test: beim_vorspulen_rauscht_nichts_durch |
| 24.12.2026 | Titelliste zeigt sofort alle Titel eines Albums, auch wenn Spotify die Box bremst (öffentliche Album-Seite, dazu Vorrat für die ganze Bibliothek) | Test: titel_von_der_oeffentlichen_seite |
| 24.12.2026 | Bilder großer Podcasts (Checker Tobi) laden als kleine Fassung und schon nebenbei nach dem Einschalten | Test: bilder_gleich_klein_anfordern |
| 24.12.2026 | „Display live“ in der Eltern-App entfernt (hielt jedes Mal das Display an); Oberfläche hat Vorrang vor Hintergrundarbeit | Test: display_live_ist_weg |
| 24.12.2026 | Protokoll des Tons: Die Box sucht nicht mehr nach Kameras und Desktop-Rechten (sechs Fehler je Start); geht ein Kopfhörer aus, steht dort ein verständlicher Satz statt vier Fehlerzeilen | Test: ton_ohne_desktop_teile, protokoll_des_tons_verstaendlich |
| 24.12.2026 | Protokoll ohne die Fehler „RTKit …“ (sechs je Aufruf, tausende am Tag): PipeWire darf den Ton jetzt selbst in Echtzeit laufen lassen und fragt nicht mehr nach einem Dienst, den es auf der Box nicht gibt. Die Box ruft das Ton-System viel seltener auf, solange nichts spielt | Test: ton_darf_echtzeit |
| 24.12.2026 | Lautstärke über Bluetooth: Nur noch die Box regelt, nicht zugleich der Kopfhörer; der Ausgang folgt immer der Anzeige (auch wenn er heimlich leiser war); schnelles Tippen zählt sofort; nach einem kurzen Abriss gleich laut wie davor; ohne Kopfhörer ist der Lautsprecher wieder so laut wie vorher; Spotify bleibt nach Ansagen nicht mehr leise | Test: ausgang_folgt_der_box, kopfhoerer_nach_abriss_gleich_laut, kopfhoerer_startet_mit_der_lautstaerke_beim_einschalten, nach_ansagen_wieder_volle_lautstaerke, stumm_nach_abriss_wird_wieder_laut |
| 24.12.2026 | Vorgelesene Namen und Hinweise kommen nicht mehr verspätet: Ein neuer Name löst den vorigen ab, eine andere Seite beendet ihn, was zu spät käme, entfällt | Test: verspaetete_ansagen_entfallen |
| 24.12.2026 | **Ausgehörtes Spotify-Album**: War ein Album, eine Playlist oder eine Spotify-Folge zu Ende, merkte sich die Box die letzte Sekunde; „Weiterhören“ spielte dann nur noch sie. Jetzt beginnt es von vorn. Die Diagnose nennt das Ende und die Pause für eine Ansage nicht mehr „unerwartet gestoppt“, unterscheidet nach einem unsauberen Ende „Strom weg“ von „Programm weg“ und vermerkt, womit die Oberfläche beim Hängen beschäftigt war | Test: b30_ausgehoertes_album_beginnt_von_vorn, pause_fuer_eine_ansage_ist_kein_befund, unsauber_beendet_strom_oder_programm, neu_hochgefahren_nur_bei_anderer_kennung, unklare_befunde_stehen_vorn |
| 24.12.2026 | Befunde der Diagnose: Ein gespeichertes WLAN ließ sich bei zwei Empfängern (eingebaut und USB-Stick) manchmal nicht wählen, weil es zum anderen gehört; jetzt übernimmt der passende. Zwei gleichzeitige Speichervorgänge stören sich nicht mehr (sah aus wie ein Fehler der SD-Karte). „Spotify nicht verbunden“ meldet die Box nur noch, wenn es nach 20 s wirklich so ist | Test: gespeichertes_wlan_am_anderen_empfaenger, gleichzeitig_schreiben_geht_immer, kurz_abgemeldet_nach_neustart_ist_kein_befund |
| 24.12.2026 | **Leistung mitmessen**: Die Diagnose hält jede Viertelstunde fest, wie viel Arbeitsspeicher und Prozessor die Box im Alltag braucht, auch je Programm. Sie liest nur mit und stört nicht beim Hören. Die Auswertung schätzt damit, ob ein Pi Zero 2 W reicht. Der Speichertest des Selbsttests vergleicht jetzt wirklich (Mitte und Ende einer Runde) | Test: leistung_hoechst_und_tiefstwerte, leistung_im_bericht, speicher_vergleicht_mitte_und_ende_der_runde |
| 24.12.2026 | **15 Sekunden Stille beim Weiterhören**: Wer ein Spotify-Album kurz nach etwas anderem wieder antippte, wartete manchmal 15 s auf den Ton, weil Soloist für denselben Titel keinen Wechsel meldet. Jetzt fragt die Box nach 3 s nach und spielt weiter | Test: weiterhoeren_ohne_titelwechsel_haengt_nicht |
| 24.12.2026 | **Eigene Ordner in der Eltern-App**: Bibliothek › „Neuer Ordner“ anlegen und Einträge auswählen (z. B. alle Radiosender), später ändern, umbenennen oder auflösen. Auch neue Radiosender und Podcasts lassen sich gleich „In einem Ordner“ hinzufügen (bisher nur Playlists), und im Eintrag heißt das Feld jetzt „Ordner oder Künstler“ mit den vorhandenen Ordnern zum Antippen | Browser: Ordner: angelegt, zwei Einträge liegen darin, Ordner: umbenannt, ein Eintrag wieder eigene Kachel, Ordner: Eintrag über das Formular hineingelegt |
| 24.12.2026 | **Titelliste gleich vollständig**: Beim Start eines Albums standen erst 4 Titel da („1 von 4“), der Rest kam nach und nach. Jetzt holt die Box alle Titel des Albums einmal bei Spotify und merkt sie sich auf der Karte; bis dahin zeigt sie keine falsche Gesamtzahl. Ohne eingerichtete Spotify-Suche und bei Playlists fragt sie Soloist nach dem Start noch ein paar Mal nach | Test: titelliste_zeigt_gleich_alle, titelliste_waechst_nach_dem_start, artist_opens_albums_and_songs |
| 24.12.2026 | **Viel weniger Spotify-Anfragen**, wie im Fork: Künstler-Abos lasen bei jedem Abgleich alle Alben neu, Playlists immer ganz. Jetzt sieht die Box je Künstler höchstens alle 6 Stunden mit einer Seite nach, liest eine Playlist nur nach einer Änderung neu, hält zwischen zwei Anfragen 300 ms Abstand und lässt sich im Hintergrund Zeit. Eine kürzere Sperre hebt eine längere nicht mehr auf; das Protokoll zählt die Anfragen je Art | Test: zweiter_abgleich_fragt_fast_nichts, unveraenderte_playlist_wird_nicht_neu_gelesen, anfragen_halten_abstand, kept_checked_and_asked_again |
| 24.12.2026 | WLAN weg: Das Display zeigt es jetzt auch, wenn die Box noch einem Netz zugeordnet ist, der Router aber nicht mehr antwortet. Der Haken steht nur noch am wirklich verbundenen Netz, ein Tipp auf ein hängendes Netz verbindet neu, und der WLAN-Wächter holt beim Wechseln nicht mehr das alte Netz zurück | Test: nur_eine_stehende_verbindung_zaehlt, wlan_weg_wird_gezeigt_und_laesst_sich_neu_verbinden |
| 24.12.2026 | **„Hören mit“ im Player**: Ein Tipp auf Zeichen oder Prozent öffnet immer das Fenster mit Zustand, Akkustand und X, statt den Kopfhörer sofort zu trennen; es bleibt offen, bis der Kopfhörer verbunden ist | Test: u08_hoeren_mit_auswahl, u08_hoeren_mit_oeffnen_trennt_nicht · Bild: hoeren-mit-fenster |
| 24.12.2026 | **Kopfhörer verbinden sich von selbst**: „Automatisch verbinden“ (Eltern-App › Bluetooth) ist ab Werk an. Geht ein gekoppelter Kopfhörer in Reichweite an, verbindet die Box ihn spätestens nach 30 s. Wer selbst trennt, bleibt getrennt bis zum nächsten Einschalten | Test: kopfhoerer_von_selbst_ab_werk |
| 24.12.2026 | **Kopfhörer zu laut**: Ein neu verbundener Kopfhörer brachte seine eigene Lautstärke mit (oft die vom Handy) und behielt sie bis zu 15 s. Jetzt bekommt jeder neue Ausgang nach höchstens 2 s die Lautstärke der Box; ein Kopfhörer oder Bluetooth-Lautsprecher startet mit der „Lautstärke beim Einschalten“ (wenn fest eingestellt), nie über dem Maximum. Kopplungen speichert die Box jetzt dauerhaft (BlueZ: AlwaysPairable, JustWorksRepairing) | Browser: Lautstärke: sagt, womit Kopfhörer starten · Test: neuer_ausgang_bekommt_sofort_die_lautstaerke_der_box, kopfhoerer_startet_mit_der_lautstaerke_beim_einschalten, ausgang_von_wpctl, kopplung_gespeichert |
| 24.12.2026 | Selbsttest weicht der Familie: bricht ab, sobald jemand das Display anfasst, fängt nicht an, solange etwas spielt, prüft nichts nach dem Einschalten und wird nie lauter als die Höchstlautstärke der Familie. Hörschutz an jedem Ausgang, nicht nur bei Kopfhörern | Test: test_weicht_dem_menschen, test_nie_lauter_als_die_familie, ausgang_folgt_der_box |
| 23.12.2026 | Befunde der ersten Selbsttest-Runde auf der Box: Die Titelliste bleibt nach Sprüngen in der Reihenfolge des Albums (kein Titel doppelt, nichts verdreht); ein stehen gebliebener Hinweis schluckt im Selbsttest keinen Tipp mehr. Wischen auf der Bühne läuft so gleichmäßig wie mit der Leiste | Test: titelliste_bleibt_nach_spruengen_wie_das_album, wischen_auf_der_buehne_ohne_sprung · Selbsttest: titel_reihenfolge, reiter |
| 23.12.2026 | **Usability-Report** (10 Punkte): Kopfhörer auf der Bluetooth-Seite am Display verbinden und trennen (die MuPiBox kann dort nur löschen); „Hören mit“ ab zwei Kopfhörern mit einer Kachel je Gerät wie im Fork; Zurück-Pfeil in der Einrichtung; Warnung, bevor das verbundene WLAN gelöscht wird; Hinweise am Display mit großem Bild und einem Satz für Kinder („Hol bitte Mama oder Papa“, einstellbar); aufgebrauchtes Tageslimit mit einer Frage „Weiter hören lassen? 15 / 30 / 60 min“; „Weiterhören“ immer an der gemerkten Stelle; „Anderes WLAN“ (versteckt, WPS) am Handy; WLAN-Passwort-Fenster bleibt offen, bis die Box verbunden ist; überall dieselben Wörter (Eltern-App, WLAN, Automatisch von Spotify holen …) | Datei: tests/e2e/usability.mjs, src/app/usability.rs |
| 23.12.2026 | Bauablauf: Das Update erscheint erst, wenn auch das Testpaket gebaut ist und seine Tests bestanden hat (die Runde mit Ersatz-Abspielern läuft vor einem Release am PC); jede Funktion nennt ihren Test | Datei: tests/uebersicht.mjs |
| 23.12.2026 | Titelliste mit dem Finger durchwischen; die Pfeile sind weg | Selbsttest: titel_liste · Test: titelliste_wischen |
| 23.12.2026 | Eltern-App lädt sich nach einem Update der Box selbst neu (eine noch offene alte Seite meldete beim Aktualisieren nur „Das hat nicht geklappt“) | Browser: Box aktualisiert: die offene Seite lädt sich einmal neu |
| 23.12.2026 | Künstler mit Singles und EPs: für die Suche freigegebene, „Alles von …“ am Display und (Schalter, bei Musik an) Abos. Die MuPiBox holt nur Alben | Selbsttest: kuenstler_alben · Test: freigegebener_kuenstler_mit_singles, abo_mit_singles |
| 23.12.2026 | Titel in der Liste antippen: springt im laufenden Album direkt dorthin, ohne das Album neu zu starten | Selbsttest: titel_liste · Test: titel_im_laufenden_album_ohne_neustart |
| 23.12.2026 | Protokolle: „Ton“ (Meldungen von PipeWire, Zustand des Ausgangs); Geräte- und IP-Adressen geschwärzt | Browser: Protokolle: Ton mit Zustand des Ausgangs · Test: protokoll_ohne_adressen |
| 23.12.2026 | Stopp-Knopf in „Läuft gerade“ auf der Startseite hält wieder an (er öffnete den Player) | Selbsttest: kachel_oeffnen |
| 23.12.2026 | **Update-Kanäle**: Stabil, Entwicklung und „Letzter Tag“ mit je einem Knopf, auch zurück zu einer älteren Version; SD-Karte wahlweise nur mit stabilen Versionen ([Anleitung](updates.md)). „Beta“ gibt es hier nicht | Datei: tests/kanal.sh · Test: neueste_je_kanal |
| 23.12.2026 | **Folge vor dem Hinzufügen anhören**: bei Podcasts und ARD-Sendungen, am Handy; die Box bleibt still. Bei Spotify-Podcasts geht das nur in der Spotify-App | Browser: Reinhören: die Folge spielt am Handy |
| 23.12.2026 | **Umzug in beide Richtungen**: das Backup einer MuPiBox hier einspielen (Bibliothek, Einstellungen, Spielzeit, Wünsche, Vorrat, Smart-Sync, eigene Bilder, Spotify-Zugang) und ein Backup für eine MuPiBox herunterladen. Was es hier nicht gibt (TIDAL, NAS, MQTT, Telegram …), hebt die Box auf und schreibt es wieder hinein | Test: there_and_back_again |
| 23.12.2026 | Eigenes Maximum für Kopfhörer; Lautstärke angleichen (sanft, kräftig) für Podcasts und Radio; Akkustand der Kopfhörer; „Hören mit“ am Display abschaltbar | Test: volume_from_wpctl · von Hand: Akkustand und Ton am echten Kopfhörer |
| 23.12.2026 | Zufall-Knopf im Player; Zurück im Player: Musik läuft weiter oder hört auf | Selbsttest: player_knoepfe · Test: titel_antippen_bei_zufall_bleibt_gemischt |
| 23.12.2026 | Spotify-Podcast als Ordner mit seinen Folgen; „Spotify-Suche“ als Kachel | Test: spotify_podcast_opens_episodes, search_word_opens_albums |
| 23.12.2026 | Podcast-Folgen auf der Box speichern (die neuesten von selbst oder einzelne), Folgenliste in der Eltern-App | Test: newest_come_and_old_ones_go, folgen_ansehen_spielen_behalten |
| 23.12.2026 | Lampe im Ein-/Ausschalter: Anschluss (GPIO), Helligkeit bei hellem und dunklem Display, blinkt beim Hoch- und Herunterfahren | Browser: Lampe im Schalter: gespeichert · Test: dims_softly |
| 23.12.2026 | Titel in der Titelliste antippen: Während Musik lief, ging ein Tippen manchmal verloren; behoben | Test: titelzeilen_bleiben_stehen · Selbsttest: titel_liste |
| 23.12.2026 | Hinweis auf der Startseite, wenn es eine neue Version gibt; Erinnerung 14 und 3 Tage vor Ablauf der Spotify-Anmeldung und sobald Spotify sie ablehnt (verlängern lässt Spotify nur einen Menschen) | Browser: Start: Hinweis auf eine neue Version · Test: reminds_before_the_login_ends |
| 23.12.2026 | Smart-Sync: Konflikte zeigen und dem Abgleich übergeben | Test: conflicts_hidden_wifi_and_restart, parents_hand_an_item_to_the_sync |
| 23.12.2026 | WLAN: verstecktes Netz, Passwort eines gespeicherten Netzes ändern, WLAN neu starten | Browser: WLAN: mit verstecktem Netz verbunden |
| 23.12.2026 | Handbuch in der Eltern-App, mit Suche, auch ohne Anmeldung | Browser: Handbuch: Suche führt zum Kapitel |
| 22.12.2026 | Hinzufügen wie auf der MuPiBox: eigene Seiten „Auf Spotify suchen“ (Künstler, Alben, Titel, Playlists; Künstler öffnen, Alben aussuchen oder abonnieren; „Meine Playlists“; Ordner auf der Startseite), „Podcasts suchen“, „Radiosender suchen“, „Link einfügen“ | – |
| 22.12.2026 | Bibliothek nach Künstlern mit Suche und Filtern (Kategorie, Quelle), Abo direkt beim Künstler ändern, „Verwaltete Inhalte“ | – |
| 22.12.2026 | Künstler-Kachel von Spotify öffnet sich: alle Alben (auch Singles), im Album die Titelliste; Reihenfolge und Auswahl der Alben, Albumliste in der Eltern-App | – |
| 22.12.2026 | Cover bleiben auf der SD-Karte (bis zu 2000, auch über Neustart und Update); die Box bleibt bedienbar, während Bilder laden | – |
| 22.12.2026 | Datum neben den Versionen (Updates und „Über die Box“) | – |
| 22.12.2026 | Start- und Wartungsbilder: 24 eigene Szenen mit dem Namen der Box, zufällig (bis alle dran waren) oder fest, eigenes Foto, Vorschau; auch bei Update, Neustart und Ausschalten | – |
| 22.12.2026 | „Startet mit“: welcher Reiter nach dem Einschalten offen ist | – |
| 22.12.2026 | Betriebssystem aktualisieren (Seite Updates) | – |
| 22.12.2026 | WLAN-Wächter: verbindet neu, wenn das WLAN hängt | – |
| 22.12.2026 | Spotify repariert sich, wenn es hängt, und spielt an derselben Stelle weiter; „Spotify neu starten“ und „Display und Player neu starten“ von Hand | – |
| 22.12.2026 | Sortieren durch Ziehen am Display (die Pfeile gibt es weiter) | – |
| 22.12.2026 | Speicherplatz der SD-Karte unter „Über die Box“, mit Hinweis, wenn die Box nicht die ganze Karte nutzt | – |
| 22.12.2026 | Verschlüsselung (HTTPS) samt Zertifikat der Box und eigenem Zertifikat; Spotify-Anmeldung direkt über die Box; Stimme von Google; Probe und Durchsage melden, wenn Google nicht erreichbar ist | – |
| 22.12.2026 | Cover suchen, eigene Cover, Ansicht, Texte auf dem Display, Podcast-Hörstand, Protokolle, Display live, Geräteliste | – |
| 21.12.2026 | Spotify-Konto, Smart-Sync, Künstler-Abos, Suche und Wünsche am Display | – |
