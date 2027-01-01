# Updates: stabil, Entwicklung und benannte Stände

Eine Box holt ihre Versionen aus einem von drei Kanälen, wie die MuPiBox. In der Eltern-App unter
**Einstellungen › Updates** steht oben, ob es etwas Neues gibt, mit dem Knopf „Aktualisieren“. Unter „Andere
Versionen“ steht für jeden Kanal eine Zeile mit eigenem Knopf.

| Auf der Seite | Was es ist | Heißt auf GitHub |
|---|---|---|
| **Stabil** (grün) | die geprüfte Version für den Alltag | `v1.0`, `v1.1` …, dort als **Latest** markiert |
| **Entwicklung** (orange) | der letzte Stand, bei jeder Änderung neu | `dev` (Pre-release) |
| **Fester Entwicklungsstand** (orange) | ein festgehaltener Entwicklungsstand; bleibt, wie er ist | `dev-2026-12-23-name` oder mit Nummer `dev-0.0.1` (Pre-release) |

**Stabil ist nur, was eine Nummer mit `v` trägt und auf GitHub keine Vorabversion ist.** Alles mit `dev` ist nicht
geprüft.

Die Box bleibt in dem Kanal, aus dem zuletzt installiert wurde: Von dort kommen die Hinweise auf neue Versionen. Ein
Tipp auf den Knopf eines anderen Kanals wechselt. Das geht auch zu einer älteren Version („Installieren (älter)“).
Startet eine Version nicht, holt die Box die vorige samt Kanal von selbst zurück. Läuft sie, macht aber Ärger, geht es unter
„Seit dem Update stimmt etwas nicht?“ mit „Vorige Version holen“ zu der Version, die vorher auf der Box lief
([Schritt für Schritt](anleitung.md#nach-einem-update-stimmt-etwas-nicht)).

GitHub nimmt je Internetanschluss höchstens 60 Anfragen in der Stunde an, alle Geräte im Heimnetz zusammen. Die Box
merkt sich darum die Liste: Für die Eltern-App ist sie höchstens eine Minute alt, für Home Assistant höchstens eine
Stunde. Sind die Anfragen aufgebraucht, sagt die Seite, ab wann es wieder geht.

## Eine stabile Version oder einen benannten Stand machen

1. Auf GitHub: **Actions › Bauen › Run workflow**.
2. Unter **Use workflow from** wählen, was gebaut wird: `main` (der letzte Stand) oder unter **Tags** ein benannter
   Stand, der sich auf der Box bewährt hat.
3. **Als was veröffentlichen?**
   - `stabil`, dazu als Name die Nummer, z. B. `v1.0`
   - `tag`, dazu ein kurzer Name, z. B. `startseite`; daraus wird `dev-2026-12-23-startseite`
4. **Run workflow**. Der Bau prüft alles wie sonst und veröffentlicht erst danach.

Dasselbe macht eine Marke mit so einem Namen, die mit Git hochgeladen wird (`v1.0`, `dev-2026-12-23-startseite`,
`dev-0.0.1`). Den Namen zeigt die Eltern-App unter Einstellungen › Name & Speicher und unter Updates.
Eine Nummer gibt es nur einmal; für eine Korrektur die nächste nehmen (`v1.0.1`).

## Sicherheits-Updates nach dem ersten Update

Beim ersten Update von einer Version, die eine neue Version noch nicht selbst bestätigt, prüft erst der nächste Start.
Bis dahin holt die Box keine Sicherheits-Updates des Betriebssystems. Wer in dieser Zeit auf „Aktualisieren“ tippt, wird
vorgemerkt (die Vormerkung gilt sieben Tage). Die Eltern-App sagt: „Die Sicherheits-Updates sind vorgemerkt. Sie kommen
gleich oder beim nächsten Einschalten.“

## SD-Karten, die nur stabile Versionen holen

Es gibt zwei fertige Abbilder:

| Datei | Liegt bei | Die Box holt |
|---|---|---|
| `zepobox-sd-karte.img.xz` | [dev](https://github.com/fetredlwl/ZePoBox/releases/tag/dev) | aus allen drei Kanälen, zuerst Entwicklung |
| `zepobox-sd-karte-nur-stabil.img.xz` | jeder stabilen Version | **nur stabile Versionen**; die anderen zeigt sie gar nicht |

Das Abbild „nur stabil“ entsteht von selbst mit jeder stabilen Version. Vor der ersten stabilen Version gibt es also
noch keins.

Bei der Installation per SSH entscheidet ein Schalter: `install.sh --nur-stabil`. Umgekehrt hebt
`install.sh --alle-kanaele` die Sperre wieder auf. Von der Eltern-App aus geht das absichtlich nicht.

Die Sperre steht in `/etc/zepobox/install.conf` (`KANAELE=stabil`). Diese Datei kann nur root ändern, und das
Update-Skript prüft sie selbst: Auch wenn jemand der Box etwas anderes unterschieben will, nimmt sie nur ein Paket, das
als stabil gebaut wurde.
