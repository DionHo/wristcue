//! UI texts: English in the code, German when the system language is German. A small
//! table instead of a localisation framework, for a dozen screens' worth of strings.

use std::collections::HashMap;
use std::sync::OnceLock;

fn german() -> Option<&'static HashMap<&'static str, &'static str>> {
    static TABLE: OnceLock<Option<HashMap<&'static str, &'static str>>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let wanted = std::env::var("SLIDECUE_LANG").ok().or_else(sys_locale::get_locale).unwrap_or_default();
            wanted.to_lowercase().starts_with("de").then(|| GERMAN.iter().copied().collect())
        })
        .as_ref()
}

/// The text for `en` in the UI language.
pub fn tr(en: &'static str) -> &'static str {
    german().and_then(|t| t.get(en).copied()).unwrap_or(en)
}

/// Like `tr`, with each `{}` replaced by the next argument.
pub fn trf(en: &'static str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut parts = tr(en).split("{}");
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for (i, part) in parts.enumerate() {
        out.push_str(args.get(i).copied().unwrap_or(""));
        out.push_str(part);
    }
    out
}

const GERMAN: &[(&str, &str)] = &[
    ("Ready – waiting for the watch", "Bereit – wartet auf die Watch"),
    ("Connected with {}", "Verbunden mit {}"),
    ("Starting Bluetooth …", "Bluetooth startet …"),
    ("Not ready", "Nicht bereit"),
    ("The watch cannot find this PC.", "Die Watch kann diesen PC nicht finden."),
    ("Bluetooth ready · keys: {}", "Bluetooth bereit · Tasten: {}"),
    ("Input: {}", "Eingabe: {}"),
    ("PAIRED WATCHES", "GEKOPPELTE WATCHES"),
    ("No watch paired yet.", "Noch keine Watch gekoppelt."),
    ("connected", "verbunden"),
    ("last seen {}", "zuletzt {}"),
    ("Unpair", "Entkoppeln"),
    ("Really unpair?", "Wirklich entkoppeln?"),
    ("Yes", "Ja"),
    ("No", "Nein"),
    ("Pair watch …", "Watch koppeln …"),
    ("Pair watch", "Watch koppeln"),
    ("Pairing open · {}", "Kopplung offen · {}"),
    ("On the watch: open Slidecue › Pair computer › {}", "Auf der Watch: Slidecue öffnen › PC koppeln › {}"),
    ("Waiting for the watch …", "Wartet auf die Watch …"),
    ("Watch found: {}", "Watch gefunden: {}"),
    ("Enter the code from the watch", "Code von der Watch eingeben"),
    ("6-digit code", "6-stelliger Code"),
    ("{} attempts left", "Noch {} Versuche"),
    ("Wrong code – {} attempts left", "Code stimmt nicht – noch {} Versuche"),
    ("Pair", "Koppeln"),
    ("Cancel", "Abbrechen"),
    ("Paired with {}", "Gekoppelt mit {}"),
    ("Close", "Schließen"),
    ("The code was wrong three times. Pairing cancelled; start again on the watch.", "Code dreimal falsch. Kopplung abgebrochen – auf der Watch neu starten."),
    ("Pairing timed out.", "Die Zeit für die Kopplung ist abgelaufen."),
    ("The watch disconnected.", "Die Watch hat die Verbindung getrennt."),
    ("The watch's answer did not check out.", "Die Antwort der Watch war nicht stimmig."),
    ("The key could not be stored.", "Der Schlüssel konnte nicht gespeichert werden."),
    ("Try again", "Erneut versuchen"),
    (
        "The code only works for this pairing. It shows that watch and PC agreed on the same key and nobody sits in between.",
        "Der Code gilt nur für diese Kopplung. Er zeigt, dass Watch und PC denselben Schlüssel ausgehandelt haben und niemand dazwischen sitzt.",
    ),
    ("RECENT ACTIVITY", "LETZTE AKTIONEN"),
    ("SETTINGS", "EINSTELLUNGEN"),
    ("Name for the watch", "Name für die Watch"),
    ("Keys", "Tasten"),
    ("Page Down / Page Up", "Bild ab / Bild auf"),
    ("Right / Left arrow", "Pfeil rechts / links"),
    ("Pointer speed", "Mausgeschwindigkeit"),
    ("Smooth pointer", "Zeiger glätten"),
    (
        "Spreads the movement from the watch evenly; the pointer follows about 60 ms later.",
        "Verteilt die Bewegung von der Uhr gleichmäßig; der Zeiger folgt etwa 60 ms später.",
    ),
    ("Start with Windows", "Mit Windows starten"),
    ("Start at login", "Beim Anmelden starten"),
    ("Keep running in the tray when closed", "Beim Schließen im Tray weiterlaufen"),
    ("Debug log", "Debug-Protokoll"),
    ("Show file", "Datei zeigen"),
    (
        "Records every Bluetooth event with the time, to find out why a link drops. The watch adds its own lines from its next connection.",
        "Schreibt jedes Bluetooth-Ereignis mit Uhrzeit mit, um Verbindungsabbrüche zu finden. Die Watch ergänzt ab ihrer nächsten Verbindung eigene Zeilen.",
    ),
    ("Could not open the debug log file", "Die Debug-Protokolldatei ließ sich nicht öffnen"),
    ("This Bluetooth adapter does not support the peripheral role.", "Dieser Bluetooth-Adapter unterstützt keine Peripheral-Rolle."),
    (
        "Windows reports that the adapter cannot advertise as a Bluetooth LE peripheral. A USB Bluetooth 5 adapter can help; restart Slidecue afterwards.",
        "Windows meldet, dass der Adapter nicht als BLE-Peripheral werben kann. Ein USB-Bluetooth-Stick mit Bluetooth 5 kann helfen; danach Slidecue neu starten.",
    ),
    ("No Bluetooth adapter found.", "Kein Bluetooth-Adapter gefunden."),
    ("This Bluetooth adapter does not support Bluetooth LE.", "Dieser Bluetooth-Adapter unterstützt kein Bluetooth LE."),
    ("Bluetooth is switched off. Switch it on in the settings.", "Bluetooth ist ausgeschaltet. In den Einstellungen einschalten."),
    ("Bluetooth advertising is blocked by policy on this PC. Ask your IT.", "Bluetooth-Werbung ist auf diesem PC per Richtlinie gesperrt. Bitte die IT fragen."),
    ("The Bluetooth service (bluetoothd) is not running.", "Der Bluetooth-Dienst (bluetoothd) läuft nicht."),
    ("Bluetooth error: {}", "Bluetooth-Fehler: {}"),
    (
        "Windows keeps stopping the Bluetooth advertising – Slidecue keeps trying.",
        "Windows bricht die Bluetooth-Werbung immer wieder ab – Slidecue versucht es weiter.",
    ),
    (
        "Known with some adapter drivers. Often helps: switch Bluetooth off and on, update the Bluetooth driver (Intel adapters), or restart the PC.",
        "Bekannt bei manchen Adapter-Treibern. Oft hilft: Bluetooth aus- und wieder einschalten, den Bluetooth-Treiber aktualisieren (Intel-Adapter) oder den PC neu starten.",
    ),
    (
        "Target window runs as administrator – key presses are blocked. Start the presentation without admin rights.",
        "Zielfenster läuft als Administrator – Tastendrücke werden blockiert. Präsentation ohne Adminrechte starten.",
    ),
    ("Portal permission missing – keys not allowed under Wayland.", "Portal-Freigabe fehlt – Tasten unter Wayland nicht erlaubt."),
    (
        "Ubuntu asks once whether Slidecue may send input. The permission is remembered afterwards.",
        "Ubuntu fragt einmal, ob Slidecue Eingaben senden darf. Die Freigabe bleibt danach gespeichert.",
    ),
    ("This session cannot send key presses: {}", "Diese Sitzung kann keine Tastendrücke senden: {}"),
    ("Sending input failed: {}", "Senden der Eingabe fehlgeschlagen: {}"),
    ("No keyring available – keys are kept in a protected file.", "Kein Schlüsselbund verfügbar – Schlüssel liegen in einer geschützten Datei."),
    ("Check again", "Erneut prüfen"),
    ("Copy details", "Details kopieren"),
    ("Request permission", "Freigabe anfragen"),
    ("Open Slidecue", "Slidecue öffnen"),
    ("Quit", "Beenden"),
    ("Slidecue – connected", "Slidecue – verbunden"),
    ("Slidecue – waiting for the watch", "Slidecue – wartet auf die Watch"),
    ("Slidecue – problem", "Slidecue – Problem"),
    ("Next", "Weiter"),
    ("Bluetooth ready", "Bluetooth bereit"),
    ("{} connected", "{} verbunden"),
    ("A watch this PC doesn't know tried to connect", "Eine Watch, die dieser PC nicht kennt, wollte sich verbinden"),
    ("Previous", "Zurück"),
    ("Right click", "Rechtsklick"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_survive_translation() {
        for (en, de) in GERMAN {
            assert_eq!(en.matches("{}").count(), de.matches("{}").count(), "{en}");
        }
        assert!(trf("Connected with {}", &["X"]).contains('X'));
    }
}
