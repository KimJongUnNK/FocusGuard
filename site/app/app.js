// Focus Guard Web: Oberfläche. Die Regeln stehen in logic.js (getestet), hier nur Anzeige, Speicher und Browser-APIs.
import * as L from "./logic.js";

const $ = (id) => document.getElementById(id);
const now = () => Date.now() / 1000;
const PROFILE = { lernen: "Lernen", schneiden: "Schneiden" };
const RING_C = 2 * Math.PI * 88;

// ---------- Speicher (nur dieses Gerät) ----------

const store = {
  get(k) {
    try {
      return JSON.parse(localStorage.getItem(k));
    } catch {
      return null;
    }
  },
  set(k, v) {
    try {
      if (v == null) localStorage.removeItem(k);
      else localStorage.setItem(k, JSON.stringify(v));
    } catch {
      /* privater Modus / voll: läuft trotzdem, nur ohne Speichern */
    }
  },
};

let settings = L.sanitizeSettings(store.get("fg.settings"));
let session = L.sanitizeSession(store.get("fg.session"));
let records = (Array.isArray(store.get("fg.records")) ? store.get("fg.records") : []).filter(
  (r) => r && Number.isFinite(r.start) && Number.isFinite(r.end) && Number.isFinite(r.paused),
);

const saveSettings = () => store.set("fg.settings", settings);
const saveSession = () => store.set("fg.session", session);
const saveRecords = () => store.set("fg.records", records.slice(-2000));

// Ein anderer Tab hat etwas geändert: übernehmen
window.addEventListener("storage", (e) => {
  if (e.key === "fg.session") session = L.sanitizeSession(store.get("fg.session"));
  if (e.key === "fg.settings") settings = L.sanitizeSettings(store.get("fg.settings"));
  if (e.key === "fg.records") records = Array.isArray(store.get("fg.records")) ? store.get("fg.records") : records;
  render();
});

// ---------- Ton (Web Audio, gleiche Töne wie die App) ----------

let audio = null;
const buffers = {};
let playing = null;
let stopTimer = 0;
let chimeUntilClick = false;

function ensureAudio() {
  if (!audio) {
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return null;
    audio = new AC();
    loadCustom(); // eigenen Ton schon bereitlegen, damit er am Ende sofort spielt
  }
  if (audio.state !== "running") audio.resume().catch(() => {});
  return audio;
}

// ---------- Eigener Ton (Datei auf diesem Gerät, im IndexedDB-Speicher) ----------

let customBuf = null;
/** Vorschau im Ausschnitt-Editor: [start, länge] statt der gespeicherten Werte */
let clipOverride = null;
const DB = "focusguard";

function idb(mode, fn) {
  return new Promise((resolve, reject) => {
    if (!("indexedDB" in window)) return reject(new Error("kein Speicher"));
    const req = indexedDB.open(DB, 1);
    req.onupgradeneeded = () => req.result.createObjectStore("dateien");
    req.onerror = () => reject(req.error);
    req.onsuccess = () => {
      const tx = req.result.transaction("dateien", mode);
      const r = fn(tx.objectStore("dateien"));
      tx.oncomplete = () => resolve(r && r.result);
      tx.onerror = () => reject(tx.error);
    };
  });
}

/** Gespeicherten eigenen Ton dekodieren (braucht den Audio-Kontext). */
async function loadCustom() {
  if (customBuf || !audio || !settings.customName) return customBuf;
  try {
    const rec = await idb("readonly", (st) => st.get("eigenerTon"));
    if (rec && rec.data) customBuf = await audio.decodeAudioData(rec.data.slice(0));
  } catch {
    customBuf = null;
  }
  return customBuf;
}

/** Datei übernehmen: prüfen (abspielbar?), speichern, als eigenen Ton setzen. */
async function takeCustom(file) {
  if (!file) return "Keine Datei.";
  if (file.size > L.CUSTOM_MAX_BYTES) return "Die Datei ist zu groß (max. 15 MB).";
  const c = ensureAudio();
  if (!c) return "Dieser Browser kann keine Töne abspielen.";
  const data = await file.arrayBuffer();
  let buf;
  try {
    buf = await c.decodeAudioData(data.slice(0));
  } catch {
    return "Diese Datei kann der Browser nicht abspielen. Geht: MP3, M4A, WAV, AIFF (AIFF nur in Safari).";
  }
  if (!buf || buf.duration < 0.1) return "Die Datei ist leer oder zu kurz.";
  try {
    await idb("readwrite", (st) => st.put({ name: file.name, type: file.type, data }, "eigenerTon"));
  } catch {
    return "Nicht gespeichert (Speicher voll oder privater Modus).";
  }
  customBuf = buf;
  settings.customName = file.name;
  // Vorschlag: lautester Teil (meist der Refrain); bleibt, auch wenn man den Editor abbricht
  settings.customLen = Math.min(20, buf.duration);
  settings.customStart = L.loudestStart(buf.getChannelData(0), buf.sampleRate, settings.customLen);
  saveSettings();
  return null;
}

function bufferFor(name) {
  if (name === "eigen") return customBuf;
  if (buffers[name]) return buffers[name];
  const s = L.soundSamples(name);
  if (!s || !audio) return null;
  const b = audio.createBuffer(1, s.length, L.RATE);
  b.getChannelData(0).set(s);
  buffers[name] = b;
  return b;
}

/** secs: 0 = einmal, -1 = bis zum Klick, sonst so viele Sekunden wiederholen */
function playSound(name, secs) {
  stopSound();
  const c = ensureAudio();
  if (!c) return;
  // eigener Ton nicht (mehr) da: lieber Pling als Stille
  const b = bufferFor(name) || (name === "eigen" ? bufferFor("pling") : null);
  if (!b) return;
  const src = c.createBufferSource();
  src.buffer = b;
  src.loop = secs !== 0;
  // Eigener Ton: der gewählte Ausschnitt; sonst ganzer Ton
  let from = 0;
  let len = Math.min(b.duration, L.CUSTOM_MAX_SECS);
  if (b === customBuf) [from, len] = L.clampClip(b.duration, clipOverride ? clipOverride[0] : settings.customStart, clipOverride ? clipOverride[1] : settings.customLen);
  if (src.loop) {
    src.loopStart = from;
    src.loopEnd = from + len;
  }
  src.connect(c.destination);
  if (src.loop) src.start(0, from);
  else src.start(0, from, len);
  src.onended = () => {
    if (playing === src) playing = null;
    if (typeof updateClipButton === "function") updateClipButton();
  };
  playing = src;
  chimeUntilClick = secs === -1;
  if (secs > 0) stopTimer = setTimeout(stopSound, secs * 1000);
}

function stopSound() {
  clearTimeout(stopTimer);
  chimeUntilClick = false;
  if (playing) {
    try {
      playing.stop();
    } catch {
      /* schon zu Ende */
    }
    playing = null;
  }
}

// ---------- Bildschirm anlassen (Handy-Modus) ----------

let wakeLock = null;

async function keepAwake(on) {
  try {
    if (on && "wakeLock" in navigator && document.visibilityState === "visible") {
      if (!wakeLock) {
        wakeLock = await navigator.wakeLock.request("screen");
        wakeLock.addEventListener("release", () => {
          wakeLock = null;
        });
      }
    } else if (!on && wakeLock) {
      const w = wakeLock;
      wakeLock = null;
      await w.release();
    }
  } catch {
    /* nicht erlaubt (Stromsparmodus) oder nicht unterstützt: Timer läuft trotzdem */
  }
}

// ---------- Fokus ----------

function startFocus() {
  if (session) return;
  ensureAudio(); // iOS: Ton nur nach einem Tipp freigeschaltet
  session = L.startSession(now(), settings.minutes, settings.profile);
  saveSession();
  if (settings.phoneMode) {
    keepAwake(true);
    askNotify();
  }
  render();
}

// ---------- Mitteilung beim Verlassen (Handy-Modus) ----------
// Ins Dynamic Island dürfen nur echte App-Store-Apps (Live Activities). Eine Mitteilung beim Verlassen geht:
// auf iPhone/iPad nur, wenn Focus Guard auf dem Home-Bildschirm liegt (Apple-Regel), am Android-Handy immer.

let swReg = null;
const canNotify = () => "Notification" in window && "serviceWorker" in navigator;

/** Beim Start fragen (muss direkt auf einen Tipp folgen, sonst lehnt iOS ab). Nur einmal. */
function askNotify() {
  if (!canNotify() || Notification.permission !== "default") return;
  try {
    const r = Notification.requestPermission();
    if (r && r.catch) r.catch(() => {});
  } catch {
    /* alter Browser */
  }
}

function notifyLeft() {
  if (!swReg || !canNotify() || Notification.permission !== "granted" || !session) return;
  const rem = L.fmtClock(L.remaining(session, now()));
  const was = session.profile === "schneiden" ? "Schneiden" : "Lernen";
  try {
    swReg
      .showNotification("Focus Guard wartet", {
        body: `Noch ${rem} ${was}. In eine andere App gewechselt? Das zählt. Nur Bildschirm aus? Dann einfach weiter.`,
        tag: "fg-raus",
        renotify: true,
        icon: "icon-192.png",
        badge: "icon-192.png",
        data: { url: location.href },
      })
      .catch(() => {});
  } catch {
    /* nicht erlaubt */
  }
}

function clearNotify() {
  if (!swReg || !swReg.getNotifications) return;
  swReg
    .getNotifications({ tag: "fg-raus" })
    .then((ns) => ns.forEach((n) => n.close()))
    .catch(() => {});
}

function doFinish(reason, note = "") {
  if (!session) return;
  const rec = L.finish(session, now(), reason, note);
  records.push(rec);
  saveRecords();
  session = null;
  saveSession();
  keepAwake(false);
  closeDialogs();
  $("aetsch").hidden = true;
  if (reason === "timer") {
    const ov = L.overview(records, now(), offset());
    $("fertigText").textContent = L.finishText(rec, PROFILE[rec.profile], ov.streak, settings.phoneMode);
    $("fertig").hidden = false;
    $("fertigOk").focus();
    if (settings.sound !== "aus") playSound(settings.sound, settings.soundSecs);
  }
  render();
}

const offset = () => -new Date().getTimezoneOffset() * 60;

function togglePause() {
  if (!session) return;
  session = session.pausedAt != null ? L.resume(session, now()) : L.pause(session, now());
  saveSession();
  render();
}

function tick() {
  if (session) {
    const t = now();
    if (session.pausedAt != null && L.pauseLeft(session, t) === 0) {
      session = L.resume(session, t);
      saveSession();
      if (settings.sound !== "aus") {
        // kurzer Hinweis: ein langer eigener Ton läuft nicht minutenlang mitten im Fokus
        playSound(settings.sound, 0);
        stopTimer = setTimeout(stopSound, 5000);
      }
    }
    if (L.expired(session, t)) {
      doFinish("timer");
      return;
    }
  }
  render();
}

// App verlassen / zurück (Handy-Modus)
document.addEventListener("visibilitychange", () => {
  const t = now();
  if (document.visibilityState === "hidden") {
    if (session && settings.phoneMode) {
      const wasIn = session.leftAt == null && session.pausedAt == null;
      session = L.leave(session, t);
      saveSession();
      if (wasIn && session.leftAt != null) notifyLeft(); // sofort, solange die Seite noch kurz läuft
    }
    return;
  }
  clearNotify();
  if (session) {
    const wasOver = L.expired(session, t);
    const r = L.back(session, t);
    session = r.s;
    saveSession();
    if (r.secs > 0 && !wasOver) {
      const s = Math.round(r.secs);
      $("aetschText").textContent = `${s < 90 ? `${s} Sekunden` : `${Math.round(s / 60)} Minuten`} raus. Das zählt. Weiter ${session.profile === "schneiden" ? "schneiden" : "lernen"}!`;
      $("aetschBildschirm").hidden = false;
      $("aetsch").hidden = false;
      $("aetschOk").focus();
    }
    if (settings.phoneMode) keepAwake(true);
  }
  tick();
});

// ---------- Anzeige ----------

function render() {
  const main = $("app");
  const t = now();
  const s = session;
  const paused = !!(s && s.pausedAt != null);
  main.className = s ? (paused ? "fokus pause" : "fokus") : "idle";
  $("dockIdle").hidden = !!s;
  $("dockFokus").hidden = !s;

  const arc = $("arc");
  arc.style.strokeDasharray = `${RING_C}`;
  if (s) {
    const rem = L.remaining(s, t);
    const frac = Math.max(0, Math.min(1, rem / (s.plannedMin * 60)));
    arc.style.strokeDashoffset = `${RING_C * (1 - frac)}`;
    $("zeit").textContent = L.fmtClock(rem);
    $("unter").textContent = paused ? "PAUSE" : PROFILE[s.profile].toUpperCase();
    let z = "";
    if (paused) z = `Pause · noch ${L.fmtClock(L.pauseLeft(s, t))}`;
    else if (settings.phoneMode && s.leaves.length) z = `${s.leaves.length} Mal raus`;
    $("zusatz").textContent = z;
    $("ring").setAttribute("aria-label", `${PROFILE[s.profile]}: noch ${L.fmtClock(rem)}`);
    $("pauseKnopf").textContent = paused ? `Weiter ${s.profile === "schneiden" ? "schneiden" : "lernen"}` : "Pause";
    $("pauseHinweis").textContent = paused
      ? "Der Timer steht. Nach 15 Min. läuft er von selbst weiter."
      : "Klo, Wasser holen: Timer anhalten (max. 15 Min.)";
    document.title = `${L.fmtClock(rem)} · Focus Guard`;
  } else {
    arc.style.strokeDashoffset = "0";
    $("zeit").textContent = L.fmtMinutes(settings.minutes);
    $("ring").setAttribute("aria-label", `${PROFILE[settings.profile]} starten: ${L.fmtMinutes(settings.minutes)}`);
    document.title = "Focus Guard";
    if (document.activeElement !== $("dauerFeld")) $("dauerFeld").value = L.fmtMinutes(settings.minutes);
    $("minus").disabled = settings.minutes <= L.MIN_MINUTES;
    $("plus").disabled = settings.minutes >= L.MAX_MINUTES;
    for (const b of document.querySelectorAll("[data-profile]")) {
      const on = b.dataset.profile === settings.profile;
      b.classList.toggle("an", on);
      b.setAttribute("aria-checked", String(on));
    }
    for (const b of document.querySelectorAll("#presets .chip")) b.classList.toggle("an", Number(b.dataset.min) === settings.minutes);
  }
  const hc = $("handyChip");
  hc.textContent = `Handy-Modus: ${settings.phoneMode ? "an" : "aus"}`;
  hc.classList.toggle("an", settings.phoneMode);
  hc.setAttribute("aria-pressed", String(settings.phoneMode));
  hc.disabled = !!s; // im Fokus nicht abschaltbar: sonst wäre es ein Schlupfloch
}

// ---------- Bedienung ----------

function setMinutes(m) {
  settings.minutes = Math.min(L.MAX_MINUTES, Math.max(L.MIN_MINUTES, m));
  saveSettings();
  render();
}

for (const m of L.PRESETS) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "chip";
  b.dataset.min = String(m);
  b.textContent = L.fmtChip(m);
  b.addEventListener("click", () => setMinutes(m));
  $("presets").append(b);
}

$("ring").addEventListener("click", () => {
  if (!session) startFocus();
});
$("minus").addEventListener("click", () => setMinutes(L.stepMinutes(settings.minutes, false)));
$("plus").addEventListener("click", () => setMinutes(L.stepMinutes(settings.minutes, true)));
for (const b of document.querySelectorAll("[data-profile]")) {
  b.addEventListener("click", () => {
    settings.profile = b.dataset.profile;
    saveSettings();
    render();
  });
}

const feld = $("dauerFeld");
feld.addEventListener("focus", () => {
  feld.select();
  feld.classList.remove("falsch");
});
function takeField() {
  const m = L.parseMinutes(feld.value);
  if (m == null) {
    feld.classList.add("falsch");
    setTimeout(() => {
      feld.classList.remove("falsch");
      feld.value = L.fmtMinutes(settings.minutes);
    }, 900);
    return;
  }
  feld.classList.remove("falsch");
  setMinutes(m);
  feld.value = L.fmtMinutes(m);
}
feld.addEventListener("keydown", (e) => {
  e.stopPropagation(); // Enter im Feld übernimmt nur die Zeit, startet nicht den Fokus
  if (e.key === "Enter") {
    e.preventDefault();
    takeField();
    feld.blur();
  } else if (e.key === "Escape") {
    feld.value = L.fmtMinutes(settings.minutes);
    feld.blur();
  }
});
feld.addEventListener("blur", () => {
  if (L.parseMinutes(feld.value) !== settings.minutes) takeField();
});

$("handyChip").addEventListener("click", () => {
  if (session) return;
  settings.phoneMode = !settings.phoneMode;
  saveSettings();
  render();
});
$("pauseKnopf").addEventListener("click", togglePause);

// Bildschirm nur ausgeschaltet (Seitentaste): zählt nicht als raus
$("aetschBildschirm").addEventListener("click", () => {
  if (session) {
    session = L.unleave(session);
    saveSession();
  }
  $("aetsch").hidden = true;
  render();
});
$("aetschOk").addEventListener("click", () => {
  $("aetsch").hidden = true;
});
$("fertigOk").addEventListener("click", () => {
  $("fertig").hidden = true;
  stopSound();
});

// Tastatur am iPad/Laptop: Enter/Leertaste startet, Pfeile ändern die Dauer
document.addEventListener("keydown", (e) => {
  const typing = ["INPUT", "TEXTAREA"].includes(document.activeElement?.tagName) || ["INPUT", "TEXTAREA"].includes(e.target?.tagName);
  if (typing || document.querySelector("dialog[open]") || !$("fertig").hidden || !$("aetsch").hidden) return;
  if (!session && (e.key === "Enter" || e.key === " ")) {
    e.preventDefault();
    startFocus();
  } else if (session && e.key === " ") {
    e.preventDefault();
    togglePause();
  } else if (!session && (e.key === "ArrowUp" || e.key === "ArrowRight" || e.key === "+")) {
    setMinutes(L.stepMinutes(settings.minutes, true));
  } else if (!session && (e.key === "ArrowDown" || e.key === "ArrowLeft" || e.key === "-")) {
    setMinutes(L.stepMinutes(settings.minutes, false));
  }
});

// ---------- Dialoge ----------

function open(id) {
  const d = $(id);
  if (!d.open) d.showModal();
  d.scrollTop = 0; // oben anfangen, auch wenn der Fokus auf dem Knopf unten liegt
}
function closeDialogs() {
  for (const d of document.querySelectorAll("dialog[open]")) d.close();
}
for (const b of document.querySelectorAll("[data-close]")) b.addEventListener("click", () => b.closest("dialog").close());
// Tippen neben den Dialog schließt ihn (nicht beim Notausstieg mitten im Ablauf)
for (const d of document.querySelectorAll("dialog")) {
  d.addEventListener("click", (e) => {
    if (e.target === d && d.id !== "dlgNot") d.close();
  });
}

// Statistik
const fmtHM = (min) => {
  const m = Math.round(min);
  if (m < 60) return `${m} min`;
  return m % 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m / 60} h`;
};
$("statistikLink").addEventListener("click", () => {
  const o = L.overview(records, now(), offset());
  const max = Math.max(60, ...o.days.map((d) => d.minutes));
  const bars = $("stBalken");
  bars.replaceChildren(
    ...o.days.map((d) => {
      const el = document.createElement("div");
      el.className = `tag${d.today ? " heute" : ""}`;
      el.title = `${d.label}: ${fmtHM(d.minutes)}`;
      const sa = document.createElement("div");
      sa.className = "saeule";
      sa.style.height = `${Math.max(3, (d.minutes / max) * 100)}%`;
      const lb = document.createElement("span");
      lb.textContent = d.label;
      el.append(sa, lb);
      return el;
    }),
  );
  const z = [
    ["Diese Woche", fmtHM(o.weekMin)],
    ["Serie", o.streak === 1 ? "1 Tag" : `${o.streak} Tage`],
    ["Fokus-Einheiten", String(o.sessionsWeek)],
    ["Aus der App raus", String(o.leavesWeek)],
    ["Davon Schneiden", fmtHM(o.cutMinWeek)],
    ["Bester Fokus", fmtHM(o.bestMin)],
  ];
  $("stZahlen").replaceChildren(
    ...z.map(([k, v]) => {
      const w = document.createElement("div");
      const dt = document.createElement("dt");
      dt.textContent = k;
      const dd = document.createElement("dd");
      dd.textContent = v;
      w.append(dt, dd);
      return w;
    }),
  );
  open("dlgStatistik");
});

// Fertig-Ton
let tonWahl = { sound: settings.sound, secs: settings.soundSecs };
function renderTon() {
  for (const b of $("tonListe").children) {
    b.classList.toggle("an", b.dataset.sound === tonWahl.sound);
    if (b.dataset.sound === "eigen") b.hidden = !settings.customName; // erst nach dem Auswählen einer Datei
  }
  $("tonDatei").textContent = settings.customName ? "Andere Datei …" : "Eigene Datei …";
  $("tonClip").hidden = !settings.customName;
  $("tonDateiName").textContent = settings.customName ? `Eigener Ton: ${settings.customName}` : "MP3, M4A, WAV, AIFF";
  for (const b of $("tonDauer").children) {
    b.classList.toggle("an", Number(b.dataset.secs) === tonWahl.secs);
    b.disabled = tonWahl.sound === "aus";
  }
  $("tonDauer").classList.toggle("aus", tonWahl.sound === "aus");
  $("tonHinweis").textContent =
    tonWahl.sound === "aus" ? "Kein Ton. Das FERTIG kommt trotzdem." : tonWahl.secs === 0 ? "Spielt einmal." : "Wiederholt sich. „Nice“ antippen macht ihn sofort aus.";
}
for (const name of L.SOUNDS) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "chip";
  b.dataset.sound = name;
  b.textContent = L.SOUND_NAMES[name];
  b.addEventListener("click", () => {
    tonWahl.sound = name;
    if (name === "aus") stopSound();
    else playSound(name, 0);
    renderTon();
  });
  $("tonListe").append(b);
}
for (const [secs, label] of L.DURATIONS) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "chip";
  b.dataset.secs = String(secs);
  b.textContent = label;
  b.addEventListener("click", () => {
    tonWahl.secs = secs;
    renderTon();
  });
  $("tonDauer").append(b);
}
$("tonDatei").addEventListener("click", () => {
  ensureAudio(); // iOS: Ton-Freigabe direkt beim Tippen
  $("tonDateiFeld").click();
});
$("tonDateiFeld").addEventListener("change", async () => {
  const f = $("tonDateiFeld").files && $("tonDateiFeld").files[0];
  $("tonDateiFeld").value = "";
  if (!f) return;
  $("tonDateiName").textContent = "Wird geladen …";
  const err = await takeCustom(f);
  if (err) {
    $("tonDateiName").textContent = err;
    return;
  }
  tonWahl.sound = "eigen";
  renderTon();
  openClip();
});
$("tonClip").addEventListener("click", async () => {
  ensureAudio();
  await loadCustom();
  if (customBuf) openClip();
  else $("tonDateiName").textContent = "Der eigene Ton ist nicht mehr da. Bitte neu auswählen.";
});

// ---------- Ausschnitt wählen (Wellenform mit verschiebbarem Fenster) ----------

const clip = { start: 0, len: 20, peaks: [], grab: null };
const mmss = (s) => `${Math.floor(Math.max(0, s) / 60)}:${String(Math.round(Math.max(0, s)) % 60).padStart(2, "0")}`;

function openClip() {
  if (!customBuf) return;
  clip.peaks = L.peaksOf(customBuf.getChannelData(0), 120);
  [clip.start, clip.len] = L.clampClip(customBuf.duration, settings.customStart, settings.customLen);
  $("clipName").textContent = settings.customName;
  $("clipGesamt").textContent = `von ${mmss(customBuf.duration)}`;
  open("dlgClip");
  drawClip();
}

function drawClip() {
  const cv = $("clipWelle");
  const dpr = window.devicePixelRatio || 1;
  const w = cv.clientWidth, h = cv.clientHeight;
  if (!w || !customBuf) return;
  cv.width = Math.round(w * dpr);
  cv.height = Math.round(h * dpr);
  const g = cv.getContext("2d");
  g.scale(dpr, dpr);
  g.clearRect(0, 0, w, h);
  const total = customBuf.duration;
  const wa = (clip.start / total) * w, wb = ((clip.start + clip.len) / total) * w;
  const n = clip.peaks.length, bw = w / n;
  for (let i = 0; i < n; i++) {
    const x = (i + 0.5) * bw;
    const bh = Math.max(2, clip.peaks[i] * (h - 10));
    g.fillStyle = x >= wa && x <= wb ? "#edebe6" : "#3a3a38";
    g.fillRect(x - Math.max(1, bw * 0.3), (h - bh) / 2, Math.max(1.5, bw * 0.6), bh);
  }
  g.fillStyle = "rgba(237,235,230,.10)";
  g.strokeStyle = "#edebe6";
  g.lineWidth = 2;
  g.beginPath();
  if (g.roundRect) g.roundRect(wa + 1, 1, Math.max(4, wb - wa - 2), h - 2, 8);
  else g.rect(wa + 1, 1, Math.max(4, wb - wa - 2), h - 2); // ältere Safari-Versionen
  g.fill();
  g.stroke();
  $("clipVon").textContent = mmss(clip.start);
  $("clipBis").textContent = mmss(clip.start + clip.len);
  for (const b of $("clipLaengen").children) {
    const l = Number(b.dataset.len);
    // länger als das Lied geht auch: dann eben bis zum Ende
    b.classList.toggle("an", Math.abs(clip.len - Math.min(l, total)) < 0.05);
  }
}

for (const l of L.CLIP_LENGTHS) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "chip";
  b.dataset.len = String(l);
  b.textContent = L.clipLabel(l);
  b.addEventListener("click", () => {
    const mid = clip.start + clip.len / 2;
    [clip.start, clip.len] = L.clampClip(customBuf.duration, mid - l / 2, l);
    drawClip();
  });
  $("clipLaengen").append(b);
}

function clipTime(e) {
  const r = $("clipWelle").getBoundingClientRect();
  return (Math.min(Math.max(0, e.clientX - r.left), r.width) / r.width) * customBuf.duration;
}
$("clipWelle").addEventListener("pointerdown", (e) => {
  if (!customBuf) return;
  const t = clipTime(e);
  // Im Fenster gegriffen: mitziehen; daneben: Fenster dorthin (Mitte unter den Finger)
  clip.grab = t >= clip.start && t <= clip.start + clip.len ? t - clip.start : clip.len / 2;
  clip.start = L.clampClip(customBuf.duration, t - clip.grab, clip.len)[0];
  $("clipWelle").setPointerCapture(e.pointerId);
  $("clipWelle").classList.add("zieht");
  drawClip();
});
$("clipWelle").addEventListener("pointermove", (e) => {
  if (clip.grab == null || !customBuf) return;
  clip.start = L.clampClip(customBuf.duration, clipTime(e) - clip.grab, clip.len)[0];
  drawClip();
});
for (const ev of ["pointerup", "pointercancel"]) {
  $("clipWelle").addEventListener(ev, () => {
    clip.grab = null;
    $("clipWelle").classList.remove("zieht");
  });
}
// Anhören / Stopp (Knopf oder Leertaste)
function updateClipButton() {
  $("clipHoeren").textContent = playing && $("dlgClip").open ? "Stopp" : "Anhören";
}
function toggleClipPreview() {
  if (playing) {
    stopSound();
  } else {
    clipOverride = [clip.start, clip.len];
    playSound("eigen", 0);
    clipOverride = null;
  }
  updateClipButton();
}
$("clipHoeren").addEventListener("click", toggleClipPreview);
$("dlgClip").addEventListener("keydown", (e) => {
  if (e.key === " " || e.code === "Space") {
    e.preventDefault(); // sonst löst die Leertaste zusätzlich den fokussierten Knopf aus
    toggleClipPreview();
  }
});
$("clipOk").addEventListener("click", () => {
  settings.customStart = clip.start;
  settings.customLen = clip.len;
  settings.sound = "eigen"; // wer einen Ausschnitt übernimmt, will ihn als Fertig-Ton
  saveSettings();
  stopSound(); // bestätigt = fertig: nichts spielt weiter
  $("dlgClip").close();
  tonWahl.sound = "eigen";
  renderTon();
});
$("dlgClip").addEventListener("close", () => {
  stopSound(); // Editor zu (auch per Esc / daneben tippen): Vorschau aus
  updateClipButton();
});
window.addEventListener("resize", () => {
  if ($("dlgClip").open) drawClip();
});
$("tonLink").addEventListener("click", () => {
  tonWahl = { sound: settings.sound, secs: settings.soundSecs };
  renderTon();
  open("dlgTon");
});
$("tonOk").addEventListener("click", () => {
  settings.sound = tonWahl.sound;
  settings.soundSecs = tonWahl.secs;
  saveSettings();
  $("dlgTon").close();
});
$("dlgTon").addEventListener("close", () => {
  if (!chimeUntilClick || $("fertig").hidden) stopSound();
});

// Hilfe
$("hilfeLink").addEventListener("click", () => open("dlgHilfe"));

// Notausstieg: Grund, Satz abtippen, 30 s warten
let notStep = 0;
let notTimer = 0;
let notEnde = 0;
function renderNot() {
  $("notSchritt").textContent = `Schritt ${notStep + 1} von 3`;
  $("not1").hidden = notStep !== 0;
  $("not2").hidden = notStep !== 1;
  $("not3").hidden = notStep !== 2;
  const w = $("notWeiter");
  if (notStep === 0) {
    w.textContent = "Weiter";
    w.disabled = !L.reasonOk($("notGrund").value);
  } else if (notStep === 1) {
    w.textContent = "Weiter";
    w.disabled = !L.phraseOk($("notSatz").value);
  } else {
    const left = Math.max(0, Math.ceil(notEnde - now()));
    $("notCountdown").textContent = left > 0 ? `Noch ${left} Sekunden. Überleg kurz, ob das wirklich nötig ist.` : "Okay. Du kannst jetzt beenden.";
    w.textContent = "Fokus beenden";
    w.disabled = left > 0;
  }
}
$("notLink").addEventListener("click", () => {
  if (!session) return;
  notStep = 0;
  $("notGrund").value = "";
  $("notSatz").value = "";
  renderNot();
  open("dlgNot");
  $("notGrund").focus();
});
$("notGrund").addEventListener("input", renderNot);
$("notSatz").addEventListener("input", renderNot);
// Einfügen und Reinziehen sperren: der Satz muss getippt werden
for (const ev of ["paste", "drop"]) $("notSatz").addEventListener(ev, (e) => e.preventDefault());
$("notSatz").addEventListener("beforeinput", (e) => {
  if (e.inputType === "insertFromPaste" || e.inputType === "insertFromDrop") e.preventDefault();
});
$("notWeiter").addEventListener("click", () => {
  if (notStep === 0 && L.reasonOk($("notGrund").value)) {
    notStep = 1;
    renderNot();
    $("notSatz").focus();
  } else if (notStep === 1 && L.phraseOk($("notSatz").value)) {
    notStep = 2;
    notEnde = now() + L.COUNTDOWN_S;
    clearInterval(notTimer);
    notTimer = setInterval(renderNot, 250);
    renderNot();
  } else if (notStep === 2 && now() >= notEnde) {
    const grund = $("notGrund").value.trim();
    $("dlgNot").close();
    doFinish("emergency", grund);
  }
});
$("dlgNot").addEventListener("close", () => clearInterval(notTimer));

// ---------- Installieren (iPhone/iPad) ----------

const isIOS = /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
const standalone = window.navigator.standalone === true || window.matchMedia("(display-mode: standalone)").matches;
if (isIOS && !standalone && !store.get("fg.installHint")) $("installHinweis").hidden = false;
$("installZu").addEventListener("click", () => {
  $("installHinweis").hidden = true;
  store.set("fg.installHint", true);
});

// Offline: App-Dateien zwischenspeichern
if ("serviceWorker" in navigator && location.protocol !== "file:") {
  navigator.serviceWorker
    .register("sw.js")
    .then(() => navigator.serviceWorker.ready)
    .then((r) => {
      swReg = r; // schon bereit halten: beim Verlassen bleibt keine Zeit zum Warten
    })
    .catch(() => {});
}

// ---------- Los ----------

// Im Fokus ganz geschlossen und wieder geöffnet: der Ausflug zählt wie ein Verlassen
if (session && session.leftAt != null) {
  const t = now();
  const wasOver = L.expired(session, t);
  const r = L.back(session, t);
  session = r.s;
  saveSession();
  if (r.secs > 0 && !wasOver) {
    $("aetschText").textContent = `Du warst raus. Das zählt. Weiter ${session.profile === "schneiden" ? "schneiden" : "lernen"}!`;
    $("aetsch").hidden = false;
  }
}
if (session && settings.phoneMode) keepAwake(true);
render();
tick();
setInterval(tick, 250);
