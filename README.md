<p align="center">
  <img src="docs/banner.png" alt="Focus Guard – Handy weg. Weiter lernen." width="100%">
</p>

<p align="center">
  <a href="https://github.com/KimJongUnNK/FocusGuard/releases/latest/download/FocusGuard.exe">
    <img src="https://img.shields.io/badge/Windows-FocusGuard.exe-FF2D3D?style=for-the-badge&logo=windows&logoColor=white" alt="Download für Windows">
  </a>
  &nbsp;
  <a href="https://github.com/KimJongUnNK/FocusGuard/releases/latest/download/FocusGuard.dmg">
    <img src="https://img.shields.io/badge/Mac-FocusGuard.dmg-FF2D3D?style=for-the-badge&logo=apple&logoColor=white" alt="Download für Mac">
  </a>
  &nbsp;
  <a href="https://kimjongunnk.github.io/FocusGuard/app/">
    <img src="https://img.shields.io/badge/iPhone_%26_iPad-Web--App-EDEBE6?style=for-the-badge&logo=safari&logoColor=black" alt="Web-App für iPhone und iPad">
  </a>
  <br>
  <sub>Windows 10 / 11 (64 Bit) · macOS 11 oder neuer (Apple Silicon und Intel) · iPhone, iPad, Android und jeder Browser als Web-App · kostenlos</sub>
  <br>
  <sub><a href="https://kimjongunnk.github.io/FocusGuard/">kimjongunnk.github.io/FocusGuard</a></sub>
</p>

---

**Ein Knopf. Draufdrücken. Lernen.**

Focus Guard sperrt YouTube, Instagram, TikTok & Co. und Apps wie WhatsApp für die Zeit, die du einstellst. Die Webcam passt auf:
nimmst du das Handy in die Hand, wird der Bildschirm rot und eine Sirene geht los. Wer eine gesperrte Seite öffnet, sieht nur:

<p align="center"><img src="docs/sperrseite.png" alt="Sperrseite: NEIN, NOCH NICHT! WEITER LERNEN!" width="720"></p>

Alles bleibt auf deinem Laptop. Kamerabilder werden weder gespeichert noch irgendwohin geschickt.

## Installieren in 3 Schritten (Windows)

Mac? Weiter unten: [Installieren auf dem Mac](#installieren-auf-dem-mac).

**1. Herunterladen.** Auf den roten **Windows**-Knopf oben klicken. Die Datei `FocusGuard.exe` landet in deinem Download-Ordner.

**2. Starten.** Doppelklick auf `FocusGuard.exe`.

**3. „Trotzdem ausführen“ und einmal „Ja“.**

| Windows fragt … | Du klickst … | Warum? |
|---|---|---|
| „Der Computer wurde durch Windows geschützt“ | **Weitere Informationen** → **Trotzdem ausführen** | Die App ist neu und nicht kostenpflichtig signiert. Kommt nur beim ersten Mal. |
| „Möchten Sie zulassen, dass diese App Änderungen vornimmt?“ | **Ja** | Ohne Admin-Rechte kann die App keine Seiten sperren. Nur beim ersten Start, danach startet Focus Guard ohne Nachfrage. |

Fertig. Focus Guard installiert sich dabei selbst wie jede normale App:

- Programm nach `C:\Programme\Focus Guard`
- **Focus Guard** im Startmenü und auf dem Desktop
- Eintrag unter **Einstellungen → Apps** (dort auch deinstallierbar)

Die heruntergeladene Datei brauchst du danach nicht mehr, du kannst sie löschen. Ab jetzt startest du Focus Guard übers Startmenü
oder den Desktop. Updates holt die App selbst (Knopf oben).

## iPhone & iPad (Web-App)

[**Focus Guard Web**](https://kimjongunnk.github.io/FocusGuard/app/) in Safari öffnen → **Teilen** → **Zum Home-Bildschirm**. Läuft dann wie eine App,
auch offline. Drin: Timer bis 24 h, Lernen/Schneiden, Pause, Notausstieg, Fertig-Töne, Statistik und der **Handy-Modus** (Bildschirm bleibt an,
jedes Verlassen der App im Fokus wird gezählt). Seiten und Apps sperren kann eine Web-App auf iOS nicht, das erlaubt Apple nur echten Apps;
dafür iOS-Fokus und Bildschirmzeit nutzen. Daten bleiben auf dem Gerät.

## Installieren auf dem Mac

**1. Herunterladen.** Auf den roten **Mac**-Knopf oben klicken. `FocusGuard.dmg` landet in deinen Downloads.

**2. Reinziehen.** `FocusGuard.dmg` doppelklicken, im Fenster **Focus Guard** auf **Programme** ziehen. Fertig installiert.

**3. Das erste Öffnen.** Focus Guard ist kostenlos und nicht bei Apple registriert. Darum blockt macOS beim ersten Mal:

| macOS sagt … | Du machst … |
|---|---|
| „Focus Guard kann nicht geöffnet werden, da Apple darin nicht nach Schadsoftware suchen kann“ | **macOS 15 und neuer:** Fertig klicken, dann **Systemeinstellungen → Datenschutz & Sicherheit**, ganz unten bei Focus Guard **Dennoch öffnen** → Passwort. **macOS 14 und älter:** im Programme-Ordner **Rechtsklick** auf Focus Guard → **Öffnen** → **Öffnen**. |
| „Focus Guard“ ist beschädigt und kann nicht geöffnet werden | Programm **Terminal** öffnen, diese Zeile reinkopieren, Enter, Passwort: <br>`sudo xattr -dr com.apple.quarantine "/Applications/Focus Guard.app"` |

Das ist nur einmal nötig. Updates holt Focus Guard danach selbst, ohne Warnung.

**Beim ersten Play** fragt Focus Guard einmal nach deinem **Mac-Passwort**: Eine Mac-App darf Seiten nicht einfach so sperren, dafür richtet
Focus Guard einen kleinen Helfer ein. Danach nie wieder. Und macOS fragt, ob Focus Guard die **Kamera** benutzen darf: **Erlauben**.

Für YouTube & Co. (https) bietet Focus Guard beim ersten Play an, die Sperrseite einzurichten: **Einrichten** → Mac-Passwort.
Sonst zeigt der Browser bei gesperrten Seiten nur „offline“ (gesperrt ist es trotzdem). Nachholen: **Gesperrt: …** → **Für https einrichten**.

Focus Guard sitzt dann oben rechts in der **Menüleiste** (Ring-Symbol, im Fokus mit Restzeit daneben). Klick drauf: Fenster, Fokus,
Pause, Statistik, Updates, Beenden und Deinstallieren.

## So geht's

<table>
<tr>
<td width="33%" align="center"><img src="docs/start.png" alt="Startbildschirm" width="260"><br><b>1. Zeit wählen</b><br><sub>− / + oder 15 · 25 · 45 · 1h · 1h30 · 2h.<br>Oder die Zeit anklicken und selbst tippen: <code>50</code>, <code>1h20</code>, <code>2h</code>.</sub></td>
<td width="33%" align="center"><img src="docs/seiten.png" alt="Gesperrte Seiten" width="260"><br><b>2. Seiten & Apps festlegen</b><br><sub>„Gesperrt: … Seiten, … Apps“ anklicken. Ein Link bzw. App-Name pro Zeile. YouTube, Instagram, TikTok, WhatsApp und ZapFast sind schon drin.</sub></td>
<td width="33%" align="center"><img src="docs/fokus.png" alt="Fokus läuft" width="260"><br><b>3. Play drücken</b><br><sub>Seiten sind gesperrt, der Ring zählt runter. Musst du kurz weg: <b>Pause</b>. Wenn die Zeit um ist, ist alles automatisch wieder frei.</sub></td>
</tr>
</table>

<p align="center"><img src="docs/alarm.png" alt="Alarm: Handy weg." width="720"><br><sub>Handy in der Hand? Vollbild-Alarm mit Sirene, bis es wieder weg ist.</sub></p>

<p align="center"><img src="docs/statistik.png" alt="Statistik: Lernzeit pro Tag, Serie, Handy-Erwischungen" width="360"><br><sub><b>Statistik</b> (unten auf dem Startbildschirm): Lernzeit der letzten 7 Tage, wie viele Tage in Folge, wie oft am Handy.</sub></p>

**Wichtig:** Die Webcam muss dich sehen. Laptop so hinstellen, dass Oberkörper und Hände im Bild sind.

## Häufige Fragen

<details>
<summary><b>Ich muss wirklich früher aufhören. Was jetzt?</b></summary>

Unter dem Ring steht **Notausstieg**. Drei Schritte, damit du es dir gut überlegst:
1. Grund aufschreiben (mind. 10 Zeichen).
2. `ICH BRECHE MEINEN FOKUS AB` selbst abtippen. Einfügen geht nicht.
3. 30 Sekunden warten, dann „Fokus beenden“.
</details>

<details>
<summary><b>Der Alarm geht los, obwohl ich kein Handy habe.</b></summary>

Im roten Bild auf **Fehlalarm: merken** klicken. Das pausiert 60 s und Focus Guard lernt daraus. Geht 3-mal pro Session.
</details>

<details>
<summary><b>Welche Apps werden gesperrt und wie füge ich welche hinzu?</b></summary>

Ab Werk WhatsApp und ZapFast. Eigene Apps: **Gesperrt: …** anklicken → **Apps zum Sperren auswählen …**. Focus Guard zeigt die
installierten und gerade laufenden Programme, antippen zum An- und Abwählen, mit Suchfeld. Fehlt eins: Namen unten selbst eintragen
(z. B. `Discord`). Jede Fokus-Art (Lernen, Schneiden) hat ihre eigene Liste. Für den Mega-Fokus legst du genauso fest, welche Apps
**laufen dürfen**: **Mega** antippen → **Mega-Apps**.
</details>

<details>
<summary><b>Ich schreibe auf Papier und bekomme trotzdem Alarm.</b></summary>

Im roten Alarm auf **Fehlalarm: merken** klicken. Focus Guard merkt sich, wie das aussah (z.B. Hand mit Stift auf dem
Papier) und schlägt bei ähnlichen Bildern nicht mehr an. Ein paar Klicks am Anfang, dann ist Ruhe. Gemerkt werden nur
winzige 24×24-Merkmale, keine Fotos. Zurücksetzen: unten auf **Gesperrt: …** → **Vergessen**.
</details>

<details>
<summary><b>Woher weiß ich, dass der Fokus vorbei ist?</b></summary>

Focus Guard holt sich nach vorne, zeigt groß **FERTIG!**, spielt einen kurzen Ton (nur wenn dein Laptop nicht stumm ist)
und die Taskleiste blinkt. Seiten und Apps sind dann sofort wieder frei.
</details>

<details>
<summary><b>Kann ich das Fenster zumachen?</b></summary>

Während des Fokus wird es nur minimiert. Die Sperre läuft weiter, bis die Zeit um ist.
</details>

<details>
<summary><b>Beim Start kommt eine Frage zur „Sperrseite für https“.</b></summary>

Mit **Einrichten** siehst du bei YouTube & Co. die Nachricht „NEIN, NOCH NICHT! WEITER LERNEN!“.
Mit **Später** sind die Seiten trotzdem gesperrt, der Browser zeigt nur einen Verbindungsfehler. Beides funktioniert.
</details>

<details>
<summary><b>Was ist der Mega-Fokus?</b></summary>

Unten beim Start **Mega** antippen. Dann laufen nur noch **Claude, Brave, Spotify/SpotiFast und Focus Guard** (Brave nur mit deiner Startseite, siehe unten)
(dazu die Systemeinstellungen für WLAN und Bluetooth). Alle anderen Programme werden beim Start geschlossen, also vorher speichern.
Wer später eins öffnet, bekommt es sofort wieder zu. Focus Guard füllt den ganzen Bildschirm, mit Timer, Start-Knöpfen für die
erlaubten Apps und WLAN/Bluetooth. Schließen geht nicht; raus nur, wenn der Timer fertig ist, oder über den Notausstieg.
WLAN, Bluetooth, Ton und alles im Hintergrund laufen normal weiter (es werden nur Programme mit Fenster geschlossen).
Beim Start wird wirklich alles geschlossen, auch die erlaubten Apps: frischer Bildschirm. Öffnest du danach Brave, geht sofort
deine Startseite auf (`mega_brave_url`, ab Werk dein Fokus-Timer auf claude.ai). Unter Windows geht in Brave dann **nur diese Seite**
(Brave-Richtlinie: alles gesperrt außer claude.ai), nach dem Fokus ist Brave wieder normal. Am Mac kommt diese Sperre in Teil 2.
Im Mega-Fokus bleiben Laptop und Bildschirm wach (wie `caffeinate`), danach gelten wieder die normalen Energieeinstellungen. Deckel zu schickt ihn trotzdem schlafen.
Beim **Schneiden + Mega** ist zusätzlich **Filmora** erlaubt (samt seinen Wondershare-Hilfsprogrammen) und hat einen eigenen Start-Knopf.
Erlaubte Apps stehen in `settings.json` unter `mega_apps` (Lernen) und `mega_cut_apps` (Schneiden).
</details>

<details>
<summary><b>Kann ich den Fertig-Ton ändern?</b></summary>

Ja: **Fertig-Ton** unten auf dem Startbildschirm (oder im Tray/in der Menüleiste). Sechs Töne (Pling, Glocke, Gong, Marimba,
Fanfare, Wecker), **Aus** oder dein **eigener Ton**: **Eigene Datei …** und eine MP3, M4A, WAV, AIFF, FLAC oder OGG wählen (auch
iPhone-Klingeltöne .m4r). Danach wählst du den **Ausschnitt**: Wellenform mit hellem Fenster, auf die Stelle ziehen,
die spielen soll, Länge 5 s bis 2 Min. (ist das Lied kürzer, bis zum Ende), **Anhören** (oder Leertaste), **Übernehmen**. Vorgeschlagen wird der lauteste Teil (meist der Refrain).
Später ändern: **Ausschnitt ändern …**. Klick = anhören. Dazu wie lange: einmal, 5 s, 10 s,
30 s, 1 Min. oder bis du klickst. Das Fertig-Fenster wegklicken macht ihn sofort aus. In der Web-App geht der eigene Ton genauso
(MP3, M4A, WAV, AIFF in Safari), er bleibt nur auf deinem Gerät.
</details>

<details>
<summary><b>Wo ist die Uhr unten rechts hin?</b></summary>

Im Fokus blendet Focus Guard die Uhr in der Taskleiste aus, damit du nicht ständig draufschaust. Die Restzeit siehst du
im Fenster. Nach dem Fokus ist sie wieder da, genau wie vorher eingestellt (auch nach einem Absturz beim nächsten Start
und beim Deinstallieren). Abschalten: Rechtsklick aufs Tray-Symbol → **Uhr im Fokus ausblenden**.
Windows 11 ab 22H2 über die Einstellung „Uhrzeit und Datum im Infobereich anzeigen“, Windows 10 direkt an der Taskleiste.
</details>

<details>
<summary><b>Muss die Kamera an sein?</b></summary>

Nein. Oben links auf **Kamera: …** klicken → Handy-Erkennung **Aus**, oder im Tray/in der Menüleiste
**Handy-Erkennung (Kamera)** abhaken. Dann sperrt der Fokus nur Seiten und Apps, das Handy wird nicht überwacht.
Einschalten geht jederzeit, auch mitten im Fokus. Ausschalten gilt erst ab dem nächsten Fokus, sonst wäre es ein Schlupfloch.
</details>

<details>
<summary><b>„Fokus ohne Kamera“</b></summary>

Die Kamera war beim Start nicht da. Der Fokus läuft trotzdem, nur ohne Handy-Erkennung.
Webcam angeschlossen? Unter **Einstellungen → Datenschutz (und Sicherheit) → Kamera** muss der Zugriff für Desktop-Apps erlaubt sein.
Und keine andere App (Zoom, Teams …) darf die Kamera gerade benutzen.
</details>

<details>
<summary><b>Ich habe mehrere Kameras. Wie wähle ich die richtige?</b></summary>

Oben links auf dem Startbildschirm steht, welche Kamera aufpasst (z. B. „Kamera: FaceTime HD-Kamera“). Draufklicken, die
richtige wählen, **Übernehmen**. Externe Webcams und am Mac auch die iPhone-Kamera (Continuity-Kamera) tauchen dort auf.
Die Kamera muss dich und deine Hände sehen.
</details>

<details>
<summary><b>Wo ist Focus Guard, wenn ich das Fenster schließe?</b></summary>

Windows: unten rechts im Infobereich der Taskleiste (ggf. hinter dem Pfeil **^**). Mac: oben rechts in der Menüleiste. Focus Guard läuft dort weiter, ein laufender Fokus
natürlich auch. **Klick** aufs Symbol öffnet das Fenster, **Rechtsklick** zeigt das Menü: Fokus starten, Pause, Statistik,
gesperrte Seiten & Apps, nach Updates suchen, Beenden. Beenden geht erst, wenn kein Fokus läuft.
Tipp: Symbol aus dem Pfeil-Menü in die Taskleiste ziehen, dann ist es immer sichtbar.
</details>

<details>
<summary><b>Wo sehe ich, wie viel ich gelernt habe?</b></summary>

Auf dem Startbildschirm unten auf **Statistik**. Dort steht die Lernzeit der letzten 7 Tage (pro Tag als Balken, Pausen
zählen nicht mit), der Vergleich zur Woche davor, wie viele Tage du in Folge gelernt hast (ab 5 Minuten zählt ein Tag),
wie viele Sessions du durchgezogen hast und wie oft du am Handy erwischt wurdest. Alles bleibt auf deinem Laptop.
</details>

<details>
<summary><b>Zeitplan: tagsüber automatisch gesperrt</b></summary>

Focus Guard startet mit dem Computer (still im Tray bzw. in der Menüleiste) und sperrt täglich von **9 bis 21 Uhr** die Seiten
der **Lernen**-Liste, auch ohne gestarteten Fokus. Brauchst du eine Seite wirklich, schreib auf der Sperrseite in ein paar Worten
warum: dann ist genau diese Seite **20 Minuten** frei, danach wieder zu, und es braucht einen neuen Grund. Die Gründe stehen in der
Statistik. Während eines Fokus gibt es keine Freigabe.

Der Zeitplan gilt, solange **Lernen** gewählt ist. Uhrzeiten ändern oder ausschalten: **Gesperrt: …** → **Zeitplan**. Das geht nur
außerhalb der Zeit; solange er läuft, ist die Liste gesperrt. Mit dem Computer starten lässt sich im Tray-Menü abschalten.
</details>

<details>
<summary><b>Lernen oder Schneiden: was ist der Unterschied?</b></summary>

Über dem Zeitwähler schaltest du die Fokus-Art um. **Lernen** sperrt alles wie gehabt. **Schneiden** sperrt nur Ablenkung:
Netflix, YouTube, Instagram, TikTok, X, Facebook, Snapchat, Reddit, Twitch, Prime Video, Disney+ & Co. Recherche, Cloud und
Stock-Seiten bleiben offen. Jede Fokus-Art hat ihre eigene Liste (anklicken: **Gesperrt: …**). Die Statistik zeigt, wie viel
du diese Woche gelernt und wie viel du geschnitten hast.
</details>

<details>
<summary><b>Ich muss aufs Klo. Läuft die Zeit weiter?</b></summary>

Nein, wenn du **Pause** drückst (oder Leertaste). Der Timer steht, die Kamera ist aus. Seiten und Apps bleiben trotzdem
gesperrt, die Pause ist also kein Schlupfloch. Weiter geht's mit **Weiter lernen** oder Klick auf den Ring.
Eine Pause dauert höchstens 15 Minuten, danach läuft der Timer von selbst weiter und es gibt einen kurzen Ton.
Die Pausenzeit hängt sich hinten an, du lernst also trotzdem die volle Zeit.
</details>

<details>
<summary><b>„Focus Guard läuft bereits (schau im Tray nach)“</b></summary>

Das ist die ganz alte Version (vor 2.0), die noch unsichtbar im Hintergrund läuft. Unten rechts auf den Pfeil **^** klicken,
Rechtsklick aufs Focus-Guard-Symbol → **Beenden** (oder Task-Manager → FocusGuard → Task beenden). Danach die neue Version starten.
</details>

<details>
<summary><b>Eine Seite ist nach dem Fokus immer noch gesperrt.</b></summary>

Browser einmal neu laden oder neu starten. Hilft das nicht: Windows-Taste, `cmd` tippen, **Als Administrator ausführen**, dann
`"C:\Program Files\Focus Guard\FocusGuard.exe" --cleanup` eingeben. Das entfernt jede Sperre sofort.
</details>

<details>
<summary><b>Wie werde ich die App wieder los?</b></summary>

Wie jede App: **Einstellungen → Apps → Installierte Apps → Focus Guard → ⋯ → Deinstallieren**. Das entfernt Programm,
Verknüpfungen, Seiten-Sperre und Zertifikat. Am Ende fragt Focus Guard, ob auch Statistik und Einstellungen weg sollen.
Während einer laufenden Fokus-Session geht das nicht, sonst wäre es ein Notausgang ohne Hürde.
</details>

---

## Für Neugierige: Technik & Details

### Sperrseite bei https (einmal einrichten)

YouTube, Instagram & Co. laufen über https. Ein Browser zeigt dort nur dann die Sperrseite, wenn er einem Zertifikat
vertraut. Ohne Einrichtung ist die Seite **trotzdem gesperrt**, du siehst nur „Verbindung abgelehnt“ statt der Nachricht.

Die App fragt beim ersten Start einmal. Später: **Gesperrt → Für https einrichten** (danach **Testen**).

- Das Zertifikat hat eine *Name Constraint*: gültig **nur** für die Domains deiner Liste. Für Banking, Google usw. wertlos.
  Ein Test beweist das: ein google.com-Zertifikat derselben CA wird abgelehnt.
- Der Schlüssel der Zertifizierungsstelle existiert nur im Speicher und wird sofort verworfen.
- Ändert sich die Liste, wird neu ausgestellt. Gültigkeit 1 Jahr, Erneuerung automatisch.
- Entfernen: **Gesperrt → Zertifikat entfernen**. Gelöscht wird über den Fingerabdruck, nie über den Namen.
- Chrome und Edge nutzen den Windows-Speicher. **Firefox**: in `about:config` `security.enterprise_roots.enabled` auf `true`.

### So erkennt es das Handy

Zwei kleine Modelle (OpenCV Model Zoo, Apache-2.0), eingebettet in die exe und mit [tract](https://github.com/sonos/tract)
(reines Rust) auf der CPU gerechnet, je nach Laptop 3 bis 5 Bilder pro Sekunde:

1. **YOLOX** sucht ein Handy.
2. **MediaPipe-Handflächen** sucht eine Hand daneben. Nur wenn sie die Entscheidung ändern kann.

Alarm, wenn das Handy (Score ≥ 0,40) eine Hand direkt daneben hat, oder eindeutig ist (Score ≥ 0,50), und zwar
**4 Sekunden am Stück**. Vorbei ist es nach 1,5 s ohne Handy. Kurze Aussetzer (bis 1,2 s) werden überbrückt.

Gemessen pro Einzelbild auf 349 Fotos (State-Farm-Datensatz, nicht im Repo):

| | bis 2.10 | ab 2.11 |
|---|---|---|
| Tippen am Handy | 60 von 84 | 58 von 84 |
| Handy am Ohr | 5 von 24 | 3 von 24 |
| Fehlalarm: Trinken aus Flasche/Becher | 10 von 72 | 5 von 72 |
| Fehlalarm: sonst (Hand im Gesicht, Haare, Radio …) | 4 von 169 | 1 von 169 |

Flasche und Handy sehen für das Modell fast gleich aus. Den Rest erledigen die 4 Sekunden: ein Schluck ist vorbei,
bevor der Alarm kommt. Wer länger am Handy hängt, wird trotzdem erwischt, weil das Handy dann über viele Bilder hinweg
gesehen wird. Bleibt trotzdem ein Fehlalarm: **Fehlalarm**-Knopf drücken, Focus Guard merkt sich das Ding.

#### Grenzen, ehrlich
- **Die Kamera muss das Handy sehen.** Im Schoß oder unter dem Tisch sieht sie nichts. Webcam so ausrichten,
  dass Oberkörper und Hände im Bild sind.
- Telefonieren (Handy am Ohr) wird schlecht erkannt. Tippen und Scrollen gut.
- Schlechtes Licht senkt die Trefferquote.
- Feinjustieren in `settings.json`: `phone_score` (niedriger = empfindlicher), `grace_seconds`, `require_hand`.
- **Die echte Webcam unter Windows ist nicht automatisch testbar.** Teste es einmal mit deinem Handy.

### Wie die Sperre funktioniert, und wo sie leckt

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

### Daten

`%APPDATA%\FocusGuard`: `settings.json`, `stats.json` (Sessions inkl. Pausen, Handy-Erwischungen, Fehlalarme, Notausstiege),
`session.json` (nur während des Fokus), `blockpage\`, `selftest.log`, `crash.log` (nur nach einem Absturz).

### Kommandozeile

```
FocusGuard.exe --selftest   Prüft Modelle, Sperre, Sperrseite inkl. TLS, Oberfläche. Ergebnis in selftest.log
FocusGuard.exe --cleanup    Sperre + https-Zertifikat entfernen, Session löschen
FocusGuard.exe --install    Nur installieren (Programme, Startmenü, Desktop, Apps-Liste), nicht starten
FocusGuard.exe --uninstall  Alles entfernen (--quiet: ohne Fragen, --purge: auch Daten löschen)
FocusGuard.exe --portable   Ohne Installation direkt starten (z. B. vom USB-Stick)
FocusGuard.exe --version
```

Mac: dieselben Schalter (außer `--install`/`--portable`) über `"/Applications/Focus Guard.app/Contents/MacOS/FocusGuard" --cleanup`.

### Mac: der Sperr-Helfer

Eine Mac-App läuft nie als Administrator, `/etc/hosts` gehört aber root. Beim ersten Play richtet Focus Guard deshalb (mit deinem Passwort)
einen Helfer ein: eine Kopie der App-Datei unter `/Library/PrivilegedHelperTools/de.focusguard.hosts` (gehört root) und eine
sudoers-Regel `/etc/sudoers.d/focusguard`, nach der nur genau diese Datei ohne Passwort als root laufen darf. Der Helfer kann nur
den Focus-Guard-Block in `/etc/hosts` setzen oder entfernen und prüft die Domains selbst. **Deinstallieren** im Menüleisten-Menü
entfernt Helfer und Regel wieder (Passwort) und legt die App in den Papierkorb. Kamera: AVFoundation, Erlaubnis über die
macOS-Datenschutz-Einstellungen. Daten: `~/Library/Application Support/FocusGuard`.

### Entwicklung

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
