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

Ohne Installation und ohne Adminrechte. Die Dateien entstehen bei jedem Push mit Änderungen
unter `desktop/` im Workflow **Desktop** (Actions › Lauf › *Artifacts*, 30 Tage gespeichert):

| Artefakt | Datei | Wofür |
|---|---|---|
| `slidecue-windows` | `Slidecue.exe` | das Programm für Windows 10/11 |
| `slidecue-ubuntu` | `Slidecue.AppImage` | das Programm für Ubuntu 24.04 |
| `slidecue-probe-windows` | `Slidecue-Probe.exe` | Prüfprogramm: kann der Bluetooth-Adapter das überhaupt? |

### Zuerst prüfen (Windows)

`Slidecue-Probe.exe` per Doppelklick starten (SmartScreen warnt bei unsignierten Dateien:
*Weitere Informationen* › *Trotzdem ausführen*). Das Fenster zeigt den Adapter und
**Peripheral role: yes/NO**. Bei *NO* kann dieser Adapter Slidecue nicht tragen; ein
USB-Bluetooth-Stick mit Bluetooth 5 kann helfen.

Das Prüfprogramm probiert zuerst alle Arten zu werben je 5 Sekunden lang durch (Zeilen
`RESULT 1/6` bis `RESULT 6/6`, etwa eine halbe Minute) und behält dann die erste, die läuft.
Für Rückfragen bitte diese Zeilen mitschicken.

Gegentest mit dem iPhone: App **nRF Connect** (App Store) › Scanner › den PC mit dem Service
`D5B8E34B-…` (oder `D5B8`, wenn der Treiber nur kurze UUIDs annimmt) verbinden › bei `…E34C` lesen, bei `…E34E` die Benachrichtigungen einschalten,
auf `…E34D` ein paar Bytes schreiben: Sie kommen als Benachrichtigung zurück und erscheinen
im Fenster des Prüfprogramms.

### Windows

1. `Slidecue.exe` in einen eigenen Ordner legen und starten.
2. *Watch koppeln …* klicken. Auf der Uhr: Slidecue › *PC koppeln*. Die Uhr zeigt einen
   sechsstelligen Code, ihn am PC eingeben, *Koppeln*.
3. Präsentation starten (PowerPoint, Impress, PDF), die Uhr schaltet mit Bild ab/Bild auf.
   Für Web-Folien in den Einstellungen *Pfeil rechts / links* wählen.

PowerPoint darf **nicht als Administrator** laufen: Windows verwirft dann Tastendrücke von
normalen Programmen. Slidecue erkennt das und meldet „Zielfenster läuft als Administrator“.

Fenster schließen lässt Slidecue im Tray weiterlaufen (abschaltbar); *Beenden* steht im
Tray-Menü. *Mit Windows starten* trägt Slidecue unter `HKCU\…\Run` ein. Daten:
`%APPDATA%\Slidecue` (Einstellungen, Liste der Uhren), die Schlüssel in der
Windows-Anmeldeinformationsverwaltung.

### Ubuntu 24.04

1. `Slidecue.AppImage` ausführbar machen (`chmod +x Slidecue.AppImage`) und starten. Fehlt
   FUSE (libfuse2), mit `./Slidecue.AppImage --appimage-extract-and-run` starten.
2. Unter Wayland fragt Ubuntu beim ersten Start, ob Slidecue Eingaben senden darf
   („Fernsteuerung“) – erlauben. Die Freigabe bleibt gespeichert.
3. Koppeln wie unter Windows.

Bluetooth muss eingeschaltet sein; Root oder die Gruppe `bluetooth` braucht es nicht. Das
Tray-Symbol zeigt Ubuntus AppIndicator-Erweiterung an. Daten: `~/.config/slidecue`, die
Schlüssel im GNOME-Schlüsselbund. Unter Ubuntu 22.04 mit Wayland geht kein Tastenversand;
dort beim Anmelden „Ubuntu on Xorg“ wählen.

### Wenn etwas nicht geht

| Meldung | Bedeutung / Abhilfe |
|---|---|
| „Dieser Bluetooth-Adapter unterstützt keine Peripheral-Rolle.“ | Der Adapter kann nicht werben; USB-Stick mit Bluetooth 5 versuchen. |
| „Bluetooth-Werbung ist auf diesem PC per Richtlinie gesperrt.“ | Verwalteter PC; nur die IT kann das freigeben. |
| „Der Bluetooth-Dienst (bluetoothd) läuft nicht.“ | Ubuntu: Bluetooth in den Einstellungen einschalten. |
| „Portal-Freigabe fehlt …“ | *Freigabe anfragen* klicken und im Dialog erlauben. |
| Uhr: „Der PC kennt diese Uhr nicht mehr.“ | Am PC entkoppelt; neu koppeln. |
| Uhr brummt länger nach *Weiter* | Der PC hat nicht geantwortet; Uhr zeigt unter PCs › Diagnose, was passiert ist (Screenshot hilft). |
| Uhr: „Das PC-Programm ist für diesen Befehl zu alt“ bei den Pfeiltasten | PC-Programm 0.2.0 oder neuer nehmen. |
| Uhr: keine Pfeiltasten | Ab Uhr-App 0.3.2 aus; einschalten unter PCs › Einstellungen › *Pfeiltasten*. |
| Uhr: Wo ist die PC-Liste? | Ab Uhr-App 0.3.5: über den Tasten nach links wischen (beim Mauspad über den Tasten darunter). Der PC-Name oben ist nur noch eine Anzeige. |

### Verbindungsabbrüche aufzeichnen (Debug-Protokoll)

1. Im PC-Programm unter Einstellungen **Debug-Protokoll** anhaken. Es schreibt
   `slidecue-debug.log` in `%APPDATA%\Slidecue` (Ubuntu: `~/.config/slidecue`); *Datei zeigen*
   öffnet den Ordner.
2. Die App auf der Uhr einmal schließen und wieder öffnen (oder warten, bis sie sich neu
   verbindet): Ab der nächsten Verbindung schickt die Uhr ihre eigenen Zeilen mit, auch die
   aus der Zeit, in der die Verbindung weg war. Im Protokoll stehen sie als `watch`.
3. Normal benutzen, bis es abbricht. Ungefähre Uhrzeit merken.
4. Die Datei schicken (oder die Zeilen um die Uhrzeit herum).

Ohne PC geht es auch: Uhr › PCs › Diagnose › *Protokoll teilen* (z. B. per Mail an dich).

Was die Zeilen sagen: `CBError 6` / „link lost: supervision timeout“ heißt, die Funkverbindung
ist abgerissen (Abstand, Körper dazwischen, WLAN-Störungen auf 2,4 GHz). `CBError 7` / „the PC
closed the connection“ heißt, Windows hat getrennt. „timer paused … (app suspended?)“ heißt,
watchOS hat die App angehalten. „no answer from PC“ heißt, der PC hat 25 s lang nicht
geantwortet.

**Ruckelnder Mauszeiger** (ab Uhr 0.3.2 / PC 0.2.1): Debug-Protokoll an, etwa eine Minute
das Mauspad benutzen (langsame und schnelle Striche, nicht am Rand), Datei schicken. Alle
5 s steht dort eine Zeile vom PC („pointer moves, gaps between them …“: wie gleichmäßig die
Bewegungen ankommen, und wie oft der Zeiger nicht da stand, wo ihn die letzte Bewegung
hingesetzt hat) und eine von der Uhr („mouse pad …“: Touch-Ereignisse pro Paket, verspäteter
Takt, Funk belegt). Zum Vergleich gern einmal mit und einmal ohne Debug-Protokoll fühlen: Die
Protokollzeilen der Uhr belegen selbst etwas Funkzeit.

Ab PC 0.2.2 / Uhr 0.3.3: In den Einstellungen glättet **Zeiger glätten** (an) die Bewegung,
der Zeiger folgt dafür etwa 60 ms später; zum Vergleich ausschalten. Im Protokoll steht beim
Verbinden „connection interval … ms“ (wie oft die Uhr Daten schicken kann) und „asked for a
shorter connection interval: …“ (ob Windows um ein kürzeres bitten konnte); ändert es sich,
folgt „connection now …“. Die Uhr schickt ihre Protokollzeilen erst, wenn das Mauspad 2 s
ruht, und nach dem Start nur die der letzten 15 Minuten.
