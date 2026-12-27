# Konzept: „Was ist neu?“ in der Eltern-App

Stand 27.12.2026, mit DevOps und Performance abgestimmt, noch nicht gebaut. Pflicht vor v1.0.

**In einem Satz:** Unter „Updates“ steht bei einer neuen Version eine zugeklappte Zeile „Was ist neu?“ mit höchstens fünf
kurzen Sätzen für Eltern. Wer eine Version überspringt, sieht die Punkte beider.

## Was Eltern sehen

1. **Neue Version da:** unter dem Knopf „Aktualisieren“ die zugeklappte Zeile „Was ist neu?“. Gezeigt wird alles, was
   gegenüber der installierten Version dazukommt.
2. **Nach dem Update:** dieselbe Zeile unter „Deine Box ist aktuell.“, mit dem, was dieses eine Update gebracht hat. Sie
   bleibt bis zur nächsten neuen Version stehen. So muss sich die Box nicht merken, wer sie schon gesehen hat.
3. Es gibt immer höchstens **eine** solche Zeile, nie eine ältere Historie.
4. Mehrere Versionen auf einmal: je Version ein kleiner Abschnitt, die neueste oben, höchstens fünf Versionen. Sind es
   mehr, steht darunter: „Dazu kommen Verbesserungen aus 3 älteren Versionen.“
5. Kein Fenster, kein Schalter, nichts am Display.

## Beispiel: ein Update (dev-0.0.20 → dev-0.0.21)

> **▾ Was ist neu?**
>
> - Nach dem Einschalten wartet die Box mit dem Ton, bis die eingestellte Lautstärke wirklich gilt. Das kann ein paar Sekunden dauern.
> - Podcasts und Radiosender aus der Suche lassen sich gleich anhören.
> - Zweimal schnell tippen holt nichts mehr aus Versehen auf die Startseite.
> - Nach dem Sortieren einer Playlist spielt das Lied, das angetippt wurde.
> - Unter „Freigaben“ steht, wann etwas dazukam und ob dein Kind es selbst geholt hat.

Bei nur einer Version steht keine Überschrift darüber: Welche es ist, steht schon in der Karte.

## Beispiel: zwei auf einmal (dev-0.0.19 → dev-0.0.21)

> **▾ Was ist neu?**
>
> **dev-0.0.21** · 27.12.2026
> - Nach dem Einschalten wartet die Box mit dem Ton, bis die eingestellte Lautstärke wirklich gilt. Das kann ein paar Sekunden dauern.
> - Podcasts und Radiosender aus der Suche lassen sich gleich anhören.
> - (die übrigen Punkte wie oben)
>
> **dev-0.0.20** · 26.12.2026
> - Spotify verlangt seltener eine Pause, auch bei Künstlern mit vielen Alben.
> - Macht Spotify doch Pause, zeigt die Suche weiter, was die Box schon kennt.
> - Bei langen Playlists stimmt die Zahl der Lieder.
> - Ein Kopfhörer gilt erst als verbunden, wenn er es wirklich ist.

## Regeln für die Texte

- 1 bis 5 Punkte je Version, je Punkt höchstens zwei kurze Sätze und 160 Zeichen.
- Was besser geht, nicht wie. Was Kinder merken, zuerst. „Du“ und „dein Kind“.
- Keine Kennungen, Fachwörter, Links oder Namen, nichts über einzelne Familien.
- Keine Einzelheiten zu Sicherheitslücken. Erlaubt ist: „Die Box ist besser geschützt. Bitte bald aktualisieren.“
- Gibt es für Eltern nichts zu sehen: „Kleine Verbesserungen im Hintergrund.“
- Eine **stabile** Version fasst alles seit der letzten stabilen zusammen: Wer nur stabile nimmt, sieht die Texte
  dazwischen nie.

Den Text schreibt der Usability-Experte zusammen mit seinem Rundgang, und zwar **auf dem Testzweig, vor dem Testlauf**. Käme er
erst kurz vor der Marke dazu, wäre der markierte Stand nicht mehr der geprüfte.

## Woher der Text kommt

**Besser als eine eigene Datei zum Laden: der Text der Veröffentlichung auf GitHub.** Die Box holt für die Update-Seite
schon heute die Liste der letzten 100 Veröffentlichungen, samt deren Text (`src/kanal.rs`, `auf_github`). Damit kennt auch
die alte Version die neuen Texte, und es braucht **keine zusätzliche Anfrage**.

- Gepflegt wird `docs/was-ist-neu.md`: je Marke eine Überschrift (`## dev-0.0.22`), darunter die Punkte.
- Beim Veröffentlichen hängt der Bau den passenden Abschnitt an den bisherigen Text, **hinter** Kennung und „Stand: …“,
  denn die liest die Box schon heute dort. Trenner ist die Zeile `## Was ist neu?`.
- Die Box trennt den Abschnitt ab, bevor sie Kennung und Datum liest: Ein Satz mit „Stand: “ darf nichts verfälschen.
- Die Box nimmt danach nur Zeilen, die mit `- ` beginnen, ohne Steuerzeichen, kürzt zu lange und lässt überzählige weg. Die Eltern-App zeigt
  sie nur als Text, nie als HTML.
- Kein Netz, GitHub bremst oder kein Text: keine Zeile. Das Update geht trotzdem.
- Im Speicher bleiben nur die Punkte der gezeigten Versionen, nicht die aller 100. Für Home Assistant ändert sich nichts.
- Gespeichert wird nichts, also ist auch am Backup nichts zu ändern.

## Welche Versionen gezählt werden

„Neuer“ richtet sich bei Entwicklungsständen nach dem Datum („Stand“), bei stabilen nach der Nummer.

| Fall | Gezeigt wird |
|---|---|
| Fester Stand → neuerer fester Stand | alle festen Stände dazwischen und der neue |
| Stabil → neuere stabile | alle stabilen dazwischen und die neue, keine Entwicklungsstände |
| Entwicklung oder fester Stand → stabil | nur der Text der stabilen Version |
| Stabil → Entwicklung oder fester Stand | nur feste Stände, die später gebaut sind als die installierte |
| Kanal „Entwicklung“ (ohne Nummer) | die festen Stände, die seit der installierten dazugekommen sind. Gibt es keinen, keine Zeile: Dieser Stand ändert sich ständig und bekommt keinen eigenen Text |
| Zurück zu einer älteren Version | keine Zeile, weder davor noch danach. Bei der nächsten neuen Version zählt wieder alles ab der installierten |
| Version davor unbekannt (erstes Update, frische Karte, überschriebener Stand aus „Entwicklung“) | nach dem Update nur der Text der installierten Version; hat sie keinen, keine Zeile. Lieber nichts als etwas Falsches |
| Die Box kehrte von selbst zurück | keine Zeile |
| Neue Version lief nicht oder wurde verlassen | keine Zeile, es wird ja nichts angeboten |

Was davor lief, steht schon auf der Box (`VERSION.vorher`, nur die Kennung); das Datum dazu kommt aus derselben Liste von
GitHub. `update.sh` bleibt, wie es ist.

**Beim ersten Mal:** Lesen kann das erst die Version, die es mitbringt. Bei diesem Update gibt es vorher noch keine Zeile,
danach schon. Ältere Veröffentlichungen haben keinen Text und fallen weg.

## Was der Bau prüft

- **Form, bei jedem Bau:** Jeder Abschnitt in `docs/was-ist-neu.md` hat 1 bis 5 Punkte, keiner über 160 Zeichen, ohne Link und
  ohne `<`. So fällt ein Fehler früh auf und nicht erst an der Marke.
- **Vorhanden, gleich nach „Welcher Kanal?“:** Marken wie `dev-0.0.22` (`^dev-[0-9]+(\.[0-9]+)+$`) und stabile Versionen
  (`^v[0-9]`) brauchen ihren Abschnitt. Sonst bricht der Bau ab und sagt, was fehlt.
- **Freiwillig** ist er bei von Hand gestarteten Ständen (`dev-<Datum>-<Name>`). `dev` und `poweruser` bekommen keinen.

Der Bau sucht erst im eigenen Stand, dann in `main` (`git show origin/main:docs/was-ist-neu.md`). Das hilft bei stabilen
Versionen, die aus einem älteren, bewährten Stand entstehen.

**Grenze:** Der Ablauf stammt aus dem markierten Commit. Eine stabile Version aus einem Stand von **vor** dem Einbau bekommt
keinen Text. v1.0 muss also aus einem Stand danach entstehen.

**Aufteilung im Ablauf:** Der Job `box` (darf nur lesen) legt den Abschnitt als kleine Datei in ein eigenes Artefakt.
„Veröffentlichen“ hängt sie nur an (`--notes-file`) und bekommt weiter keinen Checkout.

## Aufwand, grob geschätzt

| Wo | Was | Wer |
|---|---|---|
| `src/kanal.rs`, `src/web.rs` | Text lesen, passende Versionen wählen, in `/api/update` mitgeben; Tests für jede Zeile der Tabelle. Etwa 100 Zeilen und Tests | Performance |
| `web/app.js` | die eine Zeile; Browserprüfung mit einer, zwei und keiner Version | Usability |
| `build.yml`, kleines Prüfskript | Eintrag prüfen und anhängen, Skript mit Test; etwa 1–2 Stunden und ein Lauf auf dem Testzweig | DevOps |
| `docs/was-ist-neu.md` | die Texte | Usability |

## Bewusst nicht

Kein Hinweis am Display, keine Benachrichtigung, keine Texte unter „Andere Versionen“, keine Liste aller Versionen, vorerst
nichts in Home Assistant.
