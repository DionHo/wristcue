# Installation ohne Mac (GitHub Actions + TestFlight)

Diese Anleitung bringt Slidecue auf die Apple Watch und das PC-Programm auf Windows bzw.
Ubuntu – nur mit Windows-PC (oder Handy-Browser), iPhone und Apple Watch. Gebaut und
signiert wird auf einem macOS-Runner von GitHub Actions, verteilt wird über TestFlight. Der
Ablauf ist derselbe wie bei pokit-watch und waybook.

## Was du brauchst

| | |
|---|---|
| Apple Developer Program | hast du schon (pokit-watch, waybook). |
| iPhone mit gekoppelter Apple Watch | watchOS 26 oder neuer (Apple Watch SE 3 wird mit watchOS 26 ausgeliefert). |
| Dieses Repository auf GitHub | Öffentliche Repos haben kostenlose macOS-Runner. |
| PC mit Bluetooth LE | Der Adapter muss die Peripheral-Rolle können (prüft das Programm beim Start). |

## Einmalige Einrichtung

### 1. Bundle-IDs registrieren

<https://developer.apple.com/account/resources/identifiers/list> › **+** › *App IDs* › *App*:

1. Description `Slidecue`, Bundle ID *Explicit*: `io.github.dionho.wristcue`
2. Description `Slidecue Watch App`, Bundle ID `io.github.dionho.wristcue.watchkitapp`
3. Description `Slidecue Widgets`, Bundle ID `io.github.dionho.wristcue.watchkitapp.widgets`

Capabilities müssen keine angehakt werden: Bluetooth und die Hintergrundmodi stehen nur in
der Info.plist, eine App Group gibt es nicht. Erfahrungsgemäß legt der Workflow fehlende IDs
beim Signieren selbst an (`-allowProvisioningUpdates`); bricht der Export mit „No profiles for
…“ ab, die ID hier von Hand registrieren.

### 2. App in App Store Connect anlegen

<https://appstoreconnect.apple.com/apps> › **+** › *Neue App*:

- Plattform: **iOS**
- Name: `Slidecue` (muss im ganzen App Store eindeutig sein; ist er belegt, z. B.
  `Slidecue Remote` – das ändert nur den Store-Eintrag, nicht den Namen auf der Uhr)
- Primäre Sprache: Deutsch
- Bundle-ID: `io.github.dionho.wristcue`
- SKU: `wristcue`
- Benutzerzugriff: Uneingeschränkt

Die App wird nie veröffentlicht; der Eintrag ist nur nötig, damit TestFlight die Builds annimmt.

### 3. Secrets in diesem Repository hinterlegen

Secrets gelten pro Repository – die von pokit-watch bzw. waybook müssen hier noch einmal
eingetragen werden. Der API-Schlüssel (die `.p8`-Datei von damals) lässt sich wiederverwenden;
falls sie nicht mehr da ist, einen neuen Schlüssel erstellen (App Store Connect › Benutzer und
Zugriff › Integrationen › App Store Connect API › Team-Schlüssel, Rolle **Admin**).

*Settings › Secrets and variables › Actions › New repository secret*:

| Name | Inhalt |
|---|---|
| `APPLE_TEAM_ID` | Team-ID (developer.apple.com › Account › Mitgliedschaftsdetails) |
| `APPSTORE_KEY_ID` | Schlüssel-ID |
| `APPSTORE_ISSUER_ID` | Issuer-ID |
| `APPSTORE_PRIVATE_KEY` | Kompletter Inhalt der `.p8`-Datei inklusive `-----BEGIN PRIVATE KEY-----`/`-----END PRIVATE KEY-----` |

Die `.p8`-Datei gehört nicht ins Repository und nicht in einen Chat.

## Build auf die Uhr bringen

### 4. Workflow starten

*Actions › TestFlight › Run workflow* (Branch auswählen, „Upload“ angehakt lassen). GitHub zeigt
„Run workflow“ nur für Workflows, die im Standard-Branch (`main`) liegen. Solange der Code nur
im Arbeits-Branch `claude/…` steckt, startet ein Commit mit `[testflight]` in der Nachricht den
Upload, `[testflight-check]` prüft nur die Signierung.

Der Lauf dauert einige Minuten: Projekt generieren, archivieren, mit Apples Cloud-Zertifikat
signieren, hochladen. Danach verarbeitet Apple den Build noch 5–30 Minuten. Die Zusammenfassung
des Laufs zeigt Version, Build-Nummer (`yymmddHHMM`, UTC), die SDKs und Warnungen von App Store
Connect.

### 5. Tester eintragen und installieren

1. App Store Connect › Slidecue › **TestFlight** › *Interne Tests* › **+**: Gruppe anlegen
   (z. B. `Ich`), „Automatische Verteilung“ aktiviert lassen, dich selbst eintragen.
2. **TestFlight** auf dem iPhone öffnen, „Slidecue“ › *Installieren*. Die Watch-App kommt mit,
   wenn auf dem iPhone *Watch › Allgemein › Automatische App-Installation* aktiv ist; sonst in
   der iPhone-App **Watch** unter *Verfügbare Apps* installieren.
3. Auf der Uhr **Slidecue** öffnen und Bluetooth erlauben.

### 6. Für Vorträge einstellen

Die Watch hält die Verbindung, solange Slidecue die zuletzt benutzte App ist – auch gedimmt mit
gesenktem Handgelenk. watchOS kehrt aber nach 2 Minuten zum Zifferblatt zurück. Deshalb einmal:

*Einstellungen* (auf der Uhr) › *Allgemein* › *Zur Uhr zurückkehren* › **Slidecue** ›
*Eigene* › **Nach 1 Stunde**.

Während des Vortrags die Krone nicht drücken und die Hand nicht aufs Display legen: beides
schickt die App sofort in den Hintergrund. Double Tap funktioniert nur mit gehobenem
Handgelenk; ein Tippen auf die gedimmte Anzeige schaltet trotzdem weiter.

## Danach

- **Neue Version:** Änderungen pushen, Workflow erneut starten. TestFlight bietet das Update an.
- **Ablauf nach 90 Tagen:** TestFlight-Builds laufen ab. Vorher den Workflow noch einmal
  starten – das geht auch vom Handy aus (GitHub-App oder Browser).
- **Versionsnummer:** `MARKETING_VERSION` in `project.yml`. Die Build-Nummer vergibt der
  Workflow selbst (Zeitstempel).

## Wenn etwas schiefgeht

Das Log des fehlgeschlagenen Schritts in GitHub Actions zeigt die Ursache; bei Fehlern werden
die vollständigen Logs zusätzlich als Artefakt `testflight-logs` angehängt.

| Meldung | Ursache / Lösung |
|---|---|
| `Repository secret for … is missing` | Secret aus Schritt 3 fehlt in *diesem* Repository. |
| `does not look like a .p8 key` | In `APPSTORE_PRIVATE_KEY` fehlt ein Teil der Datei. Komplett neu einfügen. |
| `No profiles for '…' were found` / `No signing certificate` | Eine der drei Bundle-IDs aus Schritt 1 fehlt, oder der API-Schlüssel hat nicht die Rolle Admin. |
| `No suitable application records were found` | Schritt 2 fehlt, oder die Bundle-ID passt nicht. |
| Build erscheint nicht in TestFlight | Verarbeitung abwarten; Apple schickt bei Problemen eine E-Mail an die Apple-ID. |

## PC-Programm

*Wird mit dem PC-Programm ergänzt.*
