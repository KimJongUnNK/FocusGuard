# Focus Guard

Ein runder Knopf. Draufdrücken: Seiten gesperrt, Kamera wacht, Timer läuft.
Handy in der Hand → roter Vollbild-Alarm + Sirene. Gesperrte Seiten zeigen:
**NEIN, NOCH NICHT! WEITER LERNEN!**

Eine einzige `FocusGuard.exe`, geschrieben in Rust. Kein Installer, kein Entpacken, keine Zusatz-DLLs
(auch kein „Visual C++ Redistributable“), startet sofort. Windows 10 oder 11, 64 Bit.
Alles läuft lokal: Kamerabilder werden weder gespeichert noch gesendet.

## Installieren

1. Rechts bei **Releases** die neueste Version öffnen, **`FocusGuard.exe`** herunterladen.
2. Doppelklick. Windows fragt nach Administrator-Rechten: **Ja**. Die braucht die App, um Seiten zu sperren.

**„Der Computer wurde durch Windows geschützt“?** Die exe ist nicht kostenpflichtig signiert, darum warnt
SmartScreen. **Weitere Informationen** → **Trotzdem ausführen**. Einmalig.

Jede Änderung wird auf GitHub automatisch gebaut und getestet (Unit-Tests + Selbsttest der fertigen exe auf Windows).
Nur wenn alles grün ist, entsteht ein Release.

## Bedienung

| Was | Wie |
|---|---|
| Fokus starten | Auf den Knopf klicken (oder Enter / Leertaste) |
| Dauer einstellen | **−** / **+** (5-Min.-Schritte), Schnellwahl 15 · 25 · 45 · 1h · 1h30 · 2h, Mausrad / Pfeiltasten, oder **die Zeit anklicken und selbst tippen**: `50`, `1:15`, `2h`, `1h30`, `1,5 h`, Enter. 1 Min. bis 8 Std. |
| Seiten eintragen | **Gesperrte Seiten (n)** unter dem Knopf. Ein Link pro Zeile, ganze URLs gehen auch |
| Notausstieg | Roter Link unter dem Ring, nur im Fokus. Drei Schritte, siehe unten |

Während des Fokus sind Liste und Einstellungen gesperrt. Fenster schließen beendet nicht, es minimiert nur.

### Notausstieg, 3 Schritte
1. Grund aufschreiben (mind. 10 Zeichen).
2. `ICH BRECHE MEINEN FOKUS AB` selbst tippen. Einfügen geht nicht.
3. 30 Sekunden warten, dann „Fokus beenden“.

Jeder Notausstieg landet mit Grund in `stats.json`.

### Fehlalarm-Pause
Im roten Vollbild gibt es „Fehlalarm: 60 s Pause“. Max. 3 pro Session, sonst wäre es ein Schlupfloch.

## Sperrseite bei https (einmal einrichten)

YouTube, Instagram & Co. laufen über https. Ein Browser zeigt dort nur dann die Sperrseite, wenn er einem Zertifikat
vertraut. Ohne Einrichtung ist die Seite **trotzdem gesperrt**, du siehst nur „Verbindung abgelehnt“ statt der Nachricht.

Die App fragt beim ersten Start einmal. Später: **Gesperrte Seiten → Für https einrichten** (danach **Testen**).

- Das Zertifikat hat eine *Name Constraint*: gültig **nur** für die Domains deiner Liste. Für Banking, Google usw. wertlos.
  Ein Test beweist das: ein google.com-Zertifikat derselben CA wird abgelehnt.
- Der Schlüssel der Zertifizierungsstelle existiert nur im Speicher und wird sofort verworfen.
- Ändert sich die Liste, wird neu ausgestellt. Gültigkeit 1 Jahr, Erneuerung automatisch.
- Entfernen: **Gesperrte Seiten → Zertifikat entfernen**. Gelöscht wird über den Fingerabdruck, nie über den Namen.
- Chrome und Edge nutzen den Windows-Speicher. **Firefox**: in `about:config` `security.enterprise_roots.enabled` auf `true`.

## So erkennt es das Handy

Zwei kleine Modelle (OpenCV Model Zoo, Apache-2.0), eingebettet in die exe und mit [tract](https://github.com/sonos/tract)
(reines Rust) auf der CPU gerechnet, je nach Laptop 3 bis 5 Bilder pro Sekunde:

1. **YOLOX** sucht ein Handy.
2. **MediaPipe-Handflächen** sucht eine Hand daneben. Nur wenn sie die Entscheidung ändern kann.

Alarm, wenn das Handy (Score ≥ 0,35) eine Hand direkt daneben hat, oder eindeutig ist (Score ≥ 0,50), und zwar
**2 Sekunden am Stück**. Vorbei ist es nach 1,5 s ohne Handy. Kurze Aussetzer werden überbrückt.

Gemessen auf 120 Fotos (State-Farm-Datensatz, nicht im Repo):

| | Treffer |
|---|---|
| Tippen am Handy | 20 von 24 |
| Handy am Ohr | 5 von 24 |
| Fehlalarm ohne Handy | 1 von 72 |

### Grenzen, ehrlich
- **Die Kamera muss das Handy sehen.** Im Schoß oder unter dem Tisch sieht sie nichts. Webcam so ausrichten,
  dass Oberkörper und Hände im Bild sind.
- Telefonieren (Handy am Ohr) wird schlecht erkannt. Tippen und Scrollen gut.
- Schlechtes Licht senkt die Trefferquote.
- Feinjustieren in `settings.json`: `phone_score` (niedriger = empfindlicher), `grace_seconds`, `require_hand`.
- **Die echte Webcam unter Windows ist nicht automatisch testbar.** Teste es einmal mit deinem Handy.

## Wie die Sperre funktioniert, und wo sie leckt

Die Domains kommen mit Markern in `C:\Windows\System32\drivers\etc\hosts` und zeigen auf `127.0.0.1`.
Am Ende wird der Block byte-genau entfernt, der Rest der Datei bleibt unangetastet.

- Stirbt die App (Task-Manager, Absturz), **bleibt die Sperre** bis zum Ablauf. Beim nächsten Start läuft die
  Session weiter oder wird aufgeräumt.
- **Notfall-Aufräumen:** `FocusGuard.exe --cleanup` (entfernt Sperre und Zertifikat). Oder die Zeilen zwischen
  `# >>> FOCUSGUARD BEGIN` und `# <<< FOCUSGUARD END <<<` in der Hosts-Datei von Hand löschen.
- Wer Admin ist, kann die Hosts-Datei selbst ändern. Das ist ein Werkzeug für Selbstdisziplin, keine Kindersicherung.
- Browser mit eigenem DNS-over-HTTPS umgehen die Hosts-Datei: dort „Sicheres DNS“ ausschalten.
- Schon offene Tabs laufen evtl. kurz weiter. Neu laden.
- Apps (Instagram-App usw.) sperrt das nicht, nur Websites.

## Daten

`%APPDATA%\FocusGuard`: `settings.json`, `stats.json` (Sessions, Handy-Erwischungen, Fehlalarme, Notausstiege),
`session.json` (nur während des Fokus), `blockpage\`, `selftest.log`, `crash.log` (nur nach einem Absturz).

## Kommandozeile

```
FocusGuard.exe --selftest   Prüft Modelle, Sperre, Sperrseite inkl. TLS, Oberfläche. Ergebnis in selftest.log
FocusGuard.exe --cleanup    Sperre + https-Zertifikat entfernen, Session löschen
FocusGuard.exe --version
```

## Entwicklung

```
cargo test                          # Unit-Tests + Selbsttest, ohne Kamera
cargo build --release               # target/release/FocusGuard.exe (unter Windows)
cargo xwin build --release --target x86_64-pc-windows-msvc   # von Linux aus
```

`.cargo/config.toml` linkt die C-Laufzeit statisch, die CI prüft, dass die exe keine Laufzeit-DLLs verlangt.
Das Fenster startet mit wgpu (DirectX 12/Vulkan) und fällt bei Grafikproblemen automatisch auf OpenGL zurück.

Aufbau (`src/`): `detector` (Modelle), `tracker` (Entprellung), `camera` (Media Foundation), `blocker` (Hosts-Datei),
`blockpage` (Sperrseite http/https), `certs` (Zertifikat), `session` (Timer-Lock, übersteht Abstürze),
`controller` (verbindet alles), `ui/` (egui), `selftest`.

Nur im Entwickler-Build: `FOCUSGUARD_FAKE_CAMERA=foto.jpg` ersetzt die Kamera durch ein Foto.
